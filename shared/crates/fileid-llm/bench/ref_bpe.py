#!/usr/bin/env python3 -I
"""Reference byte-level BPE written from the published algorithm, independent of the Rust code.

Usage: ref_bpe.py <tokenizer.json> <golden-dir>
Writes pretokenize.tsv (vocabulary-free) and ids.tsv. Lines are hex(utf8 text) TAB payload.
"""
import json
import random
import re
import sys
import unicodedata


def class_of(prefixes):
    chars = [chr(c) for c in range(0x110000) if unicodedata.category(chr(c)).startswith(prefixes)]
    return "".join("\\" + c if c in "\\]^-[" else c for c in chars)


LETTER, NUMBER = class_of("L"), class_of("N")
SPACE = "\t\n\x0b\x0c\r \x85\xa0  -     　"
PATTERN = re.compile(
    rf"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n{LETTER}{NUMBER}]?[{LETTER}]+|[{NUMBER}]"
    rf"| ?[^{SPACE}{LETTER}{NUMBER}]+[\r\n]*|[{SPACE}]*[\r\n]+|[{SPACE}]+(?![^{SPACE}])|[{SPACE}]+"
)


def byte_to_char():
    keep = list(range(0x21, 0x7F)) + list(range(0xA1, 0xAD)) + list(range(0xAE, 0x100))
    table, extra = {}, 0
    for b in range(256):
        if b in keep:
            table[b] = chr(b)
        else:
            table[b] = chr(256 + extra)
            extra += 1
    return table


CHARS = byte_to_char()

HANDWRITTEN = [
    "Hello, world!", "The capital of France is", "  leading and trailing  ", "tabs\tand\nnewlines\n\n\nend",
    "don't can't I'll we're they've she'd I'm it's", "x = foo(bar[1], {'a': 2});  # comment",
    "def f(x):\n    return x * 2\n\n\nprint(f(21))\n", "fn main() {\n    println!(\"hi\");\n}\n",
    "日本語のテキストをトークン化します。", "你好，世界！这是一个测试。", "안녕하세요 세계", "Привет, мир! Это тест.",
    "مرحبا بالعالم", "שלום עולם", "नमस्ते दुनिया", "emoji 😀🎉👍🏽 and flags 🇫🇷", "1234567890 3.14159 1,000,000",
    "https://example.com/path?q=1&r=2#frag", "a\r\nb\r\n\r\nc", "    indented four", "trailing newline\n",
    "<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n", "<think>reason</think> done", "<|endoftext|>",
    "<|im_start|", "<<|im_end|>>", "mixed<|im_end|>text<|im_start|>more", "", " ", "\n", "  ", "a", "ab  cd",
    "Zero​width and non breaking", "tic-tac-toe, e-mail, co-op", "CamelCaseIdentifier snake_case_name",
    "ALL CAPS SHOUTING!!!", "...", "?!", "- item\n- item two\n", "\"quoted\" 'single' `tick`",
    "é café naïve", "Ünïcödé", "1\n2\n3", "word.\n\nNext paragraph.", "\t\ttabs", "a \n b", "a  \n  b",
]
FRAGMENTS = [
    "the", " the", "The", " quick", "brown", " fox", "'s", "'re", " don't", "123", "45", " 6", "!", "?!", ".", ",", " -",
    "\n", "\n\n", " ", "  ", "\t", "日本", "語", "é", " café", "😀", "_", "foo_bar", "(", ")", "{", "}", ";", "=", "==",
    "<|im_start|>", "<|im_end|>", "Ünï", "Привет", "مرحبا", "\r\n", "x", "Y", "https://", ".com",
]


def pretokenize(text):
    return [m.group(0) for m in PATTERN.finditer(text)]


class Bpe:
    def __init__(self, path):
        data = json.load(open(path, encoding="utf-8"))
        self.vocab = data["model"]["vocab"]
        merges = data["model"]["merges"]
        merges = [tuple(m.split(" ")) if isinstance(m, str) else tuple(m) for m in merges]
        self.rank = {pair: i for i, pair in enumerate(merges)}
        self.added = sorted(((a["content"], a["id"]) for a in data["added_tokens"]), key=lambda t: -len(t[0]))

    def bpe(self, piece):
        word = [CHARS[b] for b in piece.encode("utf-8")]
        while len(word) > 1:
            pairs = [(self.rank.get((word[i], word[i + 1]), 1 << 60), i) for i in range(len(word) - 1)]
            best, at = min(pairs)
            if best == 1 << 60:
                break
            word[at : at + 2] = [word[at] + word[at + 1]]
        return word

    def encode_plain(self, text):
        return [self.vocab[tok] for piece in pretokenize(text) for tok in self.bpe(piece)]

    def encode(self, text):
        ids, plain, i = [], 0, 0
        while i < len(text):
            hit = next(((s, t) for s, t in self.added if text.startswith(s, i)), None)
            if hit:
                ids += self.encode_plain(text[plain:i]) + [hit[1]]
                i += len(hit[0])
                plain = i
            else:
                i += 1
        return ids + self.encode_plain(text[plain:])


def corpus():
    rng = random.Random(20261201)
    texts = list(HANDWRITTEN)
    for _ in range(170):
        texts.append("".join(rng.choice(FRAGMENTS) for _ in range(rng.randint(1, 12))))
    for text in texts:
        assert unicodedata.normalize("NFC", text) == text, repr(text)
    return texts


def main():
    ref, out = Bpe(sys.argv[1]), sys.argv[2]
    texts = corpus()
    hexed = lambda s: s.encode("utf-8").hex()
    with open(f"{out}/pretokenize.tsv", "w") as f:
        for text in texts:
            f.write(hexed(text) + "\t" + ",".join(hexed(p) for p in pretokenize(text)) + "\n")
    with open(f"{out}/ids.tsv", "w") as f:
        for text in texts:
            f.write(hexed(text) + "\t" + " ".join(map(str, ref.encode(text))) + "\n")
    print(len(texts), "cases")


main()
