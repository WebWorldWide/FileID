#!/usr/bin/env python3 -I
"""Compares two directories of last-position logits (NN.f32, little-endian f32).

Usage: compare_logits.py <reference-dir> <candidate-dir>
Prints one JSON line per prompt (top-1 agreement, top-5 overlap, max and mean abs diff, KL
reference-to-candidate, reference top-1/top-2 margin) and a summary line.
"""
import array
import json
import math
import os
import sys


def read(path):
    data = array.array("f")
    with open(path, "rb") as f:
        data.frombytes(f.read())
    return list(data)


def log_softmax(x):
    m = max(x)
    lse = m + math.log(sum(math.exp(v - m) for v in x))
    return [v - lse for v in x]


def top(x, k):
    return sorted(range(len(x)), key=lambda i: (-x[i], i))[:k]


def main():
    ref_dir, cand_dir = sys.argv[1], sys.argv[2]
    rows = []
    for name in sorted(n for n in os.listdir(ref_dir) if n.endswith(".f32")):
        ref, cand = read(os.path.join(ref_dir, name)), read(os.path.join(cand_dir, name))
        diffs = [abs(a - b) for a, b in zip(ref, cand)]
        lr, lc = log_softmax(ref), log_softmax(cand)
        kl = sum(math.exp(a) * (a - b) for a, b in zip(lr, lc))
        t_ref, t_cand = top(ref, 5), top(cand, 5)
        row = {
            "prompt": name[:-4],
            "top1_agree": t_ref[0] == t_cand[0],
            "top5_overlap": len(set(t_ref) & set(t_cand)),
            "max_abs_diff": round(max(diffs), 4),
            "mean_abs_diff": round(sum(diffs) / len(diffs), 5),
            "kl": round(kl, 6),
            "ref_margin": round(ref[t_ref[0]] - ref[t_ref[1]], 4),
        }
        rows.append(row)
        print(json.dumps(row))
    n = len(rows)
    print(json.dumps({
        "prompts": n,
        "top1_agree": sum(r["top1_agree"] for r in rows),
        "mean_top5_overlap": round(sum(r["top5_overlap"] for r in rows) / n, 2),
        "worst_max_abs_diff": max(r["max_abs_diff"] for r in rows),
        "mean_kl": round(sum(r["kl"] for r in rows) / n, 6),
        "top1_disagreements_with_margin_over_0.1": [r["prompt"] for r in rows if not r["top1_agree"] and r["ref_margin"] > 0.1],
    }))


main()
