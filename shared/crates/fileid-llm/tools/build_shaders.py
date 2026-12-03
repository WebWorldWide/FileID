#!/usr/bin/env python3
"""Compiles the Vulkan compute shaders to SPIR-V and records their digests.

Dev tool, never shipped. Needs glslangValidator (the checked-in SPIR-V was built with glslang
16.7.0); set GLSLANG to its path if it is not on PATH.

  build_shaders.py          rebuild src/vulkan/shaders/spv/*.spv and DIGESTS
  build_shaders.py --check  rebuild into a temporary directory and fail if it differs
  build_shaders.py --digests  only verify that DIGESTS matches the checked-in files
"""
import hashlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "src" / "vulkan" / "shaders"
SPV = ROOT / "spv"
DIGESTS = ROOT / "DIGESTS"
GLSLANG = os.environ.get("GLSLANG", "glslangValidator")


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def sources():
    return sorted(ROOT.glob("*.comp"))


def compile_all(out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    for src in sources():
        dst = out / (src.stem + ".spv")
        subprocess.run(
            [GLSLANG, "-V", "--target-env", "vulkan1.0", "-I" + str(ROOT), "-o", str(dst), str(src)],
            check=True,
            stdout=subprocess.DEVNULL,
        )


def digest_lines(spv_dir: Path) -> str:
    lines = []
    for src in sources():
        spv = spv_dir / (src.stem + ".spv")
        lines.append(f"{src.stem}.spv {sha256(spv)} source {sha256(src)}")
    return "\n".join(lines) + "\n"


def main() -> int:
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    if mode == "--digests":
        ok = digest_lines(SPV) == DIGESTS.read_text()
        print("digests match" if ok else "DIGESTS is stale")
        return 0 if ok else 1
    if mode == "--check":
        with tempfile.TemporaryDirectory() as tmp:
            compile_all(Path(tmp))
            same = all(
                (Path(tmp) / p.name).read_bytes() == p.read_bytes() for p in SPV.glob("*.spv")
            ) and digest_lines(Path(tmp)) == DIGESTS.read_text()
        print("shaders reproduce" if same else "shaders differ from the checked-in SPIR-V")
        return 0 if same else 1
    compile_all(SPV)
    DIGESTS.write_text(digest_lines(SPV))
    return 0


if __name__ == "__main__":
    sys.exit(main())
