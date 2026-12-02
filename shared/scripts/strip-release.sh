#!/bin/sh
# Strips the symbol table from shipped release binaries, then proves it with check_binary_stripped.py.
#
# rustc strips Mach-O images through rust-objcopy, whose @rpath/libLLVM.dylib does not resolve inside a rustup
# toolchain, so Cargo's `strip = "symbols"` silently leaves a macOS binary about a third larger. Stripping here
# works the same on every toolchain. Windows binaries keep their symbols in a PDB and need nothing.
#
# usage: strip-release.sh BINARY...      (set STRIP to a cross toolchain's strip when the target is not the host)
set -eu
[ "$#" -gt 0 ] || { echo "usage: strip-release.sh BINARY..." >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
case "$(uname -s)" in
    Darwin) for binary in "$@"; do ${STRIP:-strip} -x "$binary"; done ;;
    Linux) for binary in "$@"; do ${STRIP:-strip} --strip-all "$binary"; done ;;
    *) ;;
esac
python3 "$here/check_binary_stripped.py" "$@"
