"""Local progress and benchmark bridge for production.html. No server or package installs."""
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from contextlib import contextmanager

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
STATE = HERE / "progress.js"


def rows():
    data = (HERE / "backlog.js").read_text(encoding="utf-8")
    groups = json.loads(data.split("=", 1)[1].strip().removesuffix(";"))
    return {item[0]: item for group in groups for item in group["items"]}


def catalog():
    shared = ROOT / "shared/models/catalog.json"
    apple = ROOT / "platforms/apple/shared/Sources/FileIDModelInfo/Resources/model-catalog.json"
    models = []
    for entry in json.loads(shared.read_text(encoding="utf-8"))["entries"]:
        keys = ("id", "name", "repo", "role", "format", "quantization", "license", "platforms", "revision")
        model = {key: entry[key] for key in keys}
        model.update(source="Shared", size=entry["downloadBytes"], terms=entry["termsRequired"],
                     estimatedResidentGB=entry.get("estimatedResidentGB"),
                     runnable=entry["role"] == "vision" and entry["format"] == "gguf"
                     and {"model", "projector"} <= {part["role"] for part in entry["files"]})
        models.append(model)
    for entry in json.loads(apple.read_text(encoding="utf-8"))["entries"]:
        repo = entry["repo"]
        bits = (entry.get("quantization") or {}).get("bits")
        models.append(dict(id="hf:" + repo, name=repo.split("/")[-1], repo=repo, role=entry["role"],
                           revision=entry["revision"], license=entry["license"].upper(), source="Apple",
                           size=entry["weightBytes"], format="mlx", platforms=["macos"],
                           quantization=f"{bits}-bit" if bits else "", terms=False, runnable=False))
    if len({m["id"] for m in models}) != len(models):
        raise ValueError("Duplicate model IDs in catalog")
    return models


def read():
    return json.loads(STATE.read_text(encoding="utf-8").removeprefix("window.planUpdate(").strip().removesuffix(");"))


@contextmanager
def change():
    # Lock the read-modify-write cycle when several agents report at once.
    lock = STATE.with_suffix(".lock")
    for _ in range(100):
        try:
            lock.mkdir()
            break
        except FileExistsError:
            time.sleep(0.05)
    else:
        raise ValueError(f"Busy lock at {lock}. Check for an interrupted writer.")
    try:
        state = read()
        previous = dict(state.get("libraryAnalysis") or {})
        yield state
        report = state.get("libraryAnalysis") or {}
        if report.get("total") and (not state.get("analysisStart") or
                                    previous.get("total") != report["total"] or
                                    previous.get("captioned", 0) > report["captioned"] or
                                    report["at"] - previous.get("at", 0) > 270):
            state["analysisStart"] = dict(report)
        state["version"] += 1
        with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=STATE.parent, delete=False) as out:
            out.write("window.planUpdate(" + json.dumps(state, indent=2, allow_nan=False) + ");\n")
        os.replace(out.name, STATE)
    finally:
        lock.rmdir()


def log(state, task, status, note, by, evidence=""):
    if not note.strip() or not by.strip():
        raise ValueError("Include a progress note and contributor.")
    event = dict(task=task, status=status, note=note.strip(), by=by.strip(), evidence=evidence.strip(),
                 at=datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"))
    state["events"].append(event)


def update(action, task="", status="", note="", by="Codex", evidence=""):
    tasks = rows()
    with change() as state:
        if action in ("approve", "pause"):
            state["mode"] = "active" if action == "approve" else "paused"
            log(state, "", state["mode"], note, by)
            return
        if state["mode"] != "active":
            raise ValueError("Plan is on hold. Wait for an explicit go-ahead.")
        if task not in tasks:
            raise ValueError("Unknown task ID")
        latest = {e["task"]: e["status"] for e in state["events"]}
        waiting = [key for key in tasks[task][5].split() if latest.get(key) != "done"]
        if task == "SHIP-08":
            waiting += [key for key, row in tasks.items() if key != task and row[3] == "Required" and latest.get(key) != "done"]
        if waiting and status in ("running", "done"):
            raise ValueError("Waiting for " + ", ".join(sorted(set(waiting))))
        if status == "done" and not evidence.strip():
            raise ValueError("Verified work requires --evidence.")
        if latest.get(task) == "done" and status != "done":
            dependents = [key for key, row in tasks.items() if task in row[5].split() and latest.get(key) in ("running","done")]
            if latest.get("SHIP-08") == "done" and task != "SHIP-08" and tasks[task][3] == "Required":
                dependents.append("SHIP-08")
            if dependents:
                raise ValueError("Reopen dependent tasks first: " + ", ".join(dependents))
        log(state, task, status, note, by, evidence)


def verify_file(path, pin):
    """Check an installed model artifact against its catalog entry before loading it."""
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        if os.fstat(stream.fileno()).st_size != pin["bytes"]:
            raise ValueError("Unexpected model file size")
        for block in iter(lambda: stream.read(4 * 1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != pin["sha256"]:
        raise ValueError("Model checksum mismatch")


def inventory(engine):
    """Ask a local engine about installed vision variants without opening the user's catalog."""
    if read()["mode"] != "active":
        raise ValueError("Wait for approval before refreshing model availability.")
    binary = Path(engine).resolve(strict=True)
    request = uuid.uuid4().hex
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, FILEID_DB=str(Path(tmp) / "inventory.sqlite"))
        with subprocess.Popen([str(binary)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env=env) as process:
            timer = threading.Timer(60, process.kill)
            timer.start()
            try:
                for line in process.stdout:
                    payload = json.loads(line)["payload"]
                    if "ready" in payload:
                        command = {"listModels": {"requestID": request, "role": "vision"}}
                        print(json.dumps({"id": request, "payload": command}), file=process.stdin, flush=True)
                    reply = payload.get("modelCatalog", {}).get("_0", {})
                    if reply.get("requestID") == request:
                        print('{"id":"stop","payload":{"shutdown":{}}}', file=process.stdin, flush=True)
                        process.communicate(timeout=15)
                        if process.returncode:
                            raise ValueError("Engine shutdown failed during inventory.")
                        return record_inventory(reply["models"])
                raise ValueError("Engine ended before returning the model catalog.")
            finally:
                timer.cancel()
                if process.poll() is None:
                    process.kill()


def record_inventory(items):
    known = {m["id"]: m for m in catalog() if m["runnable"]}
    variants = {}
    for item in items:
        key = item["id"]
        if key not in known or item["format"] != "gguf" or item["role"] != "vision":
            continue
        variants[key] = {field: item[field] for field in
                         ("installed", "fits", "fitsNow", "runnable", "estimatedResidentGB")}
        variants[key]["revision"] = known[key]["revision"]
    installed = sum(1 for item in variants.values() if item["installed"])
    with change() as state:
        if state["mode"] != "active":
            raise ValueError("Plan paused during inventory.")
        state["inventory"] = dict(variants=variants, host=sys.platform,
                                  at=datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"))
        log(state, "", "test", f"Engine found {installed} installed GGUF vision variants", "Model lab")
    print(f"{installed} installed vision variants among {len(variants)} matching catalog entries")


def bench(plan, runner, runtime="Unspecified", device="Auto"):
    if read()["mode"] != "active":
        raise ValueError("Wait for approval before running tests.")
    binary = Path(runner).resolve(strict=True)
    candidates = {item["id"]: item for item in catalog()}
    request = json.loads(Path(plan).read_text(encoding="utf-8"))
    if request.get("suite") != "fileid-vision-v1":
        raise ValueError("Expected a FileID vision benchmark plan.")
    queue = []
    platform = {"darwin":"macos", "win32":"windows"}.get(sys.platform, sys.platform)
    for entry in request["models"]:
        model = candidates.get(entry["id"])
        if not model or not model["runnable"] or model["revision"] != entry["revision"] or platform not in model["platforms"]:
            raise ValueError(f"Unsupported model, platform or revision: {entry['id']}")
        if model["id"] not in queue:
            queue.append(model["id"])
    if not queue:
        raise ValueError("Empty benchmark selection.")
    batch = uuid.uuid4().hex[:10]
    def status(state, finished, current=None):
        state["benchRun"] = dict(batch=batch, runtime=runtime, device=device, total=len(queue),
                                 finished=finished, failed=failed, testing=current, at=int(time.time()))

    failed = 0
    for index, key in enumerate(queue, 1):
        with change() as state:
            if state["mode"] != "active":
                print("Paused before the next model.")
                return 1
            status(state, index - 1, key)
            log(state, "", "test", f"Testing {index} of {len(queue)} · {key}", "Model lab")
        try:
            result = subprocess.run([str(binary), key], stdout=subprocess.PIPE, text=True, encoding="utf-8", timeout=1800)
            row = json.loads(result.stdout)
            if row.get("model") != key or result.returncode or not isinstance(row.get("benchmark"), dict):
                raise ValueError("Model unavailable or benchmark failed. Check installation and runtime.")
            metrics = row["benchmark"]
            if not metrics.get("hardware") or not metrics.get("measuredAt") or "loadSeconds" not in metrics:
                raise ValueError("Incomplete benchmark output.")
            json.dumps(metrics, allow_nan=False)
            row = dict(model=key, benchmark=metrics)
        except (OSError, subprocess.TimeoutExpired):
            failed += 1
            row = dict(model=key, error="Runner unavailable or timed out. Check the local installation.")
        except (ValueError, AttributeError) as error:
            failed += 1
            row = dict(model=key, error=str(error))
        except KeyboardInterrupt:
            with change() as state:
                status(state, index - 1)
                log(state, "", "test", f"Stopped batch {batch} during {key}", "Model lab")
            return 130
        with change() as state:
            status(state, index)
            state["results"].append(dict(**row, batch=batch, revision=candidates[key]["revision"],
                                         suite=request["suite"], runtime=runtime, device=device))
            log(state, "", "test", ("Failed · " if "error" in row else "Measured · ") + key, "Model lab", batch)
        print(json.dumps(row), flush=True)
    return int(failed > 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="action", required=True)
    subs.add_parser("catalog")
    cmd = subs.add_parser("inventory")
    cmd.add_argument("--engine", required=True, help="Trusted local FileIDEngine executable")
    for name in ("approve", "pause", "update"):
        cmd = subs.add_parser(name)
        if name == "update":
            cmd.add_argument("task")
            cmd.add_argument("status", choices=["todo", "running", "blocked", "done"])
            cmd.add_argument("--evidence", default="")
        cmd.add_argument("note")
        cmd.add_argument("--by", default="Codex")
    cmd = subs.add_parser("bench")
    cmd.add_argument("plan")
    cmd.add_argument("--runner", required=True, help="Path to the trusted FileID model_bench executable")
    cmd.add_argument("--runtime", choices=("FileID", "llama.cpp", "Unspecified"), default="Unspecified",
                     help="Label the runner configuration in Rankings")
    cmd.add_argument("--device", choices=("Auto", "CPU", "Vulkan"), default="Auto",
                     help="Label the requested device. Configure the runner separately.")
    args = parser.parse_args()
    if args.action == "catalog":
        models = catalog()
        (HERE / "catalog.js").write_text("window.catalog = " + json.dumps(models, ensure_ascii=False) + ";\n", encoding="utf-8")
        print(f"Indexed {len(models)} catalog entries")
    elif args.action == "inventory":
        return inventory(args.engine)
    elif args.action == "bench":
        return bench(args.plan, args.runner, args.runtime, args.device)
    else:
        update(**vars(args))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, KeyError, TypeError) as error:
        sys.exit(str(error))
