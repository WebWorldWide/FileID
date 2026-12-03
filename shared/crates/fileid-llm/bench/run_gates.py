#!/usr/bin/env python3 -I
"""Gate driver for fileid-llm. Usage: run_gates.py <model.gguf> <target-dir> [--llama-bench PATH] [--llama-logits DIR]

G1-G4 run from this crate alone. G5-G8 need a llama.cpp build supplied by the owner; without
one they are reported as blocked, never as passed. Every timing row records the load average
and counts only when it is below 2.
"""
import json
import os
import subprocess
import sys
import time

CRATE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOAD_LIMIT = 2.0


def load_average():
    out = subprocess.run(["sysctl", "-n", "vm.loadavg"], capture_output=True, text=True).stdout
    return float(out.strip("{} \n").split()[0])


def cargo(args, env):
    return subprocess.run(["cargo", *args, "--offline"], cwd=CRATE, env=env, capture_output=True, text=True)


def crate_gates(model, env):
    env = dict(env, FILEID_LLM_GGUF=model)
    run = cargo(["test", "--release"], env)
    passed = run.returncode == 0
    summary = [l for l in run.stdout.splitlines() if l.startswith("test result")]
    return {"G1-G4 crate tests": "pass" if passed else "FAIL", "detail": summary}


def bench_rows(binary, model, threads_list, reps):
    rows = []
    for threads in threads_list:
        before = load_average()
        out = subprocess.run(
            [binary, "bench", "--model", model, "--threads", str(threads), "--reps", str(reps)],
            capture_output=True, text=True,
        )
        after = load_average()
        for line in out.stdout.splitlines():
            row = json.loads(line)
            row["counted"] = max(before, after, row["load_before"], row["load_after"]) < LOAD_LIMIT
            rows.append(row)
        time.sleep(30)
    return rows


def main():
    model, target = sys.argv[1], sys.argv[2]
    env = dict(os.environ, CARGO_TARGET_DIR=target)
    report = {"model": model, "load_average_at_start": load_average()}
    report["crate_gates"] = crate_gates(model, env)
    binary = os.path.join(target, "release", "examples", "fileid-llm")
    report["bench"] = bench_rows(binary, model, [4, 6, 8], 3)
    counted = [r for r in report["bench"] if r["counted"]]
    report["bench_note"] = (
        f"{len(counted)} of {len(report['bench'])} rows had load below {LOAD_LIMIT}; "
        "only those may be quoted"
    )
    for gate in ("G5 logit parity", "G6 greedy identity", "G7 speed vs llama.cpp", "G8 peak memory vs llama.cpp"):
        report[gate] = "blocked: no llama.cpp build available (owner must supply)"
    print(json.dumps(report, indent=2))


main()
