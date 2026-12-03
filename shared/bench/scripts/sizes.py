#!/usr/bin/env python3
"""Stripped size and clean compile time of each benchmark binary.

For every component, builds the in-house and the incumbent binary from a fresh target directory with only that
component's feature enabled (so the dependency closure is that component's alone), copies the binary, runs
`strip -x` on the copy and records the byte count, the build's wall time and the load average either side of it.
usage: sizes.py <scratch dir> <output json> [component ...]
"""
import json, os, shutil, subprocess, sys, time

scratch, out_path = sys.argv[1], sys.argv[2]
components = sys.argv[3:] or ["hex", "mem", "walk", "log", "ann", "http"]
bench = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
env = dict(os.environ)
env.update(
    PATH=os.path.expanduser("~/.rustup/toolchains/1.100-aarch64-apple-darwin/bin:") + env["PATH"],
    CARGO_HOME=os.path.expanduser("~/.cargo"),
    RUSTUP_HOME=os.path.expanduser("~/.rustup"),
    CARGO_NET_OFFLINE="true",
    CARGO_INCREMENTAL="0",
    CARGO_BUILD_JOBS="4",
)


def load():
    return float(subprocess.check_output(["sysctl", "-n", "vm.loadavg"]).split()[1])


def build(label, package, features, binary):
    target = os.path.join(scratch, "size-target-" + label)
    shutil.rmtree(target, ignore_errors=True)
    run_env = dict(env, CARGO_TARGET_DIR=target)
    args = ["cargo", "build", "--offline", "--release", "-p", package, "--bin", binary]
    if features:
        args += ["--no-default-features", "--features", features]
    before, start = load(), time.time()
    done = subprocess.run(args, cwd=bench, env=run_env, capture_output=True, text=True)
    seconds = time.time() - start
    after = load()
    if done.returncode:
        print(done.stderr[-2000:], file=sys.stderr)
        raise SystemExit(f"build failed: {label}")
    path = os.path.join(target, "release", binary)
    stripped = path + ".stripped"
    shutil.copy(path, stripped)
    subprocess.check_call(["strip", "-x", stripped])
    result = dict(label=label, binary=binary, features=features, unstripped_bytes=os.path.getsize(path),
                  stripped_bytes=os.path.getsize(stripped), compile_seconds=round(seconds, 1), load_before=before, load_after=after)
    shutil.rmtree(target, ignore_errors=True)
    return result


EXTRA = {"jpeg": [("old-jd", "bench-old", "jpeg-jd", "old_jpeg_jd"), ("old-zune", "bench-old", "jpeg-zune", "old_jpeg_zune")]}

results = [build("baseline", "bench-util", "", "baseline")]
for component in components:
    for side, package in (("new", "bench-new"), ("old", "bench-old")):
        results.append(build(f"{component}-{side}", package, component, f"{side}_{component}"))
        print(json.dumps(results[-1]), flush=True)
    for side, package, features, binary in EXTRA.get(component, []):
        results.append(build(f"{component}-{side}", package, features, binary))
        print(json.dumps(results[-1]), flush=True)
json.dump(results, open(out_path, "w"), indent=1)
