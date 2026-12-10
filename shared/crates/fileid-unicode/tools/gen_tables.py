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


def trie(values, end, nibble=False):
    """Smallest three-level trie over values[0:end]: stage0[cp >> (L+M)] -> mid block, stage1 -> leaf block."""
    best = None
    for leaf_bits in range(3, 9):
        for mid_bits in range(1, 9):
            if (end >> (leaf_bits + mid_bits)) << (leaf_bits + mid_bits) != end:
                continue
            leaves, leaf_ids = {}, []
            for i in range(0, end, 1 << leaf_bits):
                block = tuple(values[i:i + (1 << leaf_bits)])
                leaf_ids.append(leaves.setdefault(block, len(leaves)))
            mids, mid_ids = {}, []
            for i in range(0, len(leaf_ids), 1 << mid_bits):
                block = tuple(leaf_ids[i:i + (1 << mid_bits)])
                mid_ids.append(mids.setdefault(block, len(mids)))
            leaf_bytes = len(leaves) << leaf_bits
            if nibble:
                leaf_bytes //= 2
            mid_width = 1 if len(leaves) <= 256 else 2
            stage0_width = 1 if len(mids) <= 256 else 2
            size = leaf_bytes + mid_width * (len(mids) << mid_bits) + stage0_width * len(mid_ids)
            if best is None or size < best[0]:
                best = (size, leaf_bits, mid_bits, leaves, mids, mid_ids, mid_width, stage0_width)
    return best


def rust_array(name, ty, items, per_line=24, fmt="{}", doc=""):
    body = []
    items = list(items)
    for i in range(0, len(items), per_line):
        body.append("    " + ", ".join(fmt.format(x) for x in items[i:i + per_line]) + ",")
    doc = f"/// {doc}\n" if doc else ""
    return doc + f"pub(crate) static {name}: [{ty}; {len(items)}] = [\n" + "\n".join(body) + "\n];\n"


def emit_trie(prefix, values, end, nibble=False):
    size, leaf_bits, mid_bits, leaves, mids, mid_ids, mid_width, stage0_width = trie(values, end, nibble)
    leaf = [v for block in leaves for v in block]
    if nibble:
        assert max(leaf) < 16
        leaf = [leaf[i] | (leaf[i + 1] << 4) for i in range(0, len(leaf), 2)]
    mid = [v for block in mids for v in block]
    t0 = "u8" if stage0_width == 1 else "u16"
    t1 = "u8" if mid_width == 1 else "u16"
    out = f"// {prefix}: {size} bytes, leaf blocks of {1 << leaf_bits}, mid blocks of {1 << mid_bits}.\n"
    out += f"pub(crate) const {prefix}_END: u32 = 0x{end:X};\n"
    out += rust_array(f"{prefix}_STAGE0", t0, mid_ids)
    out += rust_array(f"{prefix}_STAGE1", t1, mid)
    out += rust_array(f"{prefix}_LEAF", "u8", leaf, fmt="0x{:02X}")
    mask_leaf = (1 << leaf_bits) - 1
    mask_mid = (1 << mid_bits) - 1
    leaf_index = f"((leaf << {leaf_bits}) | (cp & {mask_leaf})) as usize"
    if nibble:
        read = f"let i = {leaf_index};\n    ({prefix}_LEAF[i >> 1] >> ((i & 1) << 2)) & 0xF"
    else:
        read = f"{prefix}_LEAF[{leaf_index}]"
    out += f"""
/// `cp` must be below `{prefix}_END`.
#[inline(always)]
pub(crate) fn {prefix.lower()}_lookup(cp: u32) -> u8 {{
    let mid = {prefix}_STAGE0[(cp >> {leaf_bits + mid_bits}) as usize] as u32;
    let leaf = {prefix}_STAGE1[((mid << {mid_bits}) | ((cp >> {leaf_bits}) & {mask_mid})) as usize] as u32;
    {read}
}}
"""
    return out, size


def main():
    if unicodedata.unidata_version != UNICODE_VERSION:
        sys.exit(f"unicodedata is {unicodedata.unidata_version}; the tables are for {UNICODE_VERSION}")
    ccc, flags, decomp, excluded, pairs, compose = nfc_data()

    # NFC properties: an index into NFC_PROPS (ccc, flags) per scalar.
    props = sorted({(ccc[cp], flags[cp]) for cp in range(MAX)})
    props.remove((0, 0))
    props.insert(0, (0, 0))
    assert len(props) <= 256
    prop_index = {p: i for i, p in enumerate(props)}
    nfc_values = [prop_index[(ccc[cp], flags[cp])] for cp in range(MAX)]
    cjk_lo, cjk_hi = 0x2F800, 0x2FA1D
    cjk_prop = prop_index[(0, QC_NO)]
    nfc_end = 0x1F000
    for cp in range(nfc_end, MAX):
        want = cjk_prop if cjk_lo <= cp <= cjk_hi else 0
        assert nfc_values[cp] == want, hex(cp)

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

    gcb = gcb_data()
    gcb_end = 0x20000
    high = []
    for cp in range(gcb_end, MAX):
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
    nfc_trie, nfc_size = emit_trie("NFC", nfc_values, nfc_end)
    parts.append(nfc_trie)
    parts.append(rust_array("NFC_PROPS", "(u8, u8)", props, per_line=12, fmt="({0[0]}, {0[1]})",
                            doc="(canonical combining class, quick-check flags) per NFC trie value."))
    parts.append(f"pub(crate) const NFC_CJK_SUPPLEMENT: (u32, u32, u8) = (0x{cjk_lo:X}, 0x{cjk_hi:X}, {cjk_prop});\n")
    parts.append(rust_array("PAIR_KEYS", "u16", bmp, per_line=16, fmt="0x{:04X}"))
    parts.append(rust_array("PAIR_VALUES", "u32", [(pairs[cp][0] << 16) | pairs[cp][1] for cp in bmp], per_line=10, fmt="0x{:08X}"))
    parts.append(rust_array("PAIRS_SMP", "u64", smp_words, per_line=6, fmt="0x{:016X}"))
    parts.append(rust_array("COMPOSE_INDEX", "u16", compose_index, per_line=16))
    parts.append(rust_array("SINGLES", "u32", single_words, per_line=10, fmt="0x{:08X}",
                            doc="BMP singletons outside the CJK blocks: (cp << 16 | target)."))
    for n, (lo, hi, low16, plane2) in enumerate(cjk):
        parts.append(f"pub(crate) const CJK{n}: (u32, u32) = (0x{lo:X}, 0x{hi:X});\n")
        parts.append(rust_array(f"CJK{n}_LOW", "u16", low16, per_line=16, fmt="0x{:04X}"))
        parts.append(rust_array(f"CJK{n}_PLANE2", "u32", plane2, per_line=8, fmt="0x{:08X}"))
    gcb_trie, gcb_size = emit_trie("GCB", gcb, gcb_end, nibble=True)
    parts.append(gcb_trie)
    parts.append(rust_array("GCB_HIGH", "(u32, u32, u8)", high, per_line=4, fmt="(0x{0[0]:X}, 0x{0[1]:X}, {0[2]})",
                            doc="Grapheme classes above `GCB_END`: (first, last, class)."))
    text = "\n".join(parts)

    sizes = {
        "nfc trie": nfc_size, "nfc props": 2 * len(props), "pairs": 6 * len(bmp) + 8 * len(smp_words),
        "compose index": 2 * len(compose_index),
        "singles": 4 * len(single_words) + sum(2 * len(c[2]) + 4 * len(c[3]) for c in cjk),
        "gcb trie": gcb_size, "gcb high": 12 * len(high),
    }
    print(", ".join(f"{k} {v} B" for k, v in sizes.items()), f"total {sum(sizes.values())} B", file=sys.stderr)
    if "--check" in sys.argv:
        if OUT.read_text() != text:
            sys.exit(f"{OUT} is stale; run tools/gen_tables.py")
        return
    OUT.write_text(text)


if __name__ == "__main__":
    main()
