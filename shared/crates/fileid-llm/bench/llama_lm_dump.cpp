// SPDX-License-Identifier: Apache-2.0
// Dev-only harness (not shipped): evaluates "<|im_start|>user\n<marker>PROMPT<|im_end|>\n<|im_start|>assistant\n"
// with llama.cpp + mtmd on CPU, and writes every decode call's per-layer outputs and the final logits.
#include "llama.h"
#include "mtmd.h"
#include "mtmd-helper.h"
#include "ggml-backend.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>
#include <fstream>

static std::string g_out;
static int g_call = 0;
static std::vector<float> g_buf;

static bool wanted_t(const ggml_tensor * t) { return t->op == GGML_OP_FLASH_ATTN_EXT; }
static bool wanted(const char * n) {
    return !strncmp(n, "l_out-", 6) || !strncmp(n, "deepstack_out-", 14) || !strcmp(n, "inp_embd") || !strcmp(n, "result_norm") || !strncmp(n, "attn_out-", 9) || !strncmp(n, "Qcur-", 5) || !strncmp(n, "Kcur-", 5) || !strncmp(n, "ffn_inp-", 8) || !strncmp(n, "ffn_out-", 8) || !strncmp(n, "ffn_norm-", 9) || !strncmp(n, "attn_norm-", 10) || !strncmp(n, "kqv_out-", 8) || !strncmp(n, "Vcur-", 5) || !strncmp(n, "ffn_gate-", 9) || !strncmp(n, "ffn_up-", 7) || !strncmp(n, "ffn_swiglu-", 11);
}
static bool cb(struct ggml_tensor * t, bool ask, void *) {
    if (ask) return wanted(t->name) || wanted_t(t);
    if (!wanted(t->name) && !wanted_t(t)) return true;
    if (t->type != GGML_TYPE_F32) return true;
    size_t n = ggml_nelements(t);
    g_buf.resize(n);
    ggml_backend_tensor_get(t, g_buf.data(), 0, n * sizeof(float));
    char path[1024];
    snprintf(path, sizeof(path), "%s/c%d_%s_%lldx%lld.f32", g_out.c_str(), g_call, t->name, (long long)t->ne[0], (long long)t->ne[1]);
    FILE * f = fopen(path, "wb"); fwrite(g_buf.data(), 4, n, f); fclose(f);
    return true;
}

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
    if (argc < 7) { fprintf(stderr, "usage: %s text.gguf mmproj.gguf in.ppm promptfile outdir threads [min] [max] [n_gen] [dump_layers 0/1]\n", argv[0]); return 2; }
    int threads = atoi(argv[6]);
    int min_tok = argc > 7 ? atoi(argv[7]) : -1;
    int max_tok = argc > 8 ? atoi(argv[8]) : -1;
    int n_gen = argc > 9 ? atoi(argv[9]) : 0;
    int dump = argc > 10 ? atoi(argv[10]) : 1;
    g_out = argv[5];
    std::ifstream pf(argv[4]); std::string prompt((std::istreambuf_iterator<char>(pf)), std::istreambuf_iterator<char>());
    while (!prompt.empty() && prompt.back() == '\n') prompt.pop_back();
    llama_backend_init();
    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    llama_model * model = llama_model_load_from_file(argv[1], mp);
    if (!model) return 1;
    llama_context_params lp = llama_context_default_params();
    lp.n_ctx = 4096; lp.n_batch = 2048; lp.n_ubatch = 2048; lp.n_threads = threads; lp.n_threads_batch = threads;
    if (dump) { lp.cb_eval = cb; lp.cb_eval_user_data = nullptr; }
    llama_context * lctx = llama_init_from_model(model, lp);
    if (!lctx) return 1;
    mtmd_context_params cp = mtmd_context_params_default();
    cp.use_gpu = false; cp.n_threads = threads; cp.warmup = false;
    if (getenv("NO_FA")) cp.flash_attn_type = LLAMA_FLASH_ATTN_TYPE_DISABLED;
    if (min_tok > 0) cp.image_min_tokens = min_tok;
    if (max_tok > 0) cp.image_max_tokens = max_tok;
    mtmd_context * ctx = mtmd_init_from_file(argv[2], model, cp);
    if (!ctx) return 1;
    int w, h; std::vector<unsigned char> rgb;
    if (!read_ppm(argv[3], w, h, rgb)) return 1;
    mtmd_bitmap * bmp = mtmd_bitmap_init(w, h, rgb.data());
    mtmd_input_chunks * chunks = mtmd_input_chunks_init();
    std::string text_s = std::string("<|im_start|>user\n") + mtmd_default_marker() + prompt + "<|im_end|>\n<|im_start|>assistant\n";
    mtmd_input_text text; text.text = text_s.c_str(); text.add_special = false; text.parse_special = true;
    const mtmd_bitmap * bitmaps[1] = { bmp };
    if (mtmd_tokenize(ctx, chunks, &text, bitmaps, 1) != 0) { fprintf(stderr, "tokenize failed\n"); return 1; }
    size_t total = 0;
    for (size_t i = 0; i < mtmd_input_chunks_size(chunks); i++) {
        const mtmd_input_chunk * c = mtmd_input_chunks_get(chunks, i);
        size_t n = mtmd_input_chunk_get_n_tokens(c);
        fprintf(stderr, "chunk %zu type %d tokens %zu n_pos %d\n", i, (int)mtmd_input_chunk_get_type(c), n, (int)mtmd_input_chunk_get_n_pos(c));
        total += n;
    }
    fprintf(stderr, "prompt tokens %zu\n", total);
    llama_pos n_past = 0;
    // evaluate chunk by chunk so every decode call has its own index
    for (size_t i = 0; i < mtmd_input_chunks_size(chunks); i++) {
        const mtmd_input_chunk * c = mtmd_input_chunks_get(chunks, i);
        g_call = (int)i;
        bool last = i + 1 == mtmd_input_chunks_size(chunks);
        if (mtmd_helper_eval_chunk_single(ctx, lctx, c, n_past, 0, 2048, last, &n_past) != 0) { fprintf(stderr, "eval failed\n"); return 1; }
    }
    fprintf(stderr, "n_past after prompt %d\n", (int)n_past);
    const llama_vocab * vocab = llama_model_get_vocab(model);
    int n_vocab = llama_vocab_n_tokens(vocab);
    float * lg = llama_get_logits_ith(lctx, -1);
    { std::string p = g_out + "/logits.f32"; FILE * f = fopen(p.c_str(), "wb"); fwrite(lg, 4, n_vocab, f); fclose(f); }
    std::vector<llama_token> ids;
    for (int k = 0; k < n_gen; k++) {
        float * l = llama_get_logits_ith(lctx, -1);
        int best = 0; for (int v = 1; v < n_vocab; v++) if (l[v] > l[best]) best = v;
        ids.push_back(best);
        if (llama_vocab_is_eog(vocab, best)) break;
        llama_batch b = llama_batch_get_one(&ids.back(), 1);
        g_call = 1000 + k;
        if (llama_decode(lctx, b) != 0) break;
        n_past++;
    }
    { std::string p = g_out + "/ids.txt"; FILE * f = fopen(p.c_str(), "w"); for (auto t : ids) fprintf(f, "%d\n", (int)t); fclose(f); }
    return 0;
}
