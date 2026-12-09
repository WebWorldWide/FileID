#!/usr/bin/env python3
"""Writes src/pow10.rs: floor(10^k * 2^s) normalized to [2^127, 2^128) for k in -293..=324, the table the
Żmij float formatter in src/float.rs multiplies by. Exact big-integer arithmetic; --check compares instead of writing.
"""
import sys
from pathlib import Path

MIN, COUNT = -293, 618
MASK = (1 << 64) - 1


def floor_significand(k):
    if k >= 0:
        value = 10**k
        bits = value.bit_length()
        return value << (128 - bits) if bits <= 128 else value >> (bits - 128)
    divisor = 10**-k
    shift = 127 + divisor.bit_length()
    result = (1 << shift) // divisor
    if result.bit_length() == 127:
        result = (1 << (shift + 1)) // divisor
    assert result.bit_length() == 128
    return result


lines = [
    "//! Significands of 10^k for k in -293..=324: floor(10^k * 2^s), normalized to [2^127, 2^128) and split into",
    "//! (high, low) 64-bit halves. Generated exactly with big integers by tools/gen_pow10.py; see DECISIONS.md",
    "//! (2026-12-08).",
    "",
    f"pub(crate) const POW10_MIN: i32 = {MIN};",
    "",
    "#[rustfmt::skip]",
    f"pub(crate) static POW10: [(u64, u64); {COUNT}] = [",
]
for k in range(MIN, MIN + COUNT):
    value = floor_significand(k)
    lines.append(f"    (0x{value >> 64:016x}, 0x{value & MASK:016x}), // {k}")
lines.append("];")
text = "\n".join(lines) + "\n"

target = Path(__file__).resolve().parent.parent / "src" / "pow10.rs"
if "--check" in sys.argv:
    sys.exit(0 if target.read_text() == text else "src/pow10.rs differs from tools/gen_pow10.py output")
target.write_text(text)
