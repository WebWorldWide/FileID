// SPDX-License-Identifier: Apache-2.0
// Weight-times-activation products for prompt chunks, on simdgroup 8x8 matrices. A threadgroup
// owns 64 output features by 32 activation rows; each of its four simdgroups owns 32 features by
// 16 rows. Per 32-wide slice of the inputs, the weights are dequantised to half precision and
// the activations staged as f32 in threadgroup memory; accumulation is f32.

struct MmArgs {
    uint rows;
    uint cols;
    uint tokens;
    uint accumulate;
    uint x_stride;
    uint y_stride;
};

constant uint MM_BM = 64;
constant uint MM_BN = 32;
constant uint MM_BK = 32;

template <typename F>
kernel void mm(
    device const uchar* w [[buffer(0)]],
    device const float* x [[buffer(1)]],
    device float* y [[buffer(2)]],
    constant MmArgs& a [[buffer(3)]],
    uint2 tg [[threadgroup_position_in_grid]],
    ushort tid [[thread_index_in_threadgroup]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    threadgroup half sa[MM_BM * MM_BK];
    threadgroup float sb[MM_BN * MM_BK];
    threadgroup float stage[4 * 64];

    const uint row0 = tg.x * MM_BM;
    const uint tok0 = tg.y * MM_BN;
    const uint nb = a.cols / F::QK;
    const uint row_bytes = nb * F::BYTES;
    constexpr uint SLICES = F::QK / MM_BK;

    const uint lr = tid / 2, lh = tid % 2;
    device const uchar* wrow = w + (row0 + lr) * row_bytes;
    const uint bt = tid / 4, bp = tid % 4;
    const bool bt_live = tok0 + bt < a.tokens;
    device const float* xrow = x + (tok0 + bt) * a.x_stride + bp * 8;

    const uint fo = (sg % 2) * 32;
    const uint to = (sg / 2) * 16;

    simdgroup_float8x8 acc[4][2];
    for (uint i = 0; i < 4; ++i)
        for (uint j = 0; j < 2; ++j) acc[i][j] = make_filled_simdgroup_matrix<float, 8, 8>(0.0f);

    for (uint kb = 0; kb < a.cols / MM_BK; ++kb) {
        half wv[16];
        F::dequant16(wrow + (kb / SLICES) * F::BYTES, kb % SLICES, lh, wv);
        threadgroup half* da = sa + lr * MM_BK + lh * 16;
        for (uint i = 0; i < 16; ++i) da[i] = wv[i];
        threadgroup float* db = sb + bt * MM_BK + bp * 8;
        if (bt_live) {
            device const float4* p = (device const float4*)(xrow + kb * MM_BK);
            const float4 u = p[0];
            const float4 v = p[1];
            db[0] = u.x; db[1] = u.y; db[2] = u.z; db[3] = u.w;
            db[4] = v.x; db[5] = v.y; db[6] = v.z; db[7] = v.w;
        } else {
            for (uint i = 0; i < 8; ++i) db[i] = 0.0f;
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
        for (uint kk = 0; kk < MM_BK; kk += 8) {
            simdgroup_half8x8 ma[4];
            simdgroup_float8x8 mb[2];
            for (uint i = 0; i < 4; ++i) simdgroup_load(ma[i], sa + (fo + 8 * i) * MM_BK + kk, MM_BK);
            for (uint j = 0; j < 2; ++j)
                simdgroup_load(mb[j], sb + (to + 8 * j) * MM_BK + kk, MM_BK, ulong2(0, 0), true);
            for (uint i = 0; i < 4; ++i)
                for (uint j = 0; j < 2; ++j) simdgroup_multiply_accumulate(acc[i][j], ma[i], mb[j], acc[i][j]);
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }

    for (uint i = 0; i < 4; ++i) {
        for (uint j = 0; j < 2; ++j) {
            const uint f = row0 + fo + 8 * i;
            const uint t = tok0 + to + 8 * j;
            if (t >= a.tokens) continue;
            if (t + 8 <= a.tokens && !a.accumulate) {
                simdgroup_store(acc[i][j], y + t * a.y_stride + f, a.y_stride, ulong2(0, 0), true);
                continue;
            }
            threadgroup float* st = stage + sg * 64;
            simdgroup_store(acc[i][j], st, 8, ulong2(0, 0), true);
            simdgroup_barrier(mem_flags::mem_threadgroup);
            for (uint e = lane; e < 64; e += 32) {
                const uint tt = e / 8, ff = e % 8;
                if (t + tt < a.tokens) {
                    device float* out = y + (t + tt) * a.y_stride + f + ff;
                    *out = a.accumulate ? *out + st[e] : st[e];
                }
            }
            simdgroup_barrier(mem_flags::mem_threadgroup);
        }
    }
}

template [[host_name("mm_q8_0")]] kernel void mm<Q8_0>(device const uchar*, device const float*,
    device float*, constant MmArgs&, uint2, ushort, ushort, ushort);
template [[host_name("mm_q4_k")]] kernel void mm<Q4_K>(device const uchar*, device const float*,
    device float*, constant MmArgs&, uint2, ushort, ushort, ushort);
template [[host_name("mm_q6_k")]] kernel void mm<Q6_K>(device const uchar*, device const float*,
    device float*, constant MmArgs&, uint2, ushort, ushort, ushort);
