"""Replay a FileID pilot from its saved low-rank weights. Inputs are synthetic only."""
import argparse
import hashlib
import json
import os
from pathlib import Path

from fileid_pilot import CHOICES, REVISION, digest, examples, verify


def held_out(report):
    split, repeats = (4, 12) if report["expanded"] else (2, 6)
    if report.get("suite") == "intent-v1":
        import intent
        rows = intent.examples(split)
    else:
        rows = examples(split, repeats)
    if (hashlib.sha256(json.dumps(rows).encode()).hexdigest() != report["split_hashes"][str(split)]
            or len(rows) != report["adapted"]["total"]):
        raise ValueError("Held-out questions differ from the original evaluation")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("pilot", type=Path)
    parser.add_argument("--transfer", action="store_true", help="Also compare against rules on new question forms")
    args = parser.parse_args()
    verify(args.checkpoint)
    report = json.loads((args.pilot / "report.json").read_text(encoding="utf8"))
    if report.get("suite") == "intent-v1":
        import intent
        if args.transfer:
            parser.error("--transfer evaluates selection adapters only")
        letters = intent.CHOICES
    elif report.get("suite", "selection-v1") == "selection-v1":
        letters = CHOICES
    else:
        parser.error("Unsupported pilot suite")
    rows = held_out(report)
    path = args.pilot / "adapter.safetensors"
    if report["revision"] != REVISION or digest(path) != report["sha256"]:
        raise ValueError("Wrong checkpoint revision or adapter hash")
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1")
    import torch
    from safetensors.torch import load_file
    from transformers import AutoTokenizer, AutoModelForCausalLM

    torch.set_num_threads(6)
    model = AutoModelForCausalLM.from_pretrained(args.checkpoint, local_files_only=True, trust_remote_code=False,
                                                 use_safetensors=True, dtype=torch.float32).eval().requires_grad_(False)
    tokenizer = AutoTokenizer.from_pretrained(args.checkpoint, local_files_only=True, trust_remote_code=False,
                                              padding_side="left")
    prefix = f"model.layers.{len(model.model.layers)-1}.mlp.down_proj"
    if report["target"] != prefix or report["scaling"] != 1:
        raise ValueError("Adapter does not match this architecture")
    weights = load_file(str(path))
    layer = model.model.layers[-1].mlp.down_proj
    a, b = (weights[prefix + f".lora_{key}.weight"] for key in "AB")
    if tuple(a.shape) != (report["rank"], layer.in_features) or tuple(b.shape) != (layer.out_features, report["rank"]):
        raise ValueError("Incorrect adapter dimensions")
    choices = [tokenizer.encode(key, add_special_tokens=False)[0] for key in letters]

    @torch.inference_mode()
    def score(rows):
        correct = dict.fromkeys(report["adapted"]["by_task"], 0)
        for i in range(0, len(rows), 8):
            batch = rows[i:i+8]
            texts = [tokenizer.apply_chat_template([{"role":"user", "content":prompt}], tokenize=False,
                         add_generation_prompt=True, enable_thinking=False) for _, prompt, _ in batch]
            inputs = tokenizer(texts, padding=True, add_special_tokens=False, return_tensors="pt")
            scores = model(**inputs, use_cache=False, logits_to_keep=1).logits[:, -1, choices]
            for (task, _, expected), actual in zip(batch, scores.argmax(-1).tolist()):
                correct[task] += int(actual == expected)
        return correct

    if args.transfer:
        from transfer import challenge
        extra = challenge()
        base = score(extra)
    layer.weight.add_(b @ a)
    correct = score(rows)
    print(json.dumps(dict(correct=sum(correct.values()), total=len(rows), by_task=correct)))
    if correct != report["adapted"]["by_task"] or sum(correct.values()) != report["adapted"]["correct"]:
        raise ValueError("Reloaded model did not reproduce the saved evaluation")

    if args.transfer:
        print(json.dumps(dict(suite="transfer-v1", total=len(extra), rules=len(extra),
                              baseline=base, adapted=score(extra))))


if __name__ == "__main__":
    main()
