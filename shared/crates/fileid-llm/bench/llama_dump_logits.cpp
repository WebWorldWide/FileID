// SPDX-License-Identifier: Apache-2.0
// Dev-only reference harness: links a separately built llama.cpp (MIT) through its public C API. Not shipped.
#include "llama.h"
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <string>
#include <vector>
// usage: dumplogits model prompts outdir threads ngl [add_special]
int main(int argc, char** argv) {
    if (argc < 6) return 2;
    llama_backend_init();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = atoi(argv[5]);
    llama_model* model = llama_model_load_from_file(argv[1], mp);
    if (!model) return 3;
    const llama_vocab* vocab = llama_model_get_vocab(model);
    auto cp = llama_context_default_params();
    cp.n_ctx = 2048; cp.n_batch = 2048; cp.n_ubatch = 2048;
    cp.n_threads = atoi(argv[4]); cp.n_threads_batch = cp.n_threads;
    llama_context* ctx = llama_init_from_model(model, cp);
    if (!ctx) return 4;
    std::ifstream in(argv[2]);
    std::string line; int idx = 0;
    int nv = llama_vocab_n_tokens(vocab);
    while (std::getline(in, line)) {
        bool blank = true; for (char c : line) if (c != ' ' && c != '\t' && c != '\r') blank = false;
        if (blank) continue;
        size_t p;
        while ((p = line.find("\\n")) != std::string::npos) line.replace(p, 2, "\n");
        std::vector<llama_token> t(line.size() + 8);
        int n = llama_tokenize(vocab, line.c_str(), line.size(), t.data(), t.size(), argc > 6 && atoi(argv[6]) != 0, true);
        if (n < 0) return 5;
        t.resize(n);
        llama_memory_clear(llama_get_memory(ctx), true);
        llama_batch b = llama_batch_get_one(t.data(), n);
        if (llama_decode(ctx, b) != 0) return 6;
        float* lg = llama_get_logits_ith(ctx, n - 1);
        char name[64]; snprintf(name, sizeof name, "%s/%02d.f32", argv[3], idx);
        std::ofstream(name, std::ios::binary).write((const char*)lg, sizeof(float) * nv);
        printf("{\"prompt\":%d,\"tokens\":%d}\n", idx, n);
        idx++;
    }
    llama_free(ctx); llama_model_free(model);
}
