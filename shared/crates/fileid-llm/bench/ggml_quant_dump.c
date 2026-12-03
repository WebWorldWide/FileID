// SPDX-License-Identifier: MIT
// Dev-only harness: writes random blocks of each quantisation type, their dequantised floats, and
// llama.cpp's vec_dot results against a quantised activation, for tests/ggml_reference.rs.
// Build against a llama.cpp checkout and its ggml libraries (see the crate README).
//   cc -O1 -I<llama.cpp>/ggml/include ggml_quant_dump.c -L<build>/bin -lggml-base -lggml-cpu -lggml -o ggml_quant_dump
//   DYLD_LIBRARY_PATH=<build>/bin ./ggml_quant_dump <out-dir>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "ggml-cpu.h"
#include "ggml.h"

static uint64_t state = 0x9e3779b97f4a7c15ull;
static uint64_t next(void) {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    return state;
}

static uint16_t random_half(float scale) {
    float u = (float)(next() >> 40) / (float)(1 << 24) * 2.0f - 1.0f;
    float v = u * scale;
    return ggml_fp32_to_fp16(v);
}

static void fill_block(enum ggml_type type, uint8_t *block, size_t bytes) {
    for (size_t i = 0; i < bytes; i++) block[i] = (uint8_t)next();
    uint16_t d = random_half(0.05f), m = random_half(0.05f);
    switch (type) {
    case GGML_TYPE_Q4_0:
    case GGML_TYPE_Q5_0:
        memcpy(block, &d, 2);
        break;
    case GGML_TYPE_Q4_1:
    case GGML_TYPE_Q5_1:
    case GGML_TYPE_Q4_K:
    case GGML_TYPE_Q5_K:
        memcpy(block, &d, 2);
        memcpy(block + 2, &m, 2);
        break;
    case GGML_TYPE_Q6_K:
        memcpy(block + bytes - 2, &d, 2);
        break;
    default:
        break;
    }
}

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    const enum ggml_type types[] = {GGML_TYPE_Q4_0, GGML_TYPE_Q4_1, GGML_TYPE_Q5_0, GGML_TYPE_Q5_1,
                                    GGML_TYPE_Q4_K, GGML_TYPE_Q5_K, GGML_TYPE_Q6_K, GGML_TYPE_BF16};
    const int blocks = 64;
    const int rows = 8;
    for (size_t t = 0; t < sizeof types / sizeof *types; t++) {
        enum ggml_type type = types[t];
        const struct ggml_type_traits *tr = ggml_get_type_traits(type);
        const struct ggml_type_traits_cpu *cpu = ggml_get_type_traits_cpu(type);
        size_t bs = ggml_type_size(type);
        int64_t bn = ggml_blck_size(type);
        char path[512];
        snprintf(path, sizeof path, "%s/%s.blocks", argv[1], tr->type_name);
        FILE *f = fopen(path, "wb");
        uint8_t *data = malloc(bs * blocks);
        for (int b = 0; b < blocks; b++) {
            if (type == GGML_TYPE_BF16) {
                for (size_t i = 0; i < bs; i++) data[b * bs + i] = (uint8_t)next();
            } else {
                fill_block(type, data + b * bs, bs);
            }
        }
        fwrite(data, bs, blocks, f);
        fclose(f);
        float *out = malloc(sizeof(float) * bn * blocks);
        tr->to_float(data, out, bn * blocks);
        snprintf(path, sizeof path, "%s/%s.f32", argv[1], tr->type_name);
        f = fopen(path, "wb");
        fwrite(out, sizeof(float), bn * blocks, f);
        fclose(f);

        // vec_dot of `rows` rows (each blocks*bn wide) against one activation
        int64_t n = bn * blocks;
        float *act = malloc(sizeof(float) * n);
        for (int64_t i = 0; i < n; i++) act[i] = ((float)(next() >> 40) / (float)(1 << 24) * 2.0f - 1.0f) * 3.0f;
        snprintf(path, sizeof path, "%s/%s.act", argv[1], tr->type_name);
        f = fopen(path, "wb");
        fwrite(act, sizeof(float), n, f);
        fclose(f);
        enum ggml_type vt = cpu->vec_dot_type;
        const struct ggml_type_traits_cpu *vcpu = ggml_get_type_traits_cpu(vt);
        const struct ggml_type_traits *vtr = ggml_get_type_traits(vt);
        size_t vbytes = ggml_row_size(vt, n);
        uint8_t *qact = malloc(vbytes);
        vcpu->from_float(act, qact, n);
        snprintf(path, sizeof path, "%s/%s.qact", argv[1], tr->type_name);
        f = fopen(path, "wb");
        fwrite(qact, 1, vbytes, f);
        fclose(f);
        (void)vtr;
        // row r uses blocks shifted so every row differs: rows are consecutive groups of `blocks` blocks
        // from a second random buffer
        size_t rbytes = ggml_row_size(type, n);
        uint8_t *rdata = malloc(rbytes * rows);
        for (int r = 0; r < rows; r++)
            for (int b = 0; b < blocks; b++) {
                if (type == GGML_TYPE_BF16) {
                    for (size_t i = 0; i < bs; i++) rdata[r * rbytes + b * bs + i] = (uint8_t)next();
                } else {
                    fill_block(type, rdata + r * rbytes + b * bs, bs);
                }
            }
        snprintf(path, sizeof path, "%s/%s.rows", argv[1], tr->type_name);
        f = fopen(path, "wb");
        fwrite(rdata, rbytes, rows, f);
        fclose(f);
        float res[8];
        for (int r = 0; r < rows; r++) cpu->vec_dot(n, &res[r], 0, rdata + r * rbytes, 0, qact, 0, 1);
        snprintf(path, sizeof path, "%s/%s.dot", argv[1], tr->type_name);
        f = fopen(path, "wb");
        fwrite(res, sizeof(float), rows, f);
        fclose(f);
        printf("%s: block %zu bytes, %lld elems, vec_dot_type %s\n", tr->type_name, bs, (long long)bn, vtr->type_name);
        free(data); free(out); free(act); free(qact); free(rdata);
    }
    return 0;
}
