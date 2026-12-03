// SPDX-License-Identifier: Apache-2.0
// Each workgroup computes NR weight rows against NT tokens. Its 64 invocations split the
// 32-element groups of the shared dimension and reduce through shared memory.
// A kernel defines `load_weights(row, group)` and `group_dot(token, group)` before including this.

layout(constant_id = 0) const uint NR = 4;
layout(constant_id = 1) const uint NT = 1;

shared float red[16][64];

void main() {
    uint tid = gl_LocalInvocationID.x;
    uint row0 = gl_WorkGroupID.x * NR;
    uint tok0 = gl_WorkGroupID.y * NT;
    float acc[16];
    for (uint i = 0u; i < 16u; i++) {
        acc[i] = 0.0;
    }
    uint groups = pc.k / 32u;
    for (uint g = tid; g < groups; g += 64u) {
        for (uint r = 0u; r < NR; r++) {
            uint row = row0 + r;
            if (row >= pc.rows) {
                break;
            }
            load_weights(row, g);
            for (uint t = 0u; t < NT; t++) {
                uint tok = tok0 + t;
                if (tok >= pc.tokens) {
                    break;
                }
                acc[r * NT + t] += group_dot(tok, g);
            }
        }
    }
    for (uint i = 0u; i < NR * NT; i++) {
        red[i][tid] = acc[i];
    }
    barrier();
    for (uint s = 32u; s > 0u; s >>= 1) {
        if (tid < s) {
            for (uint i = 0u; i < NR * NT; i++) {
                red[i][tid] += red[i][tid + s];
            }
        }
        barrier();
    }
    if (tid < NR * NT) {
        uint row = row0 + tid / NT;
        uint tok = tok0 + tid % NT;
        if (row < pc.rows && tok < pc.tokens) {
            uint at = tok * pc.out_stride + pc.out_base + row;
            Y[at] = (pc.accumulate != 0u ? Y[at] : 0.0) + red[tid][0];
        }
    }
}
