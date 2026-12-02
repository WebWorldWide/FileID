// SPDX-License-Identifier: Apache-2.0
// Dev-only harness, not shipped. Links llama.cpp's mtmd (MIT) to produce reference image embeddings.
// Dev-only harness (not shipped): runs llama.cpp's mtmd vision encoder on a P6 PPM and writes the
// projected embeddings as raw little-endian f32 [n_tokens][n_embd_total].
#include "llama.h"
#include "mtmd.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>
#include <fstream>
#include <sstream>

static bool read_ppm(const char * path, int & w, int & h, std::vector<unsigned char> & rgb) {
    std::ifstream f(path, std::ios::binary);
    std::string magic; int maxv;
    f >> magic >> w >> h >> maxv;
    if (magic != "P6" || maxv != 255) return false;
    f.get();
    rgb.resize((size_t)w * h * 3);
    f.read((char *)rgb.data(), rgb.size());
    return (bool)f;
}

int main(int argc, char ** argv) {
    if (argc < 5) { fprintf(stderr, "usage: %s text.gguf mmproj.gguf in.ppm out.f32 [threads] [min_tokens] [max_tokens]\n", argv[0]); return 2; }
    int threads = argc > 5 ? atoi(argv[5]) : 4;
    int min_tok = argc > 6 ? atoi(argv[6]) : -1;
    int max_tok = argc > 7 ? atoi(argv[7]) : -1;
    llama_backend_init();
    llama_model_params mp = llama_model_default_params();
    mp.vocab_only = true;
    llama_model * model = llama_model_load_from_file(argv[1], mp);
    if (!model) { fprintf(stderr, "text model load failed\n"); return 1; }
    mtmd_context_params cp = mtmd_context_params_default();
    cp.use_gpu = false;
    cp.n_threads = threads;
    cp.warmup = false;
    if (min_tok > 0) cp.image_min_tokens = min_tok;
    if (max_tok > 0) cp.image_max_tokens = max_tok;
    mtmd_context * ctx = mtmd_init_from_file(argv[2], model, cp);
    if (!ctx) { fprintf(stderr, "mmproj load failed\n"); return 1; }
    int w, h; std::vector<unsigned char> rgb;
    if (!read_ppm(argv[3], w, h, rgb)) { fprintf(stderr, "bad ppm\n"); return 1; }
    mtmd_bitmap * bmp = mtmd_bitmap_init(w, h, rgb.data());
    mtmd_input_chunks * chunks = mtmd_input_chunks_init();
    std::string marker = mtmd_default_marker();
    mtmd_input_text text; text.text = marker.c_str(); text.add_special = false; text.parse_special = true;
    const mtmd_bitmap * bitmaps[1] = { bmp };
    if (mtmd_tokenize(ctx, chunks, &text, bitmaps, 1) != 0) { fprintf(stderr, "tokenize failed\n"); return 1; }
    for (size_t i = 0; i < mtmd_input_chunks_size(chunks); i++) {
        const mtmd_input_chunk * c = mtmd_input_chunks_get(chunks, i);
        if (mtmd_input_chunk_get_type(c) != MTMD_INPUT_CHUNK_TYPE_IMAGE) continue;
        size_t n = mtmd_input_chunk_get_n_tokens(c);
        const mtmd_image_tokens * it = mtmd_input_chunk_get_tokens_image(c);
        fprintf(stderr, "image tokens %zu nx=%zu ny=%zu\n", n, mtmd_image_tokens_get_nx(it), mtmd_image_tokens_get_ny(it));
        if (mtmd_encode_chunk(ctx, c) != 0) { fprintf(stderr, "encode failed\n"); return 1; }
        int n_embd = argc > 8 ? atoi(argv[8]) : 8192;
        float * e = mtmd_get_output_embd(ctx);
        FILE * out = fopen(argv[4], "wb");
        fwrite(e, sizeof(float), n * (size_t)n_embd, out);
        fclose(out);
        fprintf(stderr, "wrote %zu x %d (n_embd_inp from text model)\n", n, n_embd);
    }
    return 0;
}
