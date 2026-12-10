#!/usr/bin/env python3
"""Generates src/tables.rs for fileid-unicode.

Sources, all local (no network):
  * Python's stdlib `unicodedata` (must be Unicode 17.0.0): canonical combining classes, canonical
    decompositions, and composition exclusions (a decomposable scalar whose NFC is not itself).
  * tools/grapheme_break_swift.txt: grapheme-break classes read off Swift's `String.count` by
    tools/probe_grapheme_break.swift. unicodedata has no Grapheme_Cluster_Break, Extended_Pictographic
    or Indic_Conjunct_Break.

  python3 tools/gen_tables.py           # rewrite src/tables.rs
  python3 tools/gen_tables.py --check   # exit 1 if src/tables.rs differs
"""

import sys
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "src" / "tables.rs"
PROBE = ROOT / "tools" / "grapheme_break_swift.txt"

UNICODE_VERSION = "17.0.0"
MAX = 0x110000
S_BASE, S_COUNT = 0xAC00, 11172

# Grapheme classes; must match `Gcb` in src/grapheme.rs. LV/LVT are computed, never stored.
GCB = ["Other", "CR", "LF", "Control", "Extend", "ExtendInCB", "Linker", "ZWJ",
       "RI", "Prepend", "SpacingMark", "L", "V", "T", "ExtPict", "Consonant"]

# NFC quick-check flags; must match src/nfc.rs.
QC_NO, QC_MAYBE = 1, 2


def canonical_decomposition(cp):
    d = unicodedata.decomposition(chr(cp))
    if not d or d.startswith("<"):
        return None
    return [int(x, 16) for x in d.split()]


def nfc_data():
    ccc = [0] * MAX
    decomp = {}
    for cp in range(MAX):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        ccc[cp] = unicodedata.combining(chr(cp))
        if S_BASE <= cp < S_BASE + S_COUNT:
            continue
        d = canonical_decomposition(cp)
        if d is not None:
            assert len(d) in (1, 2), hex(cp)
            decomp[cp] = d
    excluded = {cp for cp in decomp if unicodedata.normalize("NFC", chr(cp)) != chr(cp)}
    pairs = {cp: d for cp, d in decomp.items() if len(d) == 2}
    compose = sorted((d[0], d[1], cp) for cp, d in pairs.items() if cp not in excluded)
    maybe = {b for _, b, _ in compose}
    # Hangul vowels and trailing consonants compose algorithmically.
    maybe |= set(range(0x1161, 0x1176)) | set(range(0x11A8, 0x11C3))
    flags = [0] * MAX
    for cp in excluded:
        flags[cp] |= QC_NO
    for cp in maybe:
        flags[cp] |= QC_MAYBE
    # Every Hangul syllable is QC Yes and decomposes algorithmically: leave it out of the tables.
    return ccc, flags, decomp, excluded, pairs, compose


def gcb_data():
    values = [0] * MAX
    for line in PROBE.read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        rng, cls = line.split()
        lo, hi = (int(x, 16) for x in rng.split(".."))
        for cp in range(lo, hi + 1):
            values[cp] = GCB.index(cls)
    return values


def dedup(seq, bits):
    """Splits seq into blocks of 2**bits, keeps each distinct block once: (flattened blocks, block id per slot)."""
    blocks, ids = {}, []
    for i in range(0, len(seq), 1 << bits):
        ids.append(blocks.setdefault(tuple(seq[i:i + (1 << bits)]), len(blocks)))
    return [v for block in blocks for v in block], ids


def width(n_blocks):
    return 1 if n_blocks <= 256 else 2


def trie(values, end):
    """Smallest trie of three or four levels over values[0:end]. Each level indexes blocks of the one below it;
    returns (bytes, bits per level from the leaves up, arrays from the leaves up, top-level ids)."""
    best = None
    for levels in [(a, b) for a in range(2, 9) for b in range(1, 9)] + \
                  [(a, b, c) for a in range(2, 8) for b in range(1, 7) for c in range(1, 7)]:
        if end % (1 << sum(levels)):
            continue
        arrays, ids, size = [], values[:end], 0
        for bits in levels:
            flat, ids = dedup(ids, bits)
            arrays.append(flat)
        size = len(arrays[0]) + sum(width(len(arrays[k - 1]) >> levels[k - 1]) * len(arrays[k])
                                    for k in range(1, len(levels)))
        size += width(len(arrays[-1]) >> levels[-1]) * len(ids)
        if best is None or size < best[0]:
            best = (size, levels, arrays, ids)
    return best


def rust_array(name, ty, items, per_line=24, fmt="{}", doc=""):
    body = []
    items = list(items)
    for i in range(0, len(items), per_line):
        body.append("    " + ", ".join(fmt.format(x) for x in items[i:i + per_line]) + ",")
    doc = f"/// {doc}\n" if doc else ""
    return doc + f"pub(crate) static {name}: [{ty}; {len(items)}] = [\n" + "\n".join(body) + "\n];\n"


def emit_trie(prefix, values, end):
    size, levels, arrays, top = trie(values, end)
    out = f"// {prefix}: {size} bytes, block bits {levels} from the leaves up.\n"
    out += f"pub(crate) const {prefix}_END: u32 = 0x{end:X};\n"
    names = [f"{prefix}_LEAF"] + [f"{prefix}_L{k}" for k in range(1, len(levels))] + [f"{prefix}_TOP"]
    out += rust_array(names[0], "u8", arrays[0], fmt="0x{:02X}")
    for k in range(1, len(levels)):
        ty = "u8" if width(len(arrays[k - 1]) >> levels[k - 1]) == 1 else "u16"
        out += rust_array(names[k], ty, arrays[k])
    ty = "u8" if width(len(arrays[-1]) >> levels[-1]) == 1 else "u16"
    out += rust_array(names[-1], ty, top)
    shift = sum(levels)
    body = [f"    let i = {names[-1]}[(cp >> {shift}) as usize] as u32;"]
    for k in range(len(levels) - 1, 0, -1):
        shift -= levels[k]
        body.append(f"    let i = {names[k]}[((i << {levels[k]}) | ((cp >> {shift}) & {(1 << levels[k]) - 1})) as usize] as u32;")
    body.append(f"    {names[0]}[((i << {levels[0]}) | (cp & {(1 << levels[0]) - 1})) as usize]")
    out += f"""
/// `cp` must be below `{prefix}_END`.
#[inline(always)]
pub(crate) fn {prefix.lower()}_lookup(cp: u32) -> u8 {{
""" + "\n".join(body) + "\n}\n"
    return out, size


def main():
    if unicodedata.unidata_version != UNICODE_VERSION:
        sys.exit(f"unicodedata is {unicodedata.unidata_version}; the tables are for {UNICODE_VERSION}")
    ccc, flags, decomp, excluded, pairs, compose = nfc_data()

    gcb = gcb_data()
    # One trie for both: an index into PROPS (combining class, quick-check flags, grapheme class) per scalar.
    uni_end = 0x20000
    props = sorted({(ccc[cp], flags[cp], gcb[cp]) for cp in range(uni_end)})
    props.remove((0, 0, 0))
    props.insert(0, (0, 0, 0))
    assert len(props) <= 256
    prop_index = {p: i for i, p in enumerate(props)}
    uni_values = [prop_index[(ccc[cp], flags[cp], gcb[cp])] for cp in range(uni_end)]
    cjk_lo, cjk_hi = 0x2F800, 0x2FA1D
    cjk_prop = prop_index[(0, QC_NO, 0)]
    for cp in range(uni_end, MAX):
        assert ccc[cp] == 0 and flags[cp] == (QC_NO if cjk_lo <= cp <= cjk_hi else 0), hex(cp)

    # Two-scalar decompositions: BMP ones as a u16 key and a (first << 16 | second) value, the rest packed
    # as (cp << 42 | first << 21 | second); both sorted by cp. COMPOSE_INDEX lists primary composites by
    # (first, second) as positions in BMP-then-supplementary order.
    two = sorted(pairs)
    bmp = [cp for cp in two if cp < 0x10000]
    smp = [cp for cp in two if cp >= 0x10000]
    assert all(pairs[cp][0] < 0x10000 and pairs[cp][1] < 0x10000 for cp in bmp)
    position = {cp: i for i, cp in enumerate(bmp + smp)}
    compose_index = [position[cp] for _, _, cp in compose]
    smp_words = [(cp << 42) | (pairs[cp][0] << 21) | pairs[cp][1] for cp in smp]

    # Singletons: the two CJK compatibility blocks as dense u16 arrays (0 = none) with a bit per entry
    # for a plane-2 target; the few others packed as (cp << 21 | target).
    singles = {cp: d[0] for cp, d in decomp.items() if len(d) == 1}
    cjk = []
    for lo, hi in [(0xF900, 0xFAD9), (0x2F800, 0x2FA1D)]:
        low16, plane2 = [], [0] * ((hi - lo + 1 + 31) // 32)
        for cp in range(lo, hi + 1):
            t = singles.pop(cp, 0)
            assert t >> 16 in (0, 2)
            low16.append(t & 0xFFFF)
            if t >> 16:
                plane2[(cp - lo) >> 5] |= 1 << ((cp - lo) & 31)
        cjk.append((lo, hi, low16, plane2))
    assert all(cp < 0x10000 and t < 0x10000 for cp, t in singles.items())
    single_words = [(cp << 16) | t for cp, t in sorted(singles.items())]

    high = []
    for cp in range(uni_end, MAX):
        v = gcb[cp]
        if high and high[-1][1] == cp - 1 and high[-1][2] == v:
            high[-1][1] = cp
        elif v:
            high.append([cp, cp, v])
    for cp in range(S_BASE, S_BASE + S_COUNT):
        assert gcb[cp] == 0

    parts = [
        "// @generated by tools/gen_tables.py from Python's unicodedata "
        f"{unicodedata.unidata_version} and tools/grapheme_break_swift.txt. Do not edit.\n",
        "#![allow(clippy::unreadable_literal)]\n",
        f"pub const UNICODE_VERSION: (u8, u8, u8) = ({UNICODE_VERSION.replace('.', ', ')});\n",
    ]
    uni_trie, uni_size = emit_trie("UNI", uni_values, uni_end)
    parts.append(uni_trie)
    parts.append(rust_array("PROPS", "(u8, u8, u8)", props, per_line=10, fmt="({0[0]}, {0[1]}, {0[2]})",
                            doc="(canonical combining class, quick-check flags, grapheme class) per trie value."))
    parts.append(f"pub(crate) const NFC_CJK_SUPPLEMENT: (u32, u32, u8) = (0x{cjk_lo:X}, 0x{cjk_hi:X}, {cjk_prop});\n")
    seconds = sorted({pairs[cp][1] for cp in bmp})
    assert len(seconds) <= 256
    parts.append(rust_array("PAIR_KEYS", "u16", bmp, per_line=16, fmt="0x{:04X}"))
    parts.append(rust_array("PAIR_FIRSTS", "u16", [pairs[cp][0] for cp in bmp], per_line=16, fmt="0x{:04X}"))
    parts.append(rust_array("PAIR_SECONDS", "u8", [seconds.index(pairs[cp][1]) for cp in bmp], per_line=24,
                            doc="Index into SECONDS per BMP pair."))
    parts.append(rust_array("SECONDS", "u16", seconds, per_line=16, fmt="0x{:04X}"))
    parts.append(rust_array("PAIRS_SMP", "u64", smp_words, per_line=6, fmt="0x{:016X}"))
    parts.append(rust_array("COMPOSE_INDEX", "u16", compose_index, per_line=16))
    parts.append(rust_array("SINGLES", "u32", single_words, per_line=10, fmt="0x{:08X}",
                            doc="BMP singletons outside the CJK blocks: (cp << 16 | target)."))
    for n, (lo, hi, low16, plane2) in enumerate(cjk):
        parts.append(f"pub(crate) const CJK{n}: (u32, u32) = (0x{lo:X}, 0x{hi:X});\n")
        parts.append(rust_array(f"CJK{n}_LOW", "u16", low16, per_line=16, fmt="0x{:04X}"))
        parts.append(rust_array(f"CJK{n}_PLANE2", "u32", plane2, per_line=8, fmt="0x{:08X}"))
    parts.append(rust_array("GCB_HIGH", "(u32, u32, u8)", high, per_line=4, fmt="(0x{0[0]:X}, 0x{0[1]:X}, {0[2]})",
                            doc="Grapheme classes above `UNI_END`: (first, last, class)."))
    text = "\n".join(parts)

    sizes = {
        "trie": uni_size, "props": 3 * len(props),
        "pairs": 5 * len(bmp) + 2 * len(seconds) + 8 * len(smp_words),
        "compose index": 2 * len(compose_index),
        "singles": 4 * len(single_words) + sum(2 * len(c[2]) + 4 * len(c[3]) for c in cjk),
        "gcb high": 12 * len(high),
    }
    print(", ".join(f"{k} {v} B" for k, v in sizes.items()), f"total {sum(sizes.values())} B", file=sys.stderr)
    if "--check" in sys.argv:
        if OUT.read_text() != text:
            sys.exit(f"{OUT} is stale; run tools/gen_tables.py")
        return
    OUT.write_text(text)


if __name__ == "__main__":
    main()
