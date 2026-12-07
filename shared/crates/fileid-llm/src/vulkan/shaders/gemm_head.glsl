// SPDX-License-Identifier: Apache-2.0
// Declarations shared by the tiled matrix products of the vision tower: weights (rows x k)
// against single-precision activations (tokens x k), written into a column range of the output.
#include "common.glsl"

layout(local_size_x = 256) in;

layout(std430, binding = 0) readonly buffer Weights { uint W[]; };
layout(std430, binding = 1) readonly buffer Aux { uint AUX[]; };
layout(std430, binding = 2) readonly buffer Act { float X[]; };
layout(std430, binding = 3) buffer Out { float Y[]; };
layout(std430, binding = 4) readonly buffer Bias { float B[]; };

layout(push_constant) uniform Push {
    uint rows;
    uint k;
    uint tokens;
    uint out_stride;
    uint out_base;
    // 1: add to the output; 2: add the bias.
    uint flags;
    uint bias_base;
} pc;
