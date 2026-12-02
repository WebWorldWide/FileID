#!/usr/bin/env python3
"""Stripped size and clean compile time of the PDF and video benchmark binaries (the native workspace).

usage: sizes-native.py <scratch dir> <output json>
"""
import json, os, shutil, subprocess, sys, time

scratch, out_path = sys.argv[1], sys.argv[2]
native = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "native")
env = dict(os.environ)
env.update(PATH=os.path.expanduser("~/.rustup/toolchains/1.100-aarch64-apple-darwin/bin:") + env["PATH"],
           CARGO_HOME=os.path.expanduser("~/.cargo"), RUSTUP_HOME=os.path.expanduser("~/.rustup"),
           CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0", CARGO_BUILD_JOBS="4")


def load():
    return float(subprocess.check_output(["sysctl", "-n", "vm.loadavg"]).split()[1])


results = []
for package in ("bench-pdf-new", "bench-pdf-old", "bench-video-new"):
    target = os.path.join(scratch, "size-target-native-" + package)
    shutil.rmtree(target, ignore_errors=True)
    before, start = load(), time.time()
    done = subprocess.run(["cargo", "build", "--offline", "--release", "-p", package], cwd=native,
                          env=dict(env, CARGO_TARGET_DIR=target), capture_output=True, text=True)
    seconds, after = time.time() - start, load()
    if done.returncode:
        raise SystemExit(done.stderr[-2000:])
    binary = os.path.join(target, "release", package)
    stripped = binary + ".stripped"
    shutil.copy(binary, stripped)
    subprocess.check_call(["strip", "-x", stripped])
    results.append(dict(label=package, unstripped_bytes=os.path.getsize(binary), stripped_bytes=os.path.getsize(stripped),
                        compile_seconds=round(seconds, 1), load_before=before, load_after=after))
    print(json.dumps(results[-1]), flush=True)
    shutil.rmtree(target, ignore_errors=True)
json.dump(results, open(out_path, "w"), indent=1)
