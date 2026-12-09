#!/usr/bin/env python3
"""Runs the benchmark binaries under a load gate and appends one JSON line per result to <results>.jsonl.

A job starts only when the machine's one-minute load average is below LOAD_LIMIT (6). Waiting draws on one budget
shared by all jobs (WAIT_SECONDS, an hour by default); once it is spent, jobs run at once. A result whose load at its
own start was at or above the limit is retried, and when the retries are used up it is kept with "quiet": false so
the report marks it indicative. The load at the end of a job is recorded but not gated on, because a multi-threaded
job raises the load average itself. Runs alternate which side goes first so neither side always inherits the other's
cache or thermal state.

usage: run-micro.py <scratch dir> <results prefix> <component> [component ...]
components: hash zip hex mem walk walk-system walk-cold log ann ann-small http pdf video jpeg base64 dirlist mpmc civil_time locks parallel json
"""
import json, os, subprocess, sys, time

LOAD_LIMIT = 6.0
WAIT_SECONDS = int(os.environ.get("WAIT_SECONDS", "3600"))
ATTEMPTS = 4
REPS = 7

scratch, prefix, components = sys.argv[1], sys.argv[2], sys.argv[3:]
bench = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
target = os.path.expanduser(os.environ.get("BENCH_TARGET", "~/FileIDDev/scratch/owned-bench-target") + "/release")
native = os.path.expanduser("~/FileIDDev/scratch/owned-bench-target-native/release")
out = open(prefix + ".jsonl", "a")


def load():
    return float(subprocess.check_output(["sysctl", "-n", "vm.loadavg"]).split()[1])


budget = [WAIT_SECONDS]


def wait_quiet():
    """Waits for a quiet machine, drawing on one shared budget; once it is spent, jobs run at once and are marked busy."""
    while load() >= LOAD_LIMIT:
        if budget[0] <= 0:
            return False
        time.sleep(10)
        budget[0] -= 10
    return True


def run(tag, command, parse=True, **extra):
    """Runs a command, retrying while the machine is busy; returns the parsed JSON records."""
    for attempt in range(ATTEMPTS):
        quiet_start = wait_quiet()
        started = time.time()
        done = subprocess.run(command, capture_output=True, text=True)
        if done.returncode:
            print(f"FAILED {tag}: {done.stderr[-400:]}", file=sys.stderr)
            return []
        records = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
        end_load = load()
        quiet = quiet_start and all(r.get("load_start", 0) < LOAD_LIMIT for r in records)
        if quiet or attempt == ATTEMPTS - 1 or budget[0] <= 0:
            for record in records:
                record.update(tag=tag, quiet=quiet, wall_seconds=round(time.time() - started, 2), end_load=end_load, **extra)
                out.write(json.dumps(record) + "\n")
                out.flush()
            print(f"{tag} quiet={quiet} load={end_load:.1f}", flush=True)
            return records
        print(f"{tag} busy (load {end_load:.1f}), retrying", flush=True)
    return []


def pair(tag, new_cmd, old_cmd, reps=REPS, **extra):
    for rep in range(reps):
        order = [("new", new_cmd), ("old", old_cmd)]
        if rep % 2:
            order.reverse()
        for side, command in order:
            run(f"{tag}", command, side=side, rep=rep, **extra)


for component in components:
    if component == "zip":
        fixtures = os.path.join(scratch, "zipfix")
        if not os.path.exists(os.path.join(fixtures, "noise.zip")):
            subprocess.run([f"{target}/old_zip", "prepare", fixtures], check=True)
        pair("zip", [f"{target}/new_zip", fixtures], [f"{target}/old_zip", fixtures])
    elif component == "hash":
        pair("hash", [f"{target}/new_hash"], [f"{target}/old_hash"])
    elif component == "hex":
        pair("hex", [f"{target}/new_hex"], [f"{target}/old_hex"])
    elif component == "mem":
        pair("mem", [f"{target}/new_mem"], [f"{target}/old_mem"])
    elif component == "walk":
        tree = os.path.join(scratch, "tree200k")
        for mode in ("stat", "list"):
            pair(f"walk-200k-{mode}", [f"{target}/new_walk", tree, mode, "8", "11"], [f"{target}/old_walk", tree, mode, "8", "11"])
    elif component == "walk-system":
        for mode in ("stat", "list"):
            pair(f"walk-system-{mode}", [f"{target}/new_walk", "/System/Library", mode, "8", "5"], [f"{target}/old_walk", "/System/Library", mode, "8", "5"])
    elif component == "walk-cold":
        for rep in range(REPS):
            for side in (("new", "old") if rep % 2 == 0 else ("old", "new")):
                tree = os.path.join(scratch, f"cold-{side}-{rep}")
                subprocess.run([f"{target}/mktree", tree], check=True)
                run("walk-cold-stat", [f"{target}/{side}_walk", tree, "stat", "8", "1"], side=side, rep=rep)
                subprocess.run(["rm", "-rf", tree])
    elif component == "log":
        log_dir = os.path.join(scratch, "logs")
        for threads in (1, 4, 8):
            for rate, label in ((0, "burst"), (10000, "paced")):
                per_thread = 400000 // threads if rate == 0 else rate * 4
                for rep in range(REPS):
                    for side in (("new", "old") if rep % 2 == 0 else ("old", "new")):
                        directory = f"{log_dir}/{side}-{threads}-{label}-{rep}"
                        run(f"log-{label}-{threads}", [f"{target}/{side}_log", directory, str(threads), str(per_thread), str(rate)],
                            side=side, rep=rep, producers=threads, mode=label)
                        subprocess.run(["rm", "-rf", directory])
    elif component in ("ann", "ann-small"):
        sizes = ((1000, 128, 7), (1000, 512, 7), (10000, 128, 7), (10000, 512, 7), (100000, 128, 3), (100000, 512, 3))
        for n, dim, reps in sizes[:4] if component == "ann-small" else sizes:
            for side in ("new", "old"):
                run(f"ann-{n}-{dim}", [f"{target}/{side}_ann", str(n), str(dim), str(reps)], side=side, n_points=n, dimension=dim)
    elif component == "http":
        certs = os.path.join(scratch, "certs")
        size = 2 * 1024**3
        server = subprocess.Popen([f"{target}/bench-server", f"{certs}/cert.pem", f"{certs}/key.pem", str(size)], stdout=subprocess.PIPE, text=True)
        port = server.stdout.readline().split()[1]
        try:
            for mode, host in (("single", "127.0.0.1"), ("ranged4", "127.0.0.1"), ("setup", "127.0.0.1"), ("setup", "localhost")):
                url = f"https://{host}:{port}/model.bin"
                pair(f"http-{mode}-{host}", [f"{target}/new_http", url, f"{certs}/ca.pem", mode, str(size)],
                     [f"{target}/old_http", url, f"{certs}/ca.pem", mode, str(size)], host=host)
        finally:
            server.kill()
    elif component == "pdf":
        listing = os.path.expanduser("~/FileIDDev/scratch/pdf-corpus/system.list")
        pdfium_dir = os.path.expanduser("~/FileIDDev/tools/mlx-venv/lib/python3.12/site-packages/pypdfium2_raw")
        for rep in range(3):
            for side, command in (("new", [f"{native}/bench-pdf-new", listing, "3"]), ("old", [f"{native}/bench-pdf-old", listing, "3", pdfium_dir])):
                run("pdf-system", command, side=side, rep=rep)
        pdfkit = os.path.expanduser("~/FileIDDev/scratch/pdf-bench/pdfkit/pk")
        for rep in range(REPS):
            work = os.path.join(scratch, "pdfkit-out")
            os.makedirs(work, exist_ok=True)
            started = time.time()
            wait_quiet()
            before = load()
            done = subprocess.run([pdfkit, listing, work], capture_output=True, text=True)
            record = dict(impl="pdfkit", tag="pdf-system", side="pdfkit", rep=rep, load_start=before, load_end=load(),
                          total_s=time.time() - started, output=done.stdout.strip())
            record["quiet"] = before < LOAD_LIMIT and record["load_end"] < LOAD_LIMIT
            out.write(json.dumps(record) + "\n")
            out.flush()
    elif component == "video":
        fixtures = sorted(os.path.join(scratch, "video", f) for f in os.listdir(os.path.join(scratch, "video")))
        for rep in range(REPS):
            run("video", [f"{native}/bench-video-new", "21", *fixtures], side="new", rep=rep)
            run("video", [os.path.join(scratch, "avfprobe"), "21", *fixtures], side="avfoundation", rep=rep)
            run("video", [sys.executable, os.path.join(bench, "scripts", "ffprobe_bench.py"), "7", *fixtures], side="ffprobe", rep=rep)
    elif component == "jpeg":
        photos = sorted(os.path.join(scratch, "jpeg", f) for f in os.listdir(os.path.join(scratch, "jpeg")) if f.endswith(".jpg"))
        for photo in photos:
            for eighths in (8, 4, 2, 1):
                for rep in range(REPS):
                    sides = [("new", [f"{target}/new_jpeg", str(eighths), "9", photo]), ("jpeg-decoder", [f"{target}/old_jpeg", "jd", str(eighths), "9", photo])]
                    if eighths == 8:
                        sides.append(("zune-jpeg", [f"{target}/old_jpeg", "zune", "8", "9", photo]))
                    if rep % 2:
                        sides.reverse()
                    for side, command in sides:
                        run("jpeg", command, side=side, rep=rep, file_name=os.path.basename(photo), scale=eighths)
    elif component == "image":
        fixtures = os.path.join(scratch, "imgfix")
        if not os.path.exists(os.path.join(fixtures, "photo.png")):
            subprocess.run([f"{target}/old_image", "prepare", fixtures], check=True)
        files = sorted(os.path.join(fixtures, f) for f in os.listdir(fixtures))
        for photo in files:
            for mode in ("decode", "triangle", "lanczos"):
                pair(f"image-{mode}", [f"{target}/new_image", mode, "7", photo], [f"{target}/old_image", mode, "7", photo],
                     file_name=os.path.basename(photo), mode=mode)
    elif component == "base64":
        pair("base64", [f"{target}/new_base64"], [f"{target}/old_base64"])
    elif component == "dirlist":
        for tag, root, depth in (("dirlist-200k", os.path.join(scratch, "tree200k"), "11"), ("dirlist-frameworks", "/System/Library/Frameworks", "4")):
            pair(tag, [f"{target}/new_dirlist", root, depth, "5"], [f"{target}/old_dirlist", root, depth, "5"])
    elif component == "mpmc":
        # The tagging pipeline: one walker feeding decoders (256 slots), decoders feeding inference, and a balanced case.
        for producers, consumers, capacity in ((1, 8, 256), (8, 2, 16), (4, 4, 64)):
            arguments = [str(producers), str(consumers), "400000", str(capacity)]
            pair(f"mpmc-{producers}x{consumers}-{capacity}", [f"{target}/new_mpmc", *arguments], [f"{target}/old_mpmc", *arguments])
    elif component == "civil_time":
        pair("civil_time", [f"{target}/new_civil_time"], [f"{target}/old_civil_time"])
    elif component == "locks":
        pair("locks", [f"{target}/new_locks"], [f"{target}/old_locks"])
    elif component == "parallel":
        pair("parallel", [f"{target}/new_parallel"], [f"{target}/old_parallel"])
    elif component == "json":
        pair("json", [f"{target}/new_json"], [f"{target}/old_json"])
    else:
        raise SystemExit(f"unknown component {component}")
