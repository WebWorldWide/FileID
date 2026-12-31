"""Offline FileID pilot. Train a final-layer LoRA on generated file-selection tasks."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import random
import time

BASE = "Qwen/Qwen3-0.6B"
REVISION = "c1899de289a04d12100db370d81485cdf75e47ca"
PINS = {
    "model.safetensors": "f47f71177f32bcd101b7573ec9171e6a57f4f4d31148d38e382306f42996874b",
    "config.json": "660db3b73d788119c04535e48cf9be5f55bc3100841a718637ae695b442f27dd",
    "generation_config.json": "2325da0f15bb848e018c5ae071b7943332e9f871d6b60e2ed22ca97d4cb993d2",
    "LICENSE": "832dd9e00a68dd83b3c3fb9f5588dad7dcf337a0db50f7d9483f310cd292e92e",
    "merges.txt": "8831e4f1a044471340f7c0a83d7bd71306a5b867e95fd870f74d0c5308a904d5",
    "README.md": "1ab64a26fcb3b461423b89a433a8c858f1bf8d4086f979cbb3ff878d47cf20e9",
    "tokenizer.json": "aeb13307a71acd8fe81861d94ad54ab689df773318809eed3cbe794b4492dae4",
    "tokenizer_config.json": "d5d09f07b48c3086c508b30d1c9114bd1189145b74e982a265350c923acd8101",
    "vocab.json": "ca10d7e9fb3ed18575dd1e277a2579c16d108e32f27439684afa0e10b1440910",
}
CHOICES = "ABCN"
SEED = 319
TASKS = ("photo", "audio", "largest", "newest")


def digest(path):
    with path.open("rb") as f:
        h = hashlib.sha256()
        for block in iter(lambda: f.read(4 << 20), b""):
            h.update(block)
        return h.hexdigest()


def verify(folder):
    if {f.name for f in folder.iterdir()} != set(PINS):
        raise ValueError("Expected a clean, pinned checkpoint directory")
    for name, expected in PINS.items():
        path = folder / name
        if path.is_symlink() or not path.is_file() or digest(path) != expected:
            raise ValueError(f"Checkpoint mismatch in {name}")


def examples(split, repeats):
    """Disjoint name pools. Each task has the same number of A, B, C and N answers."""
    names = (("oak", "river", "north", "chess", "blue", "boat", "road", "leaf"),
             ("gate", "cloud", "stone", "rose", "paper", "bird", "port", "spring"),
             ("wind", "glass", "tree", "sun", "snow", "light", "park", "tide"),
             ("rug", "leaflet", "grass", "music", "dawn", "cave", "island", "forest"),
             ("fox", "castle", "beach", "night", "chip", "plane", "bike", "flower"))[split]
    rng = random.Random(SEED + split)
    rows = []
    for i in range(repeats):
        for task in TASKS:
            for answer in range(4):
                stems = [name + str(i) for name in rng.sample(names, 3)]
                if task in ("photo", "audio"):
                    extensions = rng.sample(["pdf", "csv", "txt", "zip", "docx", "mp4"], 3)
                    if answer < 3:
                        extensions[answer] = rng.choice(["jpg", "png", "jpeg"] if task == "photo" else ["wav", "mp3", "flac"])
                    items = [name + "." + ext for name, ext in zip(stems, extensions)]
                    question = "Find the photo." if task == "photo" else "Find the audio recording."
                else:
                    nums = rng.sample(range(10, 99), 3)
                    if answer == 3:
                        nums = [nums[0]] * 3
                    else:
                        high = nums.index(max(nums))
                        nums[answer], nums[high] = nums[high], nums[answer]
                    if task == "largest":
                        items = [f"{name}.bin {n} MB" for name, n in zip(stems, nums)]
                        question = "Which file is largest?"
                    else:
                        items = [f"{name}.txt year 19{n}" for name, n in zip(stems, nums)]
                        question = "Which file is newest?"
                prompt = question + " Reply A, B, C or N if no unique match.\n"
                prompt += "\n".join(f"{key}: {value}" for key, value in zip(CHOICES, items))
                rows.append((task, prompt, answer))
    rng.shuffle(rows)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("output", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--intent", action="store_true", help="Classify search intent instead of choosing files")
    mode.add_argument("--expanded", action="store_true", help="Use a larger training set and fresh name groups")
    args = parser.parse_args()
    if args.intent:
        import intent
        choices, tasks = intent.CHOICES, intent.TASKS
    else:
        choices, tasks = CHOICES, TASKS
    verify(args.checkpoint)
    args.output.mkdir(parents=True, exist_ok=False)
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1")
    import torch
    import transformers
    from torch.nn import functional as F
    from safetensors.torch import save_file
    from transformers import AutoTokenizer, AutoModelForCausalLM
    started = time.monotonic()
    torch.manual_seed(SEED)
    torch.set_num_threads(6)
    tokenizer = AutoTokenizer.from_pretrained(args.checkpoint, local_files_only=True, trust_remote_code=False,
                                              padding_side="left")
    model = AutoModelForCausalLM.from_pretrained(args.checkpoint, local_files_only=True, trust_remote_code=False,
                                                 use_safetensors=True, dtype=torch.float32).eval().requires_grad_(False)
    ids = [tokenizer.encode(x, add_special_tokens=False) for x in choices]
    if any(len(x) != 1 for x in ids):
        raise ValueError("Expected single-token choices")
    weights = model.lm_head.weight[[x[0] for x in ids]]
    target = model.model.layers[-1].mlp.down_proj
    norm = model.model.norm
    states = {}

    def capture(key):
        def hook(module, inputs):
            if inputs[0].ndim == 3:
                states[key] = inputs[0][:, -1, :].detach().clone()
        return hook

    # The target is the last residual addition before final RMSNorm. Caching the frozen
    # prefix makes this low-rank update feasible on CPU without changing the forward math.
    h1 = target.register_forward_pre_hook(capture("x"))
    h2 = norm.register_forward_pre_hook(capture("residual"))
    fingerprints = {}

    @torch.no_grad()
    def prepare(split, count):
        rows = intent.examples(split) if args.intent else examples(split, count)
        fingerprints[split] = hashlib.sha256(json.dumps(rows).encode()).hexdigest()
        xs, residuals = [], []
        for i in range(0, len(rows), 8):
            texts = [tokenizer.apply_chat_template([{"role": "user", "content": prompt}], tokenize=False,
                        add_generation_prompt=True, enable_thinking=False) for _, prompt, _ in rows[i:i+8]]
            batch = tokenizer(texts, padding=True, add_special_tokens=False, return_tensors="pt")
            hidden = model.model(**batch, use_cache=False).last_hidden_state[:, -1]
            torch.testing.assert_close(norm(states["residual"]), hidden)
            xs.append(states["x"])
            residuals.append(states["residual"])
            print("split", split, i + len(texts), "/", len(rows), flush=True)
        return torch.cat(xs), torch.cat(residuals), torch.tensor([r[2] for r in rows]), [r[0] for r in rows]

    train = prepare(0, 80 if args.expanded else 12)
    dev = prepare(3, 8) if args.expanded else prepare(1, 4)
    rank = 32 if args.expanded else 8
    a = torch.nn.Parameter(torch.randn(rank, target.in_features) / target.in_features**.5)
    b = torch.nn.Parameter(torch.zeros(target.out_features, rank))
    opt = torch.optim.AdamW([a, b], lr=0.002)

    def logits(data, adapted):
        x, residual = data[:2]
        if adapted:
            residual = residual + F.linear(F.linear(x, a), b)
        return F.linear(norm(residual), weights)

    @torch.no_grad()
    def metrics(data, adapted):
        scores = logits(data, adapted)
        hits = (scores.argmax(-1) == data[2]).tolist()
        return dict(correct=sum(hits), total=len(hits), loss=F.cross_entropy(scores, data[2]).item(),
                    by_task={k: sum(v for t, v in zip(data[3], hits) if t == k) for k in tasks})

    history = []
    best = (float("inf"), 0, a.detach().clone(), b.detach().clone())
    for epoch in range(1, 33 if args.expanded else 17):
        for indices in torch.randperm(len(train[2])).split(16):
            opt.zero_grad()
            loss = F.cross_entropy(logits([field[indices] for field in train[:2]], True), train[2][indices])
            loss.backward()
            torch.nn.utils.clip_grad_norm_([a, b], 1.)
            opt.step()
        val = metrics(dev, True)
        history.append(dict(epoch=epoch, train=metrics(train, True), validation=val))
        if val["loss"] < best[0]:
            best = (val["loss"], epoch, a.detach().clone(), b.detach().clone())
    _, epoch, a, b = best
    print("Selected epoch", epoch, flush=True)
    test = prepare(4, 12) if args.expanded else prepare(2, 6)
    h1.remove()
    h2.remove()
    # Compare the cached update to applying the same adapter directly to the frozen layer.
    with torch.no_grad():
        x, residual = test[0], test[1]
        direct = residual - target(x) + F.linear(x, target.weight + b @ a)
        torch.testing.assert_close(F.linear(norm(direct), weights), logits(test, True), atol=2e-4, rtol=1e-4)
    path = args.output / "adapter.safetensors"
    prefix = f"model.layers.{len(model.model.layers)-1}.mlp.down_proj"
    save_file({prefix+".lora_A.weight": a.contiguous(), prefix+".lora_B.weight": b.contiguous()},
              str(path), metadata={"revision": REVISION, "scaling": "1"})
    report = dict(suite="intent-v1" if args.intent else "selection-v1", base=BASE, revision=REVISION, rank=rank, scaling=1, target=prefix, seed=SEED, expanded=args.expanded,
                  torch=torch.__version__, transformers=transformers.__version__, device="cpu", threads=6,
                  split_hashes=fingerprints, epochs=history, selected=epoch, sha256=digest(path),
                  seconds=round(time.monotonic()-started, 2), baseline=metrics(test, False), adapted=metrics(test, True))
    (args.output / "report.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    print("Held-out", report["baseline"], report["adapted"], flush=True)


if __name__ == "__main__":
    main()
