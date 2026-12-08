// SPDX-License-Identifier: Apache-2.0
// Declarations shared by the quantised matrix-product kernels.
#include "common.glsl"

layout(local_size_x = 64) in;

layout(std430, binding = 0) readonly buffer Weights { uint W[]; };
layout(std430, binding = 1) readonly buffer Aux { uint AUX[]; };
layout(std430, binding = 2) readonly buffer ActQ { uint AQ[]; };
layout(std430, binding = 3) readonly buffer ActS { float AS[]; };
layout(std430, binding = 4) readonly buffer ActSum { int ASUM[]; };
layout(std430, binding = 5) buffer Out { float Y[]; };

layout(push_constant) uniform Push {
    uint rows;
    uint k;
    uint tokens;
    uint out_stride;
    uint out_base;
    uint accumulate;
} pc;
