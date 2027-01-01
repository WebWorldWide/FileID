"""Resource and process guards for checkpointed local visual analysis."""
import ctypes
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading
import time
import uuid


class RetryBatch(RuntimeError):
    """A transient engine failure after which the owner can retry pending IDs."""


def available_mib():
    if sys.platform == "win32":
        class Memory(ctypes.Structure):
            _fields_ = [("size", ctypes.c_uint32), ("load", ctypes.c_uint32),
                        ("total", ctypes.c_uint64), ("available", ctypes.c_uint64),
                        ("rest", ctypes.c_uint64 * 5)]
        info = Memory()
        info.size = ctypes.sizeof(info)
        if not ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(info)):
            raise ctypes.WinError()
        return info.available // (1024 * 1024)
    if sys.platform.startswith("linux"):
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemAvailable:"):
                return int(line.split()[1]) // 1024
    raise OSError("No physical memory reading available")


class ScanGuard:
    """Run only the unsaved part of a checkpoint batch, on the same model."""
    delays = (15, 60, 180, 600)

    def __init__(self, check, status, *, free=available_mib, sleep=time.sleep,
                 pause_mib=3072, resume_mib=5120):
        if not 0 < pause_mib < resume_mib:
            raise ValueError("Memory thresholds must leave a recovery margin")
        self.check, self.status = check, status
        self.free, self.sleep = free, sleep
        self.pause_mib, self.resume_mib = pause_mib, resume_mib

    def wait(self, seconds):
        while seconds > 0:
            self.check()
            step = min(5, seconds)
            self.sleep(step)
            seconds -= step
        self.check()

    def ready(self, attempt):
        self.check()
        # Two consecutive good samples prevent rapid reloads near the threshold.
        good = 0
        recovering = bool(attempt)
        while True:
            free = self.free()
            good = good + 1 if free >= self.resume_mib else 0
            if good == 2 or (not recovering and good == 1):
                return
            recovering = True
            self.status("memory", attempt, free)
            self.wait(15)

    def run(self, route, payload, review, launch, validate):
        ids = payload["fileIDs"]
        for attempt in range(len(self.delays) + 1):
            self.ready(attempt)
            if attempt:
                # Validate the original roots, catalog and review identity again.
                validate(review)
                route.progress()
                if review:
                    route.verify_copy()
            remaining = route.pending(ids, review)
            self.status(None, attempt, None)
            if not remaining:
                return
            self.check()
            try:
                launch(dict(payload, fileIDs=remaining), review)
                return
            except RetryBatch as exc:
                self.check()
                if not route.pending(ids, review):
                    self.status(None, attempt, None)
                    return
                if attempt == len(self.delays):
                    raise RuntimeError("Engine retry limit reached. Checkpoint retained.") from exc
                self.status(str(exc), attempt + 1, self.free())
                self.wait(self.delays[attempt])


def _read_events(stream, events):
    try:
        for line in stream:
            events.put(line)
    finally:
        events.put(None)


def _send(proc, command, args):
    try:
        proc.stdin.write(json.dumps({"id": str(uuid.uuid4()), "payload": {command: args}}) + "\n")
        proc.stdin.flush()
    except (BrokenPipeError, OSError) as exc:
        raise RetryBatch("worker") from exc


def run_engine(command, work, env, payload, guard, *, timeout=900, grace=45, poll=2):
    """Own one worker. Never launch a replacement until this process has exited."""
    if not payload.get("fileIDs") or payload.get("proposeRenames") is not False:
        raise ValueError("A nonempty, rename-free selection is required")
    guard.check()
    events = queue.Queue()
    with subprocess.Popen(command, cwd=work, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          bufsize=0, text=True, encoding="utf8", errors="replace",
                          creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as proc:
        reader = threading.Thread(target=_read_events, args=(proc.stdout, events), daemon=True)
        reader.start()
        started = advanced = reported = time.monotonic()
        next_probe = started
        processed = -1
        sent = complete = False
        try:
            while True:
                now = time.monotonic()
                if now >= next_probe:
                    guard.check()
                    if guard.free() < guard.pause_mib:
                        raise RetryBatch("memory")
                    next_probe = now + poll
                if now - advanced >= timeout:
                    raise RetryBatch("stall")
                try:
                    line = events.get(timeout=poll)
                except queue.Empty:
                    continue
                if line is None:
                    raise RetryBatch("worker")
                event = json.loads(line)["payload"]
                key = next(iter(event))
                raw = event[key] or {}
                data = raw.get("_0", raw)
                if key == "ready" and not sent:
                    guard.check()
                    _send(proc, "deepAnalyzeAll", payload)
                    sent = True
                elif key == "error":
                    kind = data.get("kind")
                    if kind in ("file_failed", "file_error"):
                        continue
                    message = str(data.get("message", "")).lower()
                    if kind == "deep_analyze_failed":
                        if "memory" in message or guard.free() < guard.pause_mib:
                            raise RetryBatch("memory")
                        if "helper ran into a problem" in message:
                            raise RetryBatch("worker")
                    raise RuntimeError("Analysis refused: " + str(kind))
                elif key in ("deepAnalyzeStarting", "deepAnalyzeProgress", "deepAnalyzeComplete"):
                    if data.get("modelKind", payload["modelKind"]) != payload["modelKind"]:
                        raise RuntimeError("Unexpected model substitution")
                    count = data.get("processed", 0)
                    if count > processed:
                        processed, advanced = count, time.monotonic()
                    complete = key == "deepAnalyzeComplete"
                    if complete or now - reported > 8:
                        reported = now
                        print(key, round(now-started, 1),
                              {k: v for k, v in data.items() if isinstance(v, (int, float))}, flush=True)
                    if complete:
                        if data.get("cancelled"):
                            raise InterruptedError("Analysis cancelled")
                        break
            _send(proc, "shutdown", {})
            try:
                if proc.wait(timeout=grace):
                    raise RetryBatch("worker")
            except subprocess.TimeoutExpired as exc:
                raise RetryBatch("worker") from exc
        finally:
            if proc.poll() is None:
                try:
                    if sent and not complete:
                        _send(proc, "deepAnalyzeCancel", {})
                    _send(proc, "shutdown", {})
                except RetryBatch:
                    pass
                try:
                    proc.wait(timeout=grace)
                except subprocess.TimeoutExpired:
                    # Only this worker, never another scan or the user's desktop app.
                    proc.kill()
                    proc.wait(timeout=grace)
            # Close only after exit. A crashed worker can invalidate its stdin on Windows.
            try:
                proc.stdin.close()
            except OSError:
                pass
            reader.join(timeout=grace)
            if reader.is_alive():
                raise RuntimeError("Worker stream still open. Checkpoint retained.")
