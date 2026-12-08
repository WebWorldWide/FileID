// SPDX-License-Identifier: Apache-2.0
// Normalisation, rotary embedding with the cache write, gating, glue and the greedy pick.

constant uint NORM_THREADS = 256;

// Sum over a threadgroup of `threads` (a multiple of 32) threads, added in simdgroup order.
static inline float group_sum(float v, threadgroup float* scratch, ushort tid, ushort sg,
                              ushort lane, uint threads) {
    v = simd_sum(v);
    if (lane == 0) scratch[sg] = v;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    float total = 0.0f;
    for (uint i = 0; i < threads / 32; ++i) total += scratch[i];
    threadgroup_barrier(mem_flags::mem_threadgroup);
    return total;
}

struct NormArgs {
    uint width;
    float eps;
    uint src_row;  // first source row, for normalising only the last row before the head
    uint x_stride;
    uint out_stride;
};

kernel void rms_norm(
    device const float* x [[buffer(0)]],
    device const float* weight [[buffer(1)]],
    device float* out [[buffer(2)]],
    constant NormArgs& a [[buffer(3)]],
    uint row [[threadgroup_position_in_grid]],
    ushort tid [[thread_index_in_threadgroup]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    threadgroup float scratch[NORM_THREADS / 32];
    device const float* xr = x + (a.src_row + row) * a.x_stride;
    device float* o = out + row * a.out_stride;
    float s = 0.0f;
    for (uint i = tid; i < a.width; i += NORM_THREADS) s = fma(xr[i], xr[i], s);
    const float total = group_sum(s, scratch, tid, sg, lane, NORM_THREADS);
    const float scale = 1.0f / sqrt(total / float(a.width) + a.eps);
    for (uint i = tid; i < a.width; i += NORM_THREADS) o[i] = xr[i] * scale * weight[i];
}

struct RopeArgs {
    uint n_heads;
    uint n_kv_heads;
    uint head_dim;
    uint start;     // cache position of the first row
    uint capacity;  // cache positions per kv head
    float eps;
    uint adjacent;  // 1: element 2i pairs with 2i+1; 0: i pairs with i + head_dim / 2
    uint q_stride;
    uint kv_stride;
};

// One threadgroup per (head, row): query heads, then key heads, then value heads. Queries and
// keys get their per-head RMS norm and rotation (angles from `rot`: head_dim / 2 cosines then
// as many sines per row); keys and values go to the f16 cache at `start + row`.
kernel void qk_norm_rope(
    device float* q [[buffer(0)]],
    device const float* k [[buffer(1)]],
    device const float* v [[buffer(2)]],
    device const float* norms [[buffer(3)]],
    device const float* rot [[buffer(4)]],
    device half* keys [[buffer(5)]],
    device half* values [[buffer(6)]],
    constant RopeArgs& a [[buffer(7)]],
    uint2 tg [[threadgroup_position_in_grid]],
    ushort tid [[thread_index_in_threadgroup]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    threadgroup float scratch[8];
    const uint head = tg.x, row = tg.y;
    const uint pairs = a.head_dim / 2;
    const uint i = tid;
    const uint ia = a.adjacent ? 2 * i : i;
    const uint ib = a.adjacent ? 2 * i + 1 : i + pairs;
    if (head >= a.n_heads + a.n_kv_heads) {
        const uint kvh = head - a.n_heads - a.n_kv_heads;
        device const float* src = v + row * a.kv_stride + kvh * a.head_dim;
        device half* dst = values + (kvh * a.capacity + a.start + row) * a.head_dim;
        dst[ia] = half(src[ia]);
        dst[ib] = half(src[ib]);
        return;
    }
    const bool is_q = head < a.n_heads;
    device const float* src = is_q ? q + row * a.q_stride + head * a.head_dim
                                   : k + row * a.kv_stride + (head - a.n_heads) * a.head_dim;
    device const float* w = norms + (is_q ? 0 : a.head_dim);
    const float x0 = src[ia], x1 = src[ib];
    const float total = group_sum(fma(x1, x1, x0 * x0), scratch, tid, sg, lane, pairs);
    const float scale = 1.0f / sqrt(total / float(a.head_dim) + a.eps);
    const float n0 = x0 * scale * w[ia];
    const float n1 = x1 * scale * w[ib];
    device const float* angles = rot + row * a.head_dim;
    const float c = angles[i], s = angles[pairs + i];
    const float r0 = fma(n0, c, -(n1 * s));
    const float r1 = fma(n0, s, n1 * c);
    if (is_q) {
        device float* dst = q + row * a.q_stride + head * a.head_dim;
        dst[ia] = r0;
        dst[ib] = r1;
    } else {
        const uint kvh = head - a.n_heads;
        device half* dst = keys + (kvh * a.capacity + a.start + row) * a.head_dim;
        dst[ia] = half(r0);
        dst[ib] = half(r1);
    }
}

kernel void swiglu(
    device const float* gate [[buffer(0)]],
    device const float* up [[buffer(1)]],
    device float* out [[buffer(2)]],
    constant uint& n [[buffer(3)]],
    uint i [[thread_position_in_grid]]) {
    if (i < n) out[i] = silu(gate[i]) * up[i];
}

struct AddArgs {
    uint n;
    uint src_offset;
};

kernel void add_into(
    device float* x [[buffer(0)]],
    device const float* src [[buffer(1)]],
    constant AddArgs& a [[buffer(2)]],
    uint i [[thread_position_in_grid]]) {
    if (i < a.n) x[i] += src[a.src_offset + i];
}

struct CopyArgs {
    uint n;
    uint src_offset;
    uint dst_offset;
};

kernel void copy_floats(
    device const float* src [[buffer(0)]],
    device float* dst [[buffer(1)]],
    constant CopyArgs& a [[buffer(2)]],
    uint i [[thread_position_in_grid]]) {
    if (i < a.n) dst[a.dst_offset + i] = src[a.src_offset + i];
}

constant uint ARGMAX_THREADS = 1024;

static inline void better(thread float& v, thread uint& i, float ov, uint oi) {
    if (ov > v || (ov == v && oi < i)) {
        v = ov;
        i = oi;
    }
}

// Index of the largest value, the lowest index among equals, as the CPU sampler picks. Writes
// the index and the value's bits.
kernel void argmax(
    device const float* x [[buffer(0)]],
    device uint* out [[buffer(1)]],
    constant uint& n [[buffer(2)]],
    ushort tid [[thread_index_in_threadgroup]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    threadgroup float vals[ARGMAX_THREADS / 32];
    threadgroup uint idxs[ARGMAX_THREADS / 32];
    float best = -INFINITY;
    uint at = 0xFFFFFFFFu;
    for (uint i = tid; i < n; i += ARGMAX_THREADS) {
        const float v = x[i];
        if (v > best || at == 0xFFFFFFFFu) {
            best = v;
            at = i;
        }
    }
    for (ushort off = 16; off > 0; off /= 2) {
        better(best, at, simd_shuffle_xor(best, off), simd_shuffle_xor(at, off));
    }
    if (lane == 0) {
        vals[sg] = best;
        idxs[sg] = at;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (tid == 0) {
        float v = vals[0];
        uint i = idxs[0];
        for (uint s = 1; s < ARGMAX_THREADS / 32; ++s) better(v, i, vals[s], idxs[s]);
        out[0] = i;
        out[1] = as_type<uint>(v);
    }
}
