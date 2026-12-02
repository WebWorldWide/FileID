#!/usr/bin/env python3
"""Generates src/font/cid/{Japan1,GB1,CNS1,Korea1}.bin: CID to UCS-2, two big-endian bytes per CID (0 = none).

usage: gen_cid_tables.py <cMap dir containing Adobe-Japan1/Adobe-Japan1-UCS2 and the other three>
Source: Adobe cmap-resources (BSD-3-Clause, see src/font/cid/NOTICE). Only the first UTF-16 unit
of each mapping is kept, and CIDs mapped to U+FFFD are left empty.
"""
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])
out_dir = Path(__file__).resolve().parent.parent / "src" / "font" / "cid"

def hexes(line):
    return re.findall(r"<([0-9A-Fa-f]*)>", line)

for name in ["Japan1", "GB1", "CNS1", "Korea1"]:
    text = (root / f"Adobe-{name}" / f"Adobe-{name}-UCS2").read_text(errors="replace")
    table = {}
    mode = None
    for line in text.splitlines():
        line = line.strip()
        if line.endswith("beginbfchar"):
            mode = "char"
        elif line.endswith("beginbfrange"):
            mode = "range"
        elif line.startswith("end"):
            mode = None
        elif mode == "char":
            h = hexes(line)
            if len(h) == 2 and len(h[1]) >= 4:
                table[int(h[0], 16)] = int(h[1][:4], 16)
        elif mode == "range":
            h = hexes(line)
            if len(h) == 3 and "[" not in line:
                lo, hi, dst = int(h[0], 16), int(h[1], 16), int(h[2][:4], 16)
                for k in range(hi - lo + 1):
                    table[lo + k] = dst + k
            elif "[" in line and len(h) >= 3:
                lo = int(h[0], 16)
                for k, item in enumerate(h[2:]):
                    table[lo + k] = int(item[:4], 16)
    size = max(table) + 1
    blob = bytearray(size * 2)
    for cid, u in table.items():
        if 0xD800 <= u < 0xE000 or u in (0xFFFD,):
            continue
        blob[cid * 2] = u >> 8
        blob[cid * 2 + 1] = u & 255
    (out_dir / f"{name}.bin").write_bytes(blob)
    print(name, size, len(table))
