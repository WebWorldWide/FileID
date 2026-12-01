#!/usr/bin/env python3
"""Extract the normative VP8 tables from the text of RFC 6386 and emit src/codec/vp8/tables.rs.

Usage: python3 -I gen_vp8_tables.py RFC6386.txt OUT.rs

Every large table is read twice (the specification text and the reference decoder source in
section 20) and the two copies must match exactly before anything is written.
The code in RFC 6386 is Copyright (c) 2010, 2011, Google Inc. and is distributed under the
3-clause BSD licence reproduced in section 20.26 of the RFC (see the header of the output).
"""
import re
import sys

src = open(sys.argv[1], encoding="utf-8").read()
out_path = sys.argv[2]

lines = []
for line in src.replace("\x0c", "").split("\n"):
    if line.startswith("Bankoski, et al.") or line.startswith("RFC 6386 "):
        continue
    lines.append(line)
text = "\n".join(lines)
text = re.sub(r"/\*.*?\*/", " ", text, flags=re.S)
text = re.sub(r"//[^\n]*", " ", text)


def body(name, occurrence=0):
    hits = [m for m in re.finditer(r"\b" + re.escape(name) + r"\b[^={;]*=\s*\{", text)]
    if len(hits) <= occurrence:
        sys.exit(f"table {name} (occurrence {occurrence}) not found")
    start = hits[occurrence].end() - 1
    depth = 0
    for i in range(start, len(text)):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return text[start : i + 1]
    sys.exit(f"table {name} unterminated")


def ints(chunk):
    return [int(x) for x in re.findall(r"-?\b\d+\b", chunk)]


def shaped(values, dims):
    n = 1
    for d in dims:
        n *= d
    if len(values) != n:
        sys.exit(f"expected {n} values, found {len(values)}")

    def build(flat, dims):
        if len(dims) == 1:
            return flat
        step = len(flat) // dims[0]
        return [build(flat[i * step : (i + 1) * step], dims[1:]) for i in range(dims[0])]

    return build(values, dims)


def both(spec_name, ref_name, dims, spec_occurrence=0):
    spec = ints(body(spec_name, spec_occurrence))
    ref = ints(body(ref_name))
    if spec != ref:
        sys.exit(f"{spec_name} differs from {ref_name}")
    return shaped(spec, dims)


update = both("coeff_update_probs", "k_coeff_entropy_update_probs", [4, 8, 3, 11])
default = both("default_coeff_probs", "k_default_coeff_probs", [4, 8, 3, 11])
kf_bmode = both("kf_bmode_prob", "kf_b_mode_probs", [10, 10, 9], spec_occurrence=1)
dc_q = ints(body("dc_qlookup"))
ac_q = ints(body("ac_qlookup"))
if dc_q != ints(body("dc_q_lookup")) or ac_q != ints(body("ac_q_lookup")):
    sys.exit("quantizer tables differ between spec and reference source")
if len(dc_q) != 128 or len(ac_q) != 128:
    sys.exit("quantizer table length")

zigzag = ints(body("zigzag"))
if len(zigzag) != 16 or sorted(zigzag) != list(range(16)):
    sys.exit("zigzag")
bands = [int(x) for x in re.findall(r"X\((\d)\)", body("bands_x"))]
if len(bands) != 16:
    sys.exit("bands")

pcat = {}
for n in range(1, 7):
    m = re.search(r"Prob Pcat%d\[\]\s*=\s*\{([^}]*)\}" % n, text)
    if not m:
        sys.exit(f"Pcat{n}")
    vals = ints(m.group(1))
    if vals[-1] != 0:
        sys.exit(f"Pcat{n} terminator")
    pcat[n] = vals[:-1]
if [len(pcat[n]) for n in range(1, 7)] != [1, 2, 3, 4, 5, 11]:
    sys.exit("Pcat lengths")

MODES = {"DC_PRED": 0, "V_PRED": 1, "H_PRED": 2, "TM_PRED": 3, "B_PRED": 4}
BMODES = {
    "B_DC_PRED": 0, "B_TM_PRED": 1, "B_VE_PRED": 2, "B_HE_PRED": 3, "B_LD_PRED": 4,
    "B_RD_PRED": 5, "B_VR_PRED": 6, "B_VL_PRED": 7, "B_HD_PRED": 8, "B_HU_PRED": 9,
}
enum_block = re.search(r"B_DC_PRED = 0,[^}]*\}", text).group(0)
order = re.findall(r"B_[A-Z]+_PRED", enum_block)
if order != list(BMODES):
    sys.exit("subblock mode order differs from the assumed numbering")


def tree(name, names):
    raw = body(name)
    toks = re.findall(r"-?[A-Z_]+\w*|-?\d+", raw)
    result = []
    for t in toks:
        neg = t.startswith("-")
        core = t.lstrip("-")
        if core.isdigit():
            result.append(-int(core) if neg else int(core))
        else:
            result.append(-names[core])
    return result


kf_ymode_tree = tree("kf_y_mode_tree", MODES)
uv_tree = tree("uv_mode_tree", MODES)
b_tree = tree("b_mode_tree", BMODES)
seg_text = body("mb_segment_tree")
seg_tree = ints(seg_text)
kf_ymode_prob = ints(body("kf_y_mode_probs"))
kf_uv_prob = ints(body("kf_uv_mode_probs"))
assert kf_ymode_prob == [145, 156, 163, 128] and kf_uv_prob == [142, 114, 183]
assert len(kf_ymode_tree) == 8 and len(uv_tree) == 6 and len(b_tree) == 18 and len(seg_tree) == 6


def flat(name, ty, values, per_line=16):
    rows = []
    for i in range(0, len(values), per_line):
        rows.append("    " + ", ".join(str(v) for v in values[i : i + per_line]) + ",")
    return f"pub const {name}: [{ty}; {len(values)}] = [\n" + "\n".join(rows) + "\n];\n"


def nested(name, ty, arr, dims):
    def render(a, indent):
        pad = "    " * indent
        if isinstance(a[0], list):
            return "[\n" + "".join(f"{pad}    {render(x, indent + 1)},\n" for x in a) + pad + "]"
        return "[" + ", ".join(str(v) for v in a) + "]"

    t = ty
    for d in reversed(dims):
        t = f"[{t}; {d}]"
    return f"pub const {name}: {t} = {render(arr, 0)};\n"


lic_start = src.index("20.26.  LICENSE")
lic_end = src.index("20.27.  PATENTS")
lic = [l for l in src[lic_start:lic_end].replace("\x0c", "").split("\n")
       if not l.startswith(("Bankoski, et al.", "RFC 6386 "))]
lic = [l.strip() for l in lic[1:]]
while lic and not lic[-1]:
    lic.pop()
while lic and not lic[0]:
    lic.pop(0)
licence = "\n".join(("// " + l).rstrip() for l in lic)
if "Redistribution and use in source and binary forms" not in licence or "POSSIBILITY OF SUCH DAMAGE" not in licence:
    sys.exit("licence text not found in section 20.26")
header = (
    "// Generated by tools/gen_vp8_tables.py from the text of RFC 6386 (VP8 Data Format and Decoding Guide).\n"
    "// Do not edit by hand.\n//\n"
    "// The tables are the normative data of RFC 6386. Its code components are used here under the\n"
    "// Simplified BSD licence of section 20.26, reproduced verbatim:\n//\n"
    + licence + "\n\n"
)
parts = [header]
parts.append("pub const DC_PRED: u8 = 0;\npub const V_PRED: u8 = 1;\npub const H_PRED: u8 = 2;\npub const TM_PRED: u8 = 3;\npub const B_PRED: u8 = 4;\n\n")
parts.append("".join(f"pub const {k}: u8 = {v};\n" for k, v in BMODES.items()) + "\n")
parts.append(flat("KF_YMODE_TREE", "i8", kf_ymode_tree))
parts.append(flat("UV_MODE_TREE", "i8", uv_tree))
parts.append(flat("BMODE_TREE", "i8", b_tree))
parts.append(flat("SEGMENT_TREE", "i8", seg_tree))
parts.append(flat("KF_YMODE_PROB", "u8", kf_ymode_prob))
parts.append(flat("KF_UV_MODE_PROB", "u8", kf_uv_prob))
parts.append(nested("KF_BMODE_PROB", "u8", kf_bmode, [10, 10, 9]))
parts.append(nested("COEFF_UPDATE_PROBS", "u8", update, [4, 8, 3, 11]))
parts.append(nested("DEFAULT_COEFF_PROBS", "u8", default, [4, 8, 3, 11]))
parts.append(flat("DC_QLOOKUP", "i32", dc_q, 8))
parts.append(flat("AC_QLOOKUP", "i32", ac_q, 8))
parts.append(flat("ZIGZAG", "usize", zigzag))
parts.append(flat("COEFF_BANDS", "usize", bands))
for n in range(1, 7):
    parts.append(flat(f"PCAT{n}", "u8", pcat[n]))
open(out_path, "w").write("\n".join(parts))
print("ok", out_path)
