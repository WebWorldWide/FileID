#!/usr/bin/env python3
"""Builds the engine, CLI and TUI release binaries of one tree and prints build time, the built size and the size after
`strip -x`. Cargo's own `strip = "symbols"` is not trusted on macOS, so the stripped figure always comes from `strip -x`.

usage: build-binaries.py LABEL TREE SCRATCH LIBFILEIDAPPLEKIT_DIR
"""
import os, shutil, subprocess, sys, time
from pathlib import Path

label, tree, scratch, kit = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4]
home = Path.home()
env = {**os.environ, "PATH": f"{home}/.rustup/toolchains/1.100-aarch64-apple-darwin/bin:{os.environ['PATH']}",
       "CARGO_HOME": f"{home}/.cargo", "RUSTUP_HOME": f"{home}/.rustup", "LIBRARY_PATH": kit,
       "CARGO_NET_OFFLINE": "true", "CARGO_INCREMENTAL": "0", "CARGO_BUILD_JOBS": "6"}


def load():
    return subprocess.check_output(["sysctl", "-n", "vm.loadavg"], text=True).split()[1]


def build(name, directory, binary, *features):
    target = scratch / f"target-{label}-{name}"
    shutil.rmtree(target, ignore_errors=True)
    log = scratch / f"build-{label}-{name}.log"
    load_before, started = load(), time.time()
    with log.open("w") as out:
        status = subprocess.run(["cargo", "build", "--release", "--locked", *features], cwd=tree / directory,
                                env={**env, "CARGO_TARGET_DIR": str(target)}, stdout=out, stderr=subprocess.STDOUT).returncode
    print(f"{label} {name} status={status} seconds={round(time.time() - started)} load_before={load_before} load_after={load()}")
    if status:
        return
    bins = scratch / "bins"
    bins.mkdir(exist_ok=True)
    built = bins / f"{label}-{name}"
    stripped = bins / f"{label}-{name}.stripped"
    shutil.copy2(target / "release" / binary, built)
    shutil.copy2(built, stripped)
    subprocess.run(["strip", "-x", str(stripped)], check=True)
    print(f"{label} {name} built_bytes={built.stat().st_size} stripped_bytes={stripped.stat().st_size}")
    shutil.rmtree(target)


build("engine", "platforms/windows/src/engine", "FileIDEngine", "--features", "apple-adapters")
build("cli", "platforms/cli", "fileid")
build("tui", "platforms/tui", "fileid-tui")
