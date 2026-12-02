#!/usr/bin/env python3
"""Fail when a shipped Rust binary still carries its symbol table.

Release profiles ask rustc for `strip = "symbols"`, but on macOS the toolchain
strips through `rust-objcopy`, which can fail to load its LLVM library and only
prints a warning, leaving a binary about a third larger. The release builds run
`strip -x` afterwards; this check proves it worked.

Mach-O: fails when the symbol table keeps local symbols. ELF: fails when a
`.symtab` section exists. PE: fails when the COFF header lists symbols; MSVC
images keep theirs in a separate PDB and list none.
"""

from __future__ import annotations

import struct
import sys
from pathlib import Path

MH_MAGIC_64 = 0xFEEDFACF
FAT_MAGIC = 0xCAFEBABE
LC_DYSYMTAB = 0x0B
ELF_MAGIC = b"\x7fELF"
SHT_SYMTAB = 2

# A stripped Rust binary keeps a handful of local symbols from the linker.
MACHO_LOCAL_SYMBOL_LIMIT = 64


def macho_local_symbols(data: bytes, base: int = 0) -> int:
    (magic,) = struct.unpack_from("<I", data, base)
    if magic != MH_MAGIC_64:
        raise ValueError("not a 64-bit little-endian Mach-O image")
    ncmds = struct.unpack_from("<I", data, base + 16)[0]
    offset = base + 32
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", data, offset)
        if cmd == LC_DYSYMTAB:
            return struct.unpack_from("<I", data, offset + 12)[0]
        offset += size
    return 0


def macho_slices(data: bytes) -> list[int]:
    (magic,) = struct.unpack_from(">I", data, 0)
    if magic != FAT_MAGIC:
        return [0]
    count = struct.unpack_from(">I", data, 4)[0]
    return [struct.unpack_from(">5I", data, 8 + 20 * i)[2] for i in range(count)]


def elf_has_symtab(data: bytes) -> bool:
    if data[4] != 2 or data[5] != 1:
        raise ValueError("not a 64-bit little-endian ELF image")
    shoff = struct.unpack_from("<Q", data, 0x28)[0]
    shentsize, shnum = struct.unpack_from("<HH", data, 0x3A)
    return any(
        struct.unpack_from("<I", data, shoff + i * shentsize + 4)[0] == SHT_SYMTAB
        for i in range(shnum)
    )


def pe_symbol_count(data: bytes) -> int:
    (header,) = struct.unpack_from("<I", data, 0x3C)
    if data[header : header + 4] != b"PE\0\0":
        raise ValueError("not a PE image")
    return struct.unpack_from("<I", data, header + 16)[0]


def problem(path: Path) -> str | None:
    data = path.read_bytes()
    if data[:4] == ELF_MAGIC:
        return "keeps its .symtab section" if elf_has_symtab(data) else None
    if data[:2] == b"MZ":
        count = pe_symbol_count(data)
        return f"lists {count} COFF symbols" if count else None
    for base in macho_slices(data):
        locals_ = macho_local_symbols(data, base)
        if locals_ > MACHO_LOCAL_SYMBOL_LIMIT:
            return f"keeps {locals_} local symbols"
    return None


def main(argv: list[str]) -> int:
    if not argv:
        print("usage: check_binary_stripped.py BINARY...", file=sys.stderr)
        return 2
    failures = 0
    for name in argv:
        path = Path(name)
        found = problem(path)
        if found:
            print(f"FAIL {path}: {found}; run shared/scripts/strip-release.sh")
            failures += 1
        else:
            print(f"ok   {path}: {path.stat().st_size} bytes")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
