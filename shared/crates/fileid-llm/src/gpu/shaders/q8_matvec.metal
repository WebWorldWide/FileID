// SPDX-License-Identifier: Apache-2.0
// Q8_0 matrix-vector product, f32 activations. y[r] = sum_b d[r,b] * dot(qs[r,b,:], x[b*32:(b+1)*32]).
#include <metal_stdlib>
using namespace metal;

struct Args {
    uint rows;
    uint nb; // blocks of 32 per row
};

constant uint NR = 4;  // rows per simdgroup
constant uint NSG = 2; // simdgroups per threadgroup

// Split layout: scales in one half array, int8 values in one array (rows * nb * 32).
kernel void q8_matvec_split(
    device const half* scales [[buffer(0)]],
    device const char4* qs [[buffer(1)]],
    device const float4* x [[buffer(2)]],
    device float* y [[buffer(3)]],
    constant Args& a [[buffer(4)]],
    uint tg [[threadgroup_position_in_grid]],
    uint sg [[simdgroup_index_in_threadgroup]],
    uint lane [[thread_index_in_simdgroup]]) {
    const uint r0 = (tg * NSG + sg) * NR;
    const uint ix = lane / 4;
    const uint il = lane % 4;
    float sum[NR] = {0.f, 0.f, 0.f, 0.f};
    for (uint ib = ix; ib < a.nb; ib += 8) {
        const float4 x0 = x[ib * 8 + il * 2];
        const float4 x1 = x[ib * 8 + il * 2 + 1];
        for (uint r = 0; r < NR; ++r) {
            if (r0 + r >= a.rows) break;
            const uint b = (r0 + r) * a.nb + ib;
            const float4 q0 = float4(qs[b * 8 + il * 2]);
            const float4 q1 = float4(qs[b * 8 + il * 2 + 1]);
            sum[r] += float(scales[b]) * (dot(q0, x0) + dot(q1, x1));
        }
    }
    for (uint r = 0; r < NR; ++r) {
        const float s = simd_sum(sum[r]);
        if (lane == 0 && r0 + r < a.rows) y[r0 + r] = s;
    }
}

// Native GGUF layout: 34-byte blocks (half d, 32 x int8), read as bytes; no repacking.
kernel void q8_matvec_native(
    device const uchar* w [[buffer(0)]],
    device const float* x [[buffer(2)]],
    device float* y [[buffer(3)]],
    constant Args& a [[buffer(4)]],
    uint tg [[threadgroup_position_in_grid]],
    uint sg [[simdgroup_index_in_threadgroup]],
    uint lane [[thread_index_in_simdgroup]]) {
    const uint r0 = (tg * NSG + sg) * NR;
    const uint ix = lane / 4;
    const uint il = lane % 4;
    float sum[NR] = {0.f, 0.f, 0.f, 0.f};
    for (uint ib = ix; ib < a.nb; ib += 8) {
        float xl[8];
        for (uint i = 0; i < 8; ++i) xl[i] = x[ib * 32 + il * 8 + i];
        for (uint r = 0; r < NR; ++r) {
            if (r0 + r >= a.rows) break;
            device const uchar* blk = w + ((r0 + r) * a.nb + ib) * 34;
            const float d = float(*(device const half*)blk);
            device const char* q = (device const char*)(blk + 2 + il * 8);
            float acc = 0.f;
            for (uint i = 0; i < 8; ++i) acc += float(q[i]) * xl[i];
            sum[r] += d * acc;
        }
    }
    for (uint r = 0; r < NR; ++r) {
        const float s = simd_sum(sum[r]);
        if (lane == 0 && r0 + r < a.rows) y[r0 + r] = s;
    }
}
