// SPDX-License-Identifier: Apache-2.0
// Each workgroup computes 128 weight rows by 128 tokens through shared-memory tiles of 8
// columns; each invocation owns 8 rows by 8 tokens, as two 4 x 4 blocks 64 apart on each axis
// so neighbouring invocations read neighbouring shared words. A kernel defines
// `vec4 load_weights(row, k)` (four consecutive weights from a multiple of four, zero past
// `pc.k`) before including this.

const uint BM = 128u;
const uint BN = 128u;
const uint BK = 8u;

shared vec4 ws[BK][BM / 4u];
shared vec4 xs[BK][BN / 4u];

vec4 load_x(uint tok, uint k) {
    vec4 v = vec4(0.0);
    if (tok < pc.tokens) {
        uint base = tok * pc.k;
        for (uint j = 0u; j < 4u; j++) {
            if (k + j < pc.k) {
                v[j] = X[base + k + j];
            }
        }
    }
    return v;
}

void main() {
    uint tid = gl_LocalInvocationID.x;
    uint tx = tid % 16u;
    uint ty = tid / 16u;
    uint row0 = gl_WorkGroupID.x * BM;
    uint tok0 = gl_WorkGroupID.y * BN;
    uint lr = tid / 2u;
    uint lk = (tid % 2u) * 4u;
    bool has_row = row0 + lr < pc.rows;
    vec4 acc[16];
    for (uint i = 0u; i < 16u; i++) {
        acc[i] = vec4(0.0);
    }
    // The next tile is fetched into registers while the current one is multiplied.
    vec4 w = has_row ? load_weights(row0 + lr, lk) : vec4(0.0);
    vec4 a = load_x(tok0 + lr, lk);
    for (uint k0 = 0u; k0 < pc.k; k0 += BK) {
        for (uint j = 0u; j < 4u; j++) {
            ws[lk + j][lr / 4u][lr % 4u] = w[j];
            xs[lk + j][lr / 4u][lr % 4u] = a[j];
        }
        barrier();
        uint next = k0 + BK;
        if (next < pc.k) {
            w = has_row ? load_weights(row0 + lr, next + lk) : vec4(0.0);
            a = load_x(tok0 + lr, next + lk);
        }
        for (uint kk = 0u; kk < BK; kk++) {
            vec4 w0 = ws[kk][tx];
            vec4 w1 = ws[kk][tx + 16u];
            vec4 x0 = xs[kk][ty];
            vec4 x1 = xs[kk][ty + 16u];
            for (uint i = 0u; i < 4u; i++) {
                acc[i] = fma(vec4(w0[i]), x0, acc[i]);
                acc[4u + i] = fma(vec4(w0[i]), x1, acc[4u + i]);
                acc[8u + i] = fma(vec4(w1[i]), x0, acc[8u + i]);
                acc[12u + i] = fma(vec4(w1[i]), x1, acc[12u + i]);
            }
        }
        barrier();
    }
    for (uint rb = 0u; rb < 2u; rb++) {
        for (uint i = 0u; i < 4u; i++) {
            uint row = row0 + rb * 64u + tx * 4u + i;
            if (row >= pc.rows) {
                continue;
            }
            float bias = (pc.flags & 2u) != 0u ? B[pc.bias_base + row] : 0.0;
            for (uint tb = 0u; tb < 2u; tb++) {
                vec4 v = acc[rb * 8u + tb * 4u + i];
                for (uint j = 0u; j < 4u; j++) {
                    uint tok = tok0 + tb * 64u + ty * 4u + j;
                    if (tok >= pc.tokens) {
                        continue;
                    }
                    uint at = tok * pc.out_stride + pc.out_base + row;
                    float y = v[j] + bias;
                    if ((pc.flags & 1u) != 0u) {
                        y += Y[at];
                    }
                    Y[at] = y;
                }
            }
        }
    }
}
