#!/usr/bin/env python3
"""Places the PDF and video crates, which live on their own branches, under shared/bench/vendor (ignored by git)."""
import io, shutil, subprocess, tarfile
from pathlib import Path

repo = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip())
destination = repo / "shared/bench/vendor"
destination.mkdir(parents=True, exist_ok=True)
for branch, crate in (("own-pdf", "fileid-pdf"), ("own-video", "fileid-video")):
    shutil.rmtree(destination / crate, ignore_errors=True)
    archive = subprocess.check_output(["git", "-C", str(repo), "archive", f"origin/agent/{branch}", f"shared/crates/{crate}"])
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        for member in tar.getmembers():
            parts = Path(member.name).parts
            if len(parts) > 3:
                member.name = str(Path(*parts[3:]))
                tar.extract(member, destination / crate, filter="data")
