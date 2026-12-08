// SPDX-License-Identifier: Apache-2.0
// Shared definitions. Every sum is written as an explicit fma chain in a fixed order and the
// library is compiled with fast math off, so a row's result never depends on which kernel
// instance or batch size computed it.
#include <metal_stdlib>
#include <metal_simdgroup_matrix>
using namespace metal;

// Weight blocks, in GGUF's own byte layout.
//
// Matrix-vector products: a simdgroup walks a row's blocks with LPB lanes per block, so
// 32 / LPB blocks are in flight at once. `load_x` reads the XN activations one lane needs for
// one block (plus any per-block activation sums the format wants), and `dot` returns that lane's
// share of the block's dot product.
//
// Matrix products: `dequant16` writes 16 weights of the 32-wide column slice `j` of a block,
// half `hf` (0 or 1) of it.

struct Q8_0 {
    enum { QK = 32, BYTES = 34, LPB = 4, XN = 8 };

    static inline void load_x(device const float* xr, uint ib, uint il, thread float* xv) {
        device const float4* p = (device const float4*)(xr + ib * 32 + il * 8);
        const float4 a = p[0];
        const float4 b = p[1];
        xv[0] = a.x; xv[1] = a.y; xv[2] = a.z; xv[3] = a.w;
        xv[4] = b.x; xv[5] = b.y; xv[6] = b.z; xv[7] = b.w;
    }

    static inline float dot(device const uchar* blk, uint il, thread const float* xv) {
        const float d = float(*(device const half*)blk);
        device const char* q = (device const char*)(blk + 2 + il * 8);
        float acc = 0.0f;
        for (uint i = 0; i < 8; ++i) acc = fma(float(q[i]), xv[i], acc);
        return d * acc;
    }

    static inline void dequant16(device const uchar* blk, uint j, uint hf, thread half* out) {
        const float d = float(*(device const half*)blk);
        device const char* q = (device const char*)(blk + 2 + hf * 16);
        for (uint i = 0; i < 16; ++i) out[i] = half(d * float(q[i]));
    }
};

static inline uchar2 q4k_scale_min(device const uchar* s, uint j) {
    if (j < 4) return uchar2(s[j] & 63, s[j + 4] & 63);
    return uchar2((s[j + 4] & 0xF) | ((s[j - 4] >> 6) << 4), (s[j + 4] >> 4) | ((s[j] >> 6) << 4));
}

struct Q4_K {
    enum { QK = 256, BYTES = 144, LPB = 8, XN = 34 };

    // Lane `il` takes byte pair group c = il / 2 (sub-blocks 2c and 2c+1) and half hf = il % 2
    // of those 32 positions; xv[32] and xv[33] hold the two activation sums for the minimums.
    static inline void load_x(device const float* xr, uint ib, uint il, thread float* xv) {
        const uint c = il / 2, hf = il % 2;
        device const float4* lo = (device const float4*)(xr + ib * 256 + 64 * c + 16 * hf);
        device const float4* hi = lo + 8;
        float sl = 0.0f, sh = 0.0f;
        for (uint i = 0; i < 4; ++i) {
            const float4 a = lo[i];
            const float4 b = hi[i];
            xv[4 * i + 0] = a.x; xv[4 * i + 1] = a.y; xv[4 * i + 2] = a.z; xv[4 * i + 3] = a.w;
            xv[16 + 4 * i + 0] = b.x; xv[16 + 4 * i + 1] = b.y;
            xv[16 + 4 * i + 2] = b.z; xv[16 + 4 * i + 3] = b.w;
        }
        for (uint i = 0; i < 16; ++i) {
            sl += xv[i];
            sh += xv[16 + i];
        }
        xv[32] = sl;
        xv[33] = sh;
    }

    static inline float dot(device const uchar* blk, uint il, thread const float* xv) {
        const uint c = il / 2, hf = il % 2;
        const float d = float(*(device const half*)blk);
        const float dmin = float(*(device const half*)(blk + 2));
        const uchar2 a = q4k_scale_min(blk + 4, 2 * c);
        const uchar2 b = q4k_scale_min(blk + 4, 2 * c + 1);
        const uint4 packed = *(device const uint4*)(blk + 16 + 32 * c + 16 * hf);
        float dl = 0.0f, dh = 0.0f;
        for (uint w = 0; w < 4; ++w) {
            const uint v = packed[w];
            for (uint k = 0; k < 4; ++k) {
                const uint byte = (v >> (8 * k)) & 0xFF;
                dl = fma(float(byte & 0xF), xv[4 * w + k], dl);
                dh = fma(float(byte >> 4), xv[16 + 4 * w + k], dh);
            }
        }
        const float scaled = fma(float(a.x), dl, float(b.x) * dh);
        const float shifted = fma(float(a.y), xv[32], float(b.y) * xv[33]);
        return fma(d, scaled, -(dmin * shifted));
    }

    static inline void dequant16(device const uchar* blk, uint j, uint hf, thread half* out) {
        const float d = float(*(device const half*)blk);
        const float dmin = float(*(device const half*)(blk + 2));
        const uchar2 sm = q4k_scale_min(blk + 4, j);
        const float dl = d * float(sm.x);
        const float ml = dmin * float(sm.y);
        device const uchar* q = blk + 16 + 32 * (j / 2) + 16 * hf;
        const uint shift = 4 * (j % 2);
        for (uint i = 0; i < 16; ++i) out[i] = half(fma(dl, float((q[i] >> shift) & 0xF), -ml));
    }
};

struct Q6_K {
    enum { QK = 256, BYTES = 210, LPB = 8, XN = 32 };

    // Lane `il` takes half h = il / 4 of the block and positions l0..l0+8 (l0 = 8 * (il % 4)) of
    // each of its four 32-wide quarters; those 32 weights share one `ql`/`qh` byte run.
    static inline void load_x(device const float* xr, uint ib, uint il, thread float* xv) {
        const uint h = il / 4, l0 = 8 * (il % 4);
        for (uint k = 0; k < 4; ++k) {
            device const float4* p = (device const float4*)(xr + ib * 256 + 128 * h + 32 * k + l0);
            const float4 a = p[0];
            const float4 b = p[1];
            xv[8 * k + 0] = a.x; xv[8 * k + 1] = a.y; xv[8 * k + 2] = a.z; xv[8 * k + 3] = a.w;
            xv[8 * k + 4] = b.x; xv[8 * k + 5] = b.y; xv[8 * k + 6] = b.z; xv[8 * k + 7] = b.w;
        }
    }

    static inline float dot(device const uchar* blk, uint il, thread const float* xv) {
        const uint h = il / 4, l0 = 8 * (il % 4);
        device const uchar* ql = blk + 64 * h + l0;
        device const uchar* qh = blk + 128 + 32 * h + l0;
        device const char* sc = (device const char*)(blk + 192) + 8 * h + l0 / 16;
        const float d = float(*(device const half*)(blk + 208));
        float a0 = 0.0f, a1 = 0.0f, a2 = 0.0f, a3 = 0.0f;
        for (uint i = 0; i < 8; ++i) {
            const uint lo = ql[i], hi = ql[i + 32], top = qh[i];
            a0 = fma(float(int((lo & 0xF) | ((top & 3) << 4)) - 32), xv[i], a0);
            a1 = fma(float(int((hi & 0xF) | (((top >> 2) & 3) << 4)) - 32), xv[8 + i], a1);
            a2 = fma(float(int((lo >> 4) | (((top >> 4) & 3) << 4)) - 32), xv[16 + i], a2);
            a3 = fma(float(int((hi >> 4) | (((top >> 6) & 3) << 4)) - 32), xv[24 + i], a3);
        }
        const float s = fma(float(sc[0]), a0,
                            fma(float(sc[2]), a1, fma(float(sc[4]), a2, float(sc[6]) * a3)));
        return d * s;
    }

    static inline void dequant16(device const uchar* blk, uint j, uint hf, thread half* out) {
        const uint h = j / 4, k = j % 4, l0 = 16 * hf;
        device const uchar* ql = blk + 64 * h + 32 * (k & 1) + l0;
        device const uchar* qh = blk + 128 + 32 * h + l0;
        const float d = float(*(device const half*)(blk + 208));
        const float dl = d * float(((device const char*)(blk + 192))[2 * j + hf]);
        const uint nshift = 4 * (k >> 1), hshift = 2 * k;
        for (uint i = 0; i < 16; ++i) {
            const int q = int(((ql[i] >> nshift) & 0xF) | (((qh[i] >> hshift) & 3) << 4)) - 32;
            out[i] = half(dl * float(q));
        }
    }
};

static inline float silu(float x) {
    return x / (1.0f + exp(-x));
}
