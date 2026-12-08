// SPDX-License-Identifier: Apache-2.0
// Weight-times-activation products for up to R activation rows at a time (decode and small
// batches). Each lane adds its blocks' partial dots in block order, then the simdgroup sums its
// lanes with simd_sum, so a row's result is the same for every R and batch size.

struct MvArgs {
    uint rows;        // output features
    uint cols;        // input features
    uint tokens;      // activation rows
    uint accumulate;  // y += product instead of y = product
    uint x_stride;    // floats between activation rows
    uint y_stride;    // floats between output rows
};

constant uint MV_NR = 4;   // output features per simdgroup
constant uint MV_NSG = 2;  // simdgroups per threadgroup

// GLU: `w2` holds the up projection and the kernel writes silu(w x) * (w2 x).
template <typename F, int R, bool GLU>
kernel void mv(
    device const uchar* w [[buffer(0)]],
    device const uchar* w2 [[buffer(1)]],
    device const float* x [[buffer(2)]],
    device float* y [[buffer(3)]],
    constant MvArgs& a [[buffer(4)]],
    uint2 tg [[threadgroup_position_in_grid]],
    ushort sg [[simdgroup_index_in_threadgroup]],
    ushort lane [[thread_index_in_simdgroup]]) {
    constexpr uint NM = GLU ? 2 : 1;
    const uint r0 = (tg.x * MV_NSG + sg) * MV_NR;
    const uint t0 = tg.y * R;
    const uint nb = a.cols / F::QK;
    const uint row_bytes = nb * F::BYTES;
    const uint ix = lane / F::LPB, il = lane % F::LPB;
    const uint step = 32 / F::LPB;
    float sum[NM * MV_NR][R];
    for (uint n = 0; n < NM * MV_NR; ++n)
        for (uint r = 0; r < R; ++r) sum[n][r] = 0.0f;
    float xv[F::XN];
    if (R == 1) {
        for (uint ib = ix; ib < nb; ib += step) {
            F::load_x(x + t0 * a.x_stride, ib, il, xv);
            for (uint n = 0; n < MV_NR; ++n) {
                if (r0 + n >= a.rows) break;
                sum[n][0] += F::dot(w + (r0 + n) * row_bytes + ib * F::BYTES, il, xv);
                if (GLU) {
                    sum[MV_NR + n][0] += F::dot(w2 + (r0 + n) * row_bytes + ib * F::BYTES, il, xv);
                }
            }
        }
    } else {
        for (uint ib = ix; ib < nb; ib += step) {
            for (uint r = 0; r < R; ++r) {
                if (t0 + r >= a.tokens) break;
                F::load_x(x + (t0 + r) * a.x_stride, ib, il, xv);
                for (uint n = 0; n < MV_NR; ++n) {
                    if (r0 + n >= a.rows) break;
                    sum[n][r] += F::dot(w + (r0 + n) * row_bytes + ib * F::BYTES, il, xv);
                    if (GLU) {
                        sum[MV_NR + n][r] +=
                            F::dot(w2 + (r0 + n) * row_bytes + ib * F::BYTES, il, xv);
                    }
                }
            }
        }
    }
    for (uint n = 0; n < MV_NR; ++n) {
        for (uint r = 0; r < R; ++r) {
            const float s = simd_sum(sum[n][r]);
            const float u = GLU ? simd_sum(sum[MV_NR + n][r]) : 0.0f;
            if (lane == 0 && r0 + n < a.rows && t0 + r < a.tokens) {
                device float* out = y + (t0 + r) * a.y_stride + r0 + n;
                if (GLU) {
                    *out = silu(s) * u;
                } else {
                    *out = a.accumulate ? *out + s : s;
                }
            }
        }
    }
}

#define MV_KERNELS(F, NAME)                                                                   \
    template [[host_name("mv_" NAME "_1")]] kernel void mv<F, 1, false>(                      \
        device const uchar*, device const uchar*, device const float*, device float*,        \
        constant MvArgs&, uint2, ushort, ushort);                                             \
    template [[host_name("mv_" NAME "_4")]] kernel void mv<F, 4, false>(                      \
        device const uchar*, device const uchar*, device const float*, device float*,        \
        constant MvArgs&, uint2, ushort, ushort);                                             \
    template [[host_name("mv_" NAME "_8")]] kernel void mv<F, 8, false>(                      \
        device const uchar*, device const uchar*, device const float*, device float*,        \
        constant MvArgs&, uint2, ushort, ushort);                                             \
    template [[host_name("glu_" NAME "_1")]] kernel void mv<F, 1, true>(                      \
        device const uchar*, device const uchar*, device const float*, device float*,        \
        constant MvArgs&, uint2, ushort, ushort);                                             \
    template [[host_name("glu_" NAME "_4")]] kernel void mv<F, 4, true>(                      \
        device const uchar*, device const uchar*, device const float*, device float*,        \
        constant MvArgs&, uint2, ushort, ushort);                                             \
    template [[host_name("glu_" NAME "_8")]] kernel void mv<F, 8, true>(                      \
        device const uchar*, device const uchar*, device const float*, device float*,        \
        constant MvArgs&, uint2, ushort, ushort);

MV_KERNELS(Q8_0, "q8_0")
MV_KERNELS(Q4_K, "q4_k")
MV_KERNELS(Q6_K, "q6_k")
