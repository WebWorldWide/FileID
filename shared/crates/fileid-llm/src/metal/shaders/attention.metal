// SPDX-License-Identifier: Apache-2.0
// Causal (or, for one image's rows, bidirectional) attention over the f16 cache with grouped
// query heads. Cache layout per layer: [kv_head][capacity][head_dim].

struct AttnArgs {
    uint n_heads;
    uint n_kv_heads;
    uint head_dim;
    uint start;          // cached positions before this call's rows
    uint tokens;         // rows in this call
    uint capacity;
    float scale;
    uint bidirectional;  // rows of this call also see each other's later positions
    uint chunks;         // key chunks of ATTN_CHUNK positions, for the split kernel
    uint q_stride;
    uint out_stride;
};

constant uint ATTN_CHUNK = 128;
constant uint ATTN_MAX_GD = 1024;  // query heads per kv head times head_dim

static inline uint visible_end(constant AttnArgs& a, uint row) {
    return a.bidirectional ? a.start + a.tokens : a.start + row + 1;
}

// Split-K attention for a few rows (decode): one threadgroup per (chunk of 128 cached positions,
// kv head, row) writes, per query head of the group, the chunk's max score, exp-sum and
// exp-weighted value sum. Chunk boundaries sit at fixed positions, so a row's partials do not
// depend on how many rows share the call.
kernel void attn_split(
    device const float* q [[buffer(0)]],
    device const half* keys [[buffer(1)]],
    device const half* values [[buffer(2)]],
    device float* partial [[buffer(3)]],
    constant AttnArgs& a [[buffer(4)]],
    uint3 tg [[threadgroup_position_in_grid]],
    ushort tid [[thread_index_in_threadgroup]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    threadgroup float qs[ATTN_MAX_GD];
    threadgroup float ps[8][ATTN_CHUNK];
    threadgroup float red[8][ATTN_CHUNK / 32];
    const uint chunk = tg.x, kvh = tg.y, row = tg.z;
    const uint D = a.head_dim;
    const uint G = a.n_heads / a.n_kv_heads;
    const uint first = chunk * ATTN_CHUNK;
    const uint end = min(first + ATTN_CHUNK, visible_end(a, row));
    const uint stride = D + 2;
    device float* out = partial + ((row * a.n_heads + kvh * G) * a.chunks + chunk) * stride;
    if (first >= end) {
        for (uint g = 0; g < G; ++g) {
            if (tid == 0) {
                out[g * a.chunks * stride] = -INFINITY;
                out[g * a.chunks * stride + 1] = 0.0f;
            }
        }
        return;
    }
    for (uint i = tid; i < G * D; i += ATTN_CHUNK) {
        qs[i] = q[row * a.q_stride + kvh * G * D + i];
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    const uint key = first + tid;
    const bool live = key < end;
    device const half* kr = keys + (kvh * a.capacity + key) * D;
    for (uint g = 0; g < G; ++g) {
        float s = -INFINITY;
        if (live) {
            float acc = 0.0f;
            for (uint d = 0; d < D; d += 4) {
                const float4 kv = float4(*(device const half4*)(kr + d));
                acc = fma(qs[g * D + d], kv.x, acc);
                acc = fma(qs[g * D + d + 1], kv.y, acc);
                acc = fma(qs[g * D + d + 2], kv.z, acc);
                acc = fma(qs[g * D + d + 3], kv.w, acc);
            }
            s = acc * a.scale;
        }
        ps[g][tid] = s;
    }
    for (uint g = 0; g < G; ++g) {
        const float m = simd_max(ps[g][tid]);
        if (lane == 0) red[g][sg] = m;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    float mx[8];
    for (uint g = 0; g < G; ++g) {
        float m = red[g][0];
        for (uint s = 1; s < ATTN_CHUNK / 32; ++s) m = max(m, red[g][s]);
        mx[g] = m;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint g = 0; g < G; ++g) {
        const float p = live ? exp(ps[g][tid] - mx[g]) : 0.0f;
        ps[g][tid] = p;
        const float s = simd_sum(p);
        if (lane == 0) red[g][sg] = s;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    const uint n = end - first;
    for (uint i = tid; i < G * D; i += ATTN_CHUNK) {
        const uint g = i / D, d = i % D;
        device const half* vc = values + (kvh * a.capacity + first) * D + d;
        float acc = 0.0f;
        for (uint j = 0; j < n; ++j) acc = fma(ps[g][j], float(vc[j * D]), acc);
        out[g * a.chunks * stride + 2 + d] = acc;
    }
    if (tid < G) {
        float l = 0.0f;
        for (uint s = 0; s < ATTN_CHUNK / 32; ++s) l += red[tid][s];
        out[tid * a.chunks * stride] = mx[tid];
        out[tid * a.chunks * stride + 1] = l;
    }
}

// Combines the split kernel's chunks in chunk order: one threadgroup of head_dim threads per
// (query head, row).
kernel void attn_merge(
    device const float* partial [[buffer(0)]],
    device float* out [[buffer(1)]],
    constant AttnArgs& a [[buffer(2)]],
    uint2 tg [[threadgroup_position_in_grid]],
    ushort d [[thread_index_in_threadgroup]]) {
    const uint head = tg.x, row = tg.y;
    const uint stride = a.head_dim + 2;
    device const float* p = partial + (row * a.n_heads + head) * a.chunks * stride;
    float m = -INFINITY;
    for (uint c = 0; c < a.chunks; ++c) {
        if (p[c * stride + 1] > 0.0f) m = max(m, p[c * stride]);
    }
    float l = 0.0f, o = 0.0f;
    for (uint c = 0; c < a.chunks; ++c) {
        device const float* pc = p + c * stride;
        if (!(pc[1] > 0.0f)) continue;
        const float f = exp(pc[0] - m);
        l = fma(pc[1], f, l);
        o = fma(pc[2 + d], f, o);
    }
    out[row * a.out_stride + head * a.head_dim + d] = o / l;
}

// Flash attention for prompt chunks, head_dim 128: one threadgroup per (32 query rows, query
// head), each simdgroup owning 8 rows. Keys and values stream through threadgroup memory 32
// positions at a time; scores and the value products run on simdgroup 8x8 matrices; the running
// max, sum and output rows live in registers, four lanes per row.
constant uint FA_D = 128;
constant uint FA_BQ = 32;
constant uint FA_BK = 32;

kernel void attn_flash(
    device const float* q [[buffer(0)]],
    device const half* keys [[buffer(1)]],
    device const half* values [[buffer(2)]],
    device float* out [[buffer(3)]],
    constant AttnArgs& a [[buffer(4)]],
    uint2 tg [[threadgroup_position_in_grid]],
    ushort tid [[thread_index_in_threadgroup]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    threadgroup half kv[FA_BK * FA_D];
    threadgroup float sp[4][8 * FA_BK];
    threadgroup float ob[4][8 * FA_D];
    const uint head = tg.y;
    const uint kvh = head / (a.n_heads / a.n_kv_heads);
    const uint q0 = tg.x * FA_BQ;
    const uint my0 = q0 + sg * 8;
    const uint r = lane / 4, part = lane % 4;
    const uint row = my0 + r;

    simdgroup_float8x8 mq[FA_D / 8];
    for (uint d = 0; d < FA_D / 8; ++d) {
        simdgroup_load(mq[d], q + my0 * a.q_stride + head * FA_D + d * 8, a.q_stride);
    }
    float o[32];
    for (uint i = 0; i < 32; ++i) o[i] = 0.0f;
    float m = -INFINITY, l = 0.0f;
    const uint row_end = visible_end(a, min(row, a.tokens - 1));
    const uint group_end = a.bidirectional ? a.start + a.tokens
                                           : a.start + min(q0 + FA_BQ, a.tokens);
    device const half* kbase = keys + kvh * a.capacity * FA_D;
    device const half* vbase = values + kvh * a.capacity * FA_D;

    for (uint kb = 0; kb < group_end; kb += FA_BK) {
        for (uint i = tid; i < FA_BK * FA_D / 8; i += 128) {
            const uint key = kb + (i * 8) / FA_D;
            const uint col = (i * 8) % FA_D;
            half4 u = half4(0.0h), v = half4(0.0h);
            if (key < group_end) {
                u = *(device const half4*)(kbase + key * FA_D + col);
                v = *(device const half4*)(kbase + key * FA_D + col + 4);
            }
            *(threadgroup half4*)(kv + i * 8) = u;
            *(threadgroup half4*)(kv + i * 8 + 4) = v;
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
        for (uint j = 0; j < FA_BK / 8; ++j) {
            simdgroup_float8x8 s = make_filled_simdgroup_matrix<float, 8, 8>(0.0f);
            for (uint d = 0; d < FA_D / 8; ++d) {
                simdgroup_half8x8 kt;
                simdgroup_load(kt, kv + (j * 8) * FA_D + d * 8, FA_D, ulong2(0, 0), true);
                simdgroup_multiply_accumulate(s, mq[d], kt, s);
            }
            simdgroup_store(s, sp[sg] + j * 8, FA_BK);
        }
        simdgroup_barrier(mem_flags::mem_threadgroup);

        float sv[8];
        float bm = -INFINITY;
        for (uint i = 0; i < 8; ++i) {
            const uint key = kb + part * 8 + i;
            sv[i] = key < row_end ? sp[sg][r * FA_BK + part * 8 + i] * a.scale : -INFINITY;
            bm = max(bm, sv[i]);
        }
        bm = max(bm, simd_shuffle_xor(bm, 1));
        bm = max(bm, simd_shuffle_xor(bm, 2));
        const float mn = max(m, bm);
        const float alpha = mn == -INFINITY ? 1.0f : exp(m - mn);
        float bs = 0.0f;
        for (uint i = 0; i < 8; ++i) {
            const float p = sv[i] == -INFINITY ? 0.0f : exp(sv[i] - mn);
            sp[sg][r * FA_BK + part * 8 + i] = p;
            bs += p;
        }
        bs += simd_shuffle_xor(bs, 1);
        bs += simd_shuffle_xor(bs, 2);
        l = fma(l, alpha, bs);
        m = mn;
        for (uint i = 0; i < 32; ++i) o[i] *= alpha;

        threadgroup_barrier(mem_flags::mem_threadgroup);
        for (uint i = tid; i < FA_BK * FA_D / 8; i += 128) {
            const uint key = kb + (i * 8) / FA_D;
            const uint col = (i * 8) % FA_D;
            half4 u = half4(0.0h), v = half4(0.0h);
            if (key < group_end) {
                u = *(device const half4*)(vbase + key * FA_D + col);
                v = *(device const half4*)(vbase + key * FA_D + col + 4);
            }
            *(threadgroup half4*)(kv + i * 8) = u;
            *(threadgroup half4*)(kv + i * 8 + 4) = v;
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
        simdgroup_float8x8 mp[FA_BK / 8];
        for (uint j = 0; j < FA_BK / 8; ++j) simdgroup_load(mp[j], sp[sg] + j * 8, FA_BK);
        for (uint d = 0; d < FA_D / 8; ++d) {
            simdgroup_float8x8 acc = make_filled_simdgroup_matrix<float, 8, 8>(0.0f);
            for (uint j = 0; j < FA_BK / 8; ++j) {
                simdgroup_half8x8 mv;
                simdgroup_load(mv, kv + (j * 8) * FA_D + d * 8, FA_D);
                simdgroup_multiply_accumulate(acc, mp[j], mv, acc);
            }
            simdgroup_store(acc, ob[sg] + d * 8, FA_D);
        }
        simdgroup_barrier(mem_flags::mem_threadgroup);
        for (uint i = 0; i < 32; ++i) o[i] += ob[sg][r * FA_D + part * 32 + i];
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    if (row < a.tokens) {
        device float* dst = out + row * a.out_stride + head * FA_D + part * 32;
        const float inv = 1.0f / l;
        for (uint i = 0; i < 32; ++i) dst[i] = o[i] * inv;
    }
}
