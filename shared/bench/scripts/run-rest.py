#!/usr/bin/env python3
"""Runs the EXIF, audio-tag and UUID benchmarks under a strict load gate and appends one JSON line per result.

Unlike run-micro.py, a run is never kept when it started at a one-minute load of 6 or more: the runner waits (polling
every 10 s, up to WAIT_SECONDS in all) and retries a run whose own start reading was busy. Every job runs REPS times;
when a job has two sides they alternate which goes first.

usage: run-rest.py <results.jsonl> <lists dir> <job> [job ...]
jobs: uuid meta-mix meta-adlon meta-rss audio-corpus audio-adlon audio-rss
<lists dir> holds mix.list, adlon-images.list, audio-corpus.list and adlon-audio.list (one path per line).
"""
import json, os, subprocess, sys, time

LOAD_LIMIT = 6.0
WAIT_SECONDS = int(os.environ.get("WAIT_SECONDS", str(4 * 3600)))
REPS = int(os.environ.get("REPS", "7"))
ATTEMPTS = 6

out_path, lists, jobs = sys.argv[1], sys.argv[2], sys.argv[3:]
target = os.path.expanduser(os.environ.get("BENCH_TARGET", "~/FileIDDev/scratch/cargo-bench-rest") + "/release")
out = open(out_path, "a")
budget = [WAIT_SECONDS]


def load():
    return float(subprocess.check_output(["sysctl", "-n", "vm.loadavg"]).split()[1])


def wait_quiet():
    while load() >= LOAD_LIMIT:
        if budget[0] <= 0:
            raise SystemExit("load stayed at or above 6 for the whole waiting budget; stopping without busy runs")
        time.sleep(10)
        budget[0] -= 10


def run(tag, command, **extra):
    for _ in range(ATTEMPTS):
        wait_quiet()
        start_load = load()
        started = time.time()
        done = subprocess.run(command, capture_output=True, text=True)
        if done.returncode:
            raise SystemExit(f"FAILED {tag}: {done.stderr[-600:]}")
        records = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
        if start_load < LOAD_LIMIT and all(r.get("load_start", 0) < LOAD_LIMIT for r in records):
            for record in records:
                record.update(tag=tag, runner_load_start=start_load, wall_seconds=round(time.time() - started, 2),
                              runner_load_end=load(), **extra)
                out.write(json.dumps(record) + "\n")
            out.flush()
            print(f"{tag} {extra} load {start_load:.2f}", flush=True)
            return
        print(f"{tag} started busy, retrying", flush=True)
    raise SystemExit(f"{tag}: every attempt started busy")


def reps(tag, sides):
    for rep in range(REPS):
        order = sides if rep % 2 == 0 else list(reversed(sides))
        for side, command in order:
            run(tag, command, side=side, rep=rep)


def path(name):
    return os.path.join(lists, name)


for job in jobs:
    if job == "uuid":
        reps("uuid", [("new", [f"{target}/new_uuid"]), ("getrandom-proxy", [f"{target}/old_uuid_rng"])])
    elif job == "meta-mix":
        reps("meta-mix", [("new", [f"{target}/new_meta", "run", path("mix.list"), "5"])])
    elif job == "meta-adlon":
        reps("meta-adlon", [("new", [f"{target}/new_meta", "run", path("adlon-images.list"), "5"])])
    elif job == "meta-rss":
        reps("meta-rss", [("new", [f"{target}/new_meta", "rss", path("adlon-images.list")])])
    elif job == "audio-corpus":
        reps("audio-corpus-slice", [("new", [f"{target}/new_audio", "slice", path("audio-corpus.list"), "21"])])
        reps("audio-corpus-file", [("new", [f"{target}/new_audio", "file", path("audio-corpus.list"), "21"])])
    elif job == "audio-adlon":
        reps("audio-adlon-file", [("new", [f"{target}/new_audio", "file", path("adlon-audio.list"), "5"])])
        reps("audio-adlon-slice", [("new", [f"{target}/new_audio", "slice", path("adlon-audio.list"), "5"])])
    elif job == "audio-rss":
        reps("audio-rss", [("new", [f"{target}/new_audio", "engine-rss", path("adlon-audio.list")])])
    else:
        raise SystemExit(f"unknown job {job}")
