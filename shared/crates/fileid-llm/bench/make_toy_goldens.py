#!/usr/bin/env python3 -I
"""Builds the toy tokenizer and its goldens from the reference BPE in ref_bpe.py.

Usage: make_toy_goldens.py [golden-dir]   (default: ../tests/golden next to this script)
Writes toy_tokenizer.json (HF tokenizer.json layout) and toy_ids.tsv (hex(text) TAB ids).
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REF = os.path.join(HERE, "ref_bpe.py")
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "tests", "golden")

# ref_bpe.py runs its CLI on import, so load everything except the final call.
source = open(REF, encoding="utf-8").read()
assert source.rstrip().endswith("\nmain()"), "ref_bpe.py layout changed"
ref_ns = {"__name__": "ref_bpe_lib"}
exec(compile(source.rstrip()[: -len("main()")], REF, "exec"), ref_ns)
CHARS = ref_ns["CHARS"]


def as_byte_chars(text):
    return "".join(CHARS[b] for b in text.encode("utf-8"))


vocab = {CHARS[b]: b for b in range(256)}
merge_pairs = [
    (" ", "t"), ("h", "e"), (" t", "he"), ("i", "n"), ("e", "r"), (" ", "a"),
    ("o", "n"), ("a", "t"), (" ", "o"), (" ", "i"), ("o", "r"), (" ", "s"),
    ("l", "l"), ("ll", "o"), ("l", "o"), ("r", "e"), (" ", "w"), ("o", "u"),
    ("e", "s"), ("t", "h"), ("'", "s"), (" ", "h"), ("a", "n"), ("an", "d"),
    ("in", "g"), ("\n", "\n"), ("-", "-"),
]
merges = []
for left, right in merge_pairs:
    pair = (as_byte_chars(left), as_byte_chars(right))
    assert pair[0] in vocab and pair[1] in vocab, (left, right)
    merges.append(f"{pair[0]} {pair[1]}")
    if pair[0] + pair[1] not in vocab:
        vocab[pair[0] + pair[1]] = len(vocab)

added = [
    {"id": len(vocab) + i, "content": content, "special": True}
    for i, content in enumerate(["<|im_start|>", "<|im_end|>", "<|endoftext|>"])
]
tokenizer_path = os.path.join(OUT, "toy_tokenizer.json")
with open(tokenizer_path, "w", encoding="utf-8") as f:
    json.dump({"model": {"type": "BPE", "vocab": vocab, "merges": merges}, "added_tokens": added},
              f, ensure_ascii=False, indent=1)
    f.write("\n")

reference = ref_ns["Bpe"](tokenizer_path)
with open(os.path.join(OUT, "toy_ids.tsv"), "w") as f:
    for text in ref_ns["corpus"]():
        ids = " ".join(map(str, reference.encode(text)))
        f.write(text.encode("utf-8").hex() + "\t" + ids + "\n")
print(len(vocab), "vocabulary entries,", len(merges), "merges")
