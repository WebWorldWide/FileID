#!/usr/bin/env python3
"""Compares fileid-unicode with Python's unicodedata (NFC) and with Swift on macOS (String.count and
precomposedStringWithCanonicalMapping) over every scalar and a few million constructed sequences.

  cargo build --release --example oracle
  swiftc -O tools/swift_oracle.swift -o /tmp/swift_oracle
  python3 tools/verify.py --rust <target>/release/examples/oracle --swift /tmp/swift_oracle \\
      [--names names.txt] [--grapheme-test <unicode-segmentation>/tests/testdata/mod.rs] \\
      [--normalization-test NormalizationTest.txt]

--names takes one file or folder name per line (real names: copies of names only). --grapheme-test reads
the GraphemeBreakTest cases a local unicode-segmentation checkout embeds; --normalization-test reads the
inputs (all five columns) of any NormalizationTest.txt. Prints mismatches per check; exits 1 if Rust
differs from Swift on a count, or from Python on NFC.
"""

import argparse
import random
import re
import subprocess
import sys
import unicodedata
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCALARS = [cp for cp in range(0x110000) if not 0xD800 <= cp <= 0xDFFF]


def hexs(cps):
    return " ".join(f"{cp:04X}" for cp in cps)


def nfc_pool():
    pool = []
    for cp in SCALARS:
        c = chr(cp)
        d = unicodedata.decomposition(c)
        if unicodedata.combining(c) or (d and not d.startswith("<")) or unicodedata.normalize("NFC", c) != c:
            pool.append(cp)
    pool += list(range(0x1100, 0x1113)) + list(range(0x1161, 0x1176)) + list(range(0x11A8, 0x11C3))
    pool += [0xAC00, 0xAC01, 0xD7A3, 0x61, 0x65, 0x4F, 0x3B1, 0x3C9, 0x438, 0x915, 0x9C7, 0xB47, 0x4E00, 0x1F600]
    return pool


def gcb_reps(rng):
    by_class = {}
    for line in (HERE / "grapheme_break_swift.txt").read_text().splitlines():
        if line.startswith("#"):
            continue
        r, cls = line.split()
        lo, hi = (int(x, 16) for x in r.split(".."))
        by_class.setdefault(cls, []).extend([lo, hi, rng.randint(lo, hi)])
    by_class["LV"] = [0xAC00, 0xAC1C, 0xD788]
    by_class["LVT"] = [0xAC01, 0xAC1B, 0xD7A3]
    by_class["Other"] = [0x61, 0x4E00, 0x378, 0x10FFFF, 0x16D63, 0x1000]
    reps = {cls: sorted(set(v))[:2] + rng.sample(sorted(set(v)), min(4, len(set(v)))) for cls, v in by_class.items()}
    return reps


def corpus(args):
    rng = random.Random(20261210)
    sets = {"every scalar": [[cp] for cp in SCALARS]}
    pool = nfc_pool()
    sets["nfc sequences"] = [[rng.choice(pool) for _ in range(rng.randint(2, 8))] for _ in range(1_000_000)]
    reps = gcb_reps(rng)
    small = sorted({v[0] for v in reps.values()} | {v[-1] for v in reps.values()})
    flat = sorted({cp for v in reps.values() for cp in v})
    sets["class pairs"] = [[a, b] for a in flat for b in flat]
    sets["class triples"] = [[a, b, c] for a in small for b in small for c in small]
    sets["class sequences"] = [[rng.choice(flat) for _ in range(rng.randint(2, 12))] for _ in range(600_000)]
    if args.names:
        sets["names"] = [[ord(c) for c in line] for line in Path(args.names).read_text(errors="surrogateescape").splitlines()
                         if line and not any(0xDC80 <= ord(c) <= 0xDCFF for c in line)]
    expected = {}
    if args.grapheme_test:
        cases = re.findall(r'\("((?:\\u\{[0-9a-f]+\})+)", &\[((?:"(?:\\u\{[0-9a-f]+\})+",?\s*)+)\]',
                           Path(args.grapheme_test).read_text().split("TEST_WORD")[0])
        seqs = []
        for s, parts in cases:
            cps = [int(x, 16) for x in re.findall(r"\\u\{([0-9a-f]+)\}", s)]
            seqs.append(cps)
            expected[hexs(cps)] = len(re.findall(r'"', parts)) // 2
        sets["GraphemeBreakTest"] = seqs
    if args.normalization_test:
        seqs = []
        for line in Path(args.normalization_test).read_text().splitlines():
            if line and not line.startswith(("#", "@")):
                for col in line.split(";")[:5]:
                    seqs.append([int(x, 16) for x in col.split()])
        sets["NormalizationTest inputs"] = seqs
    return sets, expected


def run(binary, lines):
    p = subprocess.run([binary], input="\n".join(lines) + "\n", capture_output=True, text=True, check=True)
    return p.stdout.splitlines()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rust", required=True)
    ap.add_argument("--swift")
    ap.add_argument("--names")
    ap.add_argument("--grapheme-test")
    ap.add_argument("--normalization-test")
    ap.add_argument("--examples", type=int, default=6)
    args = ap.parse_args()
    print(f"Python unicodedata {unicodedata.unidata_version}")
    sets, expected = corpus(args)
    failed = False
    for name, seqs in sets.items():
        lines = [hexs(s) for s in seqs]
        rust = run(args.rust, lines)
        swift = run(args.swift, lines) if args.swift else None
        bad = {"count vs Swift": [], "NFC vs Python": [], "NFC vs Swift": [], "count vs GraphemeBreakTest": [],
               "Swift vs GraphemeBreakTest": []}
        for i, line in enumerate(lines):
            r_count, r_nfc = rust[i].split(";")
            py = hexs(ord(c) for c in unicodedata.normalize("NFC", "".join(chr(cp) for cp in seqs[i])))
            if r_nfc != py:
                bad["NFC vs Python"].append((line, r_nfc, py))
            if swift:
                s_count, s_nfc = swift[i].split(";")
                if r_count != s_count:
                    bad["count vs Swift"].append((line, r_count, s_count))
                if r_nfc != s_nfc:
                    bad["NFC vs Swift"].append((line, r_nfc, s_nfc))
            if line in expected and int(r_count) != expected[line]:
                bad["count vs GraphemeBreakTest"].append((line, r_count, expected[line]))
            if swift and line in expected and int(s_count) != expected[line]:
                bad["Swift vs GraphemeBreakTest"].append((line, s_count, expected[line]))
        report = ", ".join(f"{k} {len(v)}" for k, v in bad.items() if v or "GraphemeBreakTest" not in k)
        print(f"{name}: {len(lines)} strings; mismatches: {report}")
        for k, v in bad.items():
            for example in v[:args.examples]:
                print(f"    {k}: {example}")
        failed |= bool(bad["count vs Swift"] or bad["NFC vs Python"])
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
