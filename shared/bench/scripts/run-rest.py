#!/usr/bin/env python3
"""Runs the EXIF, audio-tag, UUID and BLAKE3 benchmarks under a strict load gate and appends one JSON line per result.

Unlike run-micro.py, a run is never kept when it started at a one-minute load of 6 or more: the runner waits (polling
every 10 s, up to WAIT_SECONDS in all) and retries a run whose own start reading was busy. Every job runs REPS times;
the in-house and old sides alternate which goes first. Audio adds `old-noguard`: symphonia without the engine's
container_guard pre-flight.

usage: run-rest.py <results.jsonl> <lists dir> <job> [job ...]
jobs: uuid blake3 meta-mix meta-adlon meta-rss audio-corpus audio-adlon audio-rss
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
        env = dict(os.environ)
        if command[0] == "env":
            env.update(item.split("=", 1) for item in command[1:] if "=" in item)
            command = [c for c in command[1:] if "=" not in c]
        done = subprocess.run(command, capture_output=True, text=True, env=env)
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


def sides(binary, *args, audio=False):
    found = [("new", [f"{target}/new_{binary}", *args]), ("old", [f"{target}/old_{binary}", *args])]
    if audio:
        found.append(("old-noguard", ["env", "OLD_AUDIO_GUARD=0", f"{target}/old_{binary}", *args]))
    return found


for job in jobs:
    if job == "uuid":
        reps("uuid", sides("uuid") + [("getrandom-proxy", [f"{target}/old_uuid_rng"])])
    elif job == "blake3":
        reps("blake3", sides("blake3"))
    elif job == "meta-mix":
        reps("meta-mix", sides("meta", "run", path("mix.list"), "5"))
    elif job == "meta-adlon":
        reps("meta-adlon", sides("meta", "run", path("adlon-images.list"), "5"))
    elif job == "meta-rss":
        reps("meta-rss", sides("meta", "rss", path("adlon-images.list")))
    elif job == "audio-corpus":
        reps("audio-corpus-slice", sides("audio", "slice", path("audio-corpus.list"), "21", audio=True))
        reps("audio-corpus-file", sides("audio", "file", path("audio-corpus.list"), "21", audio=True))
    elif job == "audio-adlon":
        reps("audio-adlon-file", sides("audio", "file", path("adlon-audio.list"), "5", audio=True))
        reps("audio-adlon-slice", sides("audio", "slice", path("adlon-audio.list"), "5", audio=True))
    elif job == "audio-rss":
        reps("audio-rss", sides("audio", "engine-rss", path("adlon-audio.list"), audio=True))
    else:
        raise SystemExit(f"unknown job {job}")
