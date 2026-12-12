#!/usr/bin/env python3
"""Dynamic offline check (macOS only): run FileID's release engine, `fileid` CLI and `fileid-tui` through the
user flows while the kernel sandbox denies every network attempt and records it, then fail on any attempt other
than a user-started model download to huggingface.co.

usage:
  python3 shared/scripts/check_offline_capture.py --engine <FileIDEngine or fileidd> [--cli <fileid>]
      [--tui <fileid-tui>] --library <folder of test files> [--models <scratch model folder>] --work <new folder>
      [--log-only] [--skip-install] [--timeout-scale N]

How it records. Every process runs under `sandbox-exec` with a profile that allows everything except
network-outbound and network-bind. Each denial carries a per-run, per-phase tag `(with message ...)`, so the
kernel's report in the unified log (`log show`, sender Sandbox) names the phase, process, operation and target
(`remote:*:443`, `/private/var/run/mDNSResponder` for a DNS lookup). The kernel drops some reports, and folds
one that repeats a recent report from a process of the same name, so each phase runs hard links of the binaries
under names unique to the run, and by default a connection over IP or to the DNS resolver also sends SIGKILL
(a tripwire): an engine, CLI or TUI that tries the network dies with signal 9 at that step, whether or not the
log kept the report. `--log-only` keeps the processes alive to list every logged attempt instead. A denied
unix-domain socket other than the DNS resolver's is local IPC and is listed as a note, not a failure. Every
process also gets HTTP(S)_PROXY set to a recorder on 127.0.0.1 (the only destination the profile allows);
FileID's HTTP client honours it, so an HTTP attempt is recorded with its host name. The recorder answers 403
and never connects anywhere.

Phases: control (proves the profile is enforced and recorded: curl to example.com must be denied and logged,
curl under the tripwire must die, curl through the proxy must be recorded, and the engine's own model download
without the proxy must be caught); engine (raw IPC: cold scan with models, face grouping, rescan, text, tag,
semantic and similar search, People, Cleanup, Moments, Deep Analyze, rename suggestions and renames, File Tools,
chat, thumbnails, tags, Organize plan/apply/undo, Settings-style commands, wipe); cli (scan, rescan,
scan --models, search, similar, info, people, dedupe, restructure plan and apply, models list); tui (every tab,
search, a scan from the folder browser); install (`fileid models download`, the engine's prewarmModel and the
TUI's D key into an empty models folder: every attempt must go to huggingface.co or hf.co, and at least one must
happen); control again at the end.

--library is copied into <work> with `ditto --norsrc --noextattr --noacl` and never changed (the copy's lock
flags are cleared, and 40 of its files are cloned into a loose `Unsorted` folder for Organize to plan); --models
is cloned into <work> once per phase (APFS clonefile) because removing face grouping deletes the face models.
<work> must not exist or be empty. HOME, XDG_*, FILEID_DB, FILEID_MODELS_DIR and TMPDIR all point inside it. No model folder of a real
install may be passed, and nothing under /Volumes/Adlon is scanned in place.

Exit status: 0 no unexpected attempt and full coverage; 1 an unexpected network attempt (the report names
the phase, step and the denial); 2 the sandbox was not enforced or not recorded (a control failed) or setup
failed; 3 a flow could not run (coverage gap) or the install phase made no attempt. A JSON report is written to
<work>/offline-report.json.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import pty
import queue
import re
import secrets
import shutil
import signal
import socket
import sqlite3
import struct
import subprocess
import sys
import termios
import threading
import time
import uuid
from pathlib import Path
from urllib.parse import urlsplit

HF_HOSTS = ("huggingface.co", "hf.co")
LIVE_FOLDERS = (
    "~/Library/Application Support/FileID",
    "~/Documents/huggingface",
    "~/.local/share/FileID",
    "/Volumes/Adlon",
)
DENIAL_RE = re.compile(r"Sandbox: (?P<process>.+?)\((?P<pid>\d+)\) deny\(\d+\) (?P<operation>network-\S+) ?(?P<target>.*)")
DNS_SOCKET = "/private/var/run/mDNSResponder"
PHASE_CODES = {"control1": "c1", "engine": "en", "cli": "cl", "tui": "tu", "install": "in", "control2": "c2"}
# A small model with no separate terms to accept, so asking for it starts a download at once.
PREWARM_MODEL = "mobileclip_s2"


def hf_host(host: str) -> bool:
    host = host.lower().rstrip(".")
    return any(host == h or host.endswith("." + h) for h in HF_HOSTS)


def stamp() -> str:
    return time.strftime("%H:%M:%S")


def say(*parts) -> None:
    print(stamp(), *parts, flush=True)


class Recorder:
    """An HTTP proxy on 127.0.0.1 that records each request's destination, answers 403 and forwards nothing."""

    def __init__(self) -> None:
        self.hits: list[dict] = []
        self.phase = "setup"
        self.step = ""
        self.lock = threading.Lock()
        self.sock = socket.socket()
        self.sock.bind(("127.0.0.1", 0))
        self.sock.listen(64)
        self.port = self.sock.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self) -> None:
        while True:
            try:
                conn, _ = self.sock.accept()
            except OSError:
                return
            threading.Thread(target=self._serve, args=(conn,), daemon=True).start()

    def _serve(self, conn: socket.socket) -> None:
        with conn:
            conn.settimeout(10)
            data = b""
            try:
                while b"\r\n\r\n" not in data and len(data) < 65536:
                    chunk = conn.recv(4096)
                    if not chunk:
                        break
                    data += chunk
            except OSError:
                pass
            head = data.split(b"\r\n\r\n", 1)[0].decode("latin-1", "replace").split("\r\n")
            parts = head[0].split() if head and head[0] else []
            method, target = (parts[0], parts[1]) if len(parts) >= 2 else ("?", "")
            if method == "CONNECT":
                host, _, port = target.rpartition(":")
            else:
                split = urlsplit(target)
                host, port = split.hostname or "", str(split.port or (443 if split.scheme == "https" else 80))
                if not host:
                    host = next((line.split(":", 1)[1].strip() for line in head[1:]
                                 if line.lower().startswith("host:")), "")
            with self.lock:
                self.hits.append({"phase": self.phase, "step": self.step, "method": method,
                                  "host": host.strip("[]").lower(), "port": port, "target": target[:300]})
            try:
                conn.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            except OSError:
                pass

    def close(self) -> None:
        self.sock.close()


class Run:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.work = Path(args.work).resolve()
        self.run_id = secrets.token_hex(6)
        self.recorder = Recorder()
        self.phase = "setup"
        self.step = ""
        self.steps: list[dict] = []
        self.killed: list[dict] = []
        self.phase_windows: list[tuple[str, str]] = []
        self.control_failures: list[str] = []
        self.coverage_failures: list[str] = []
        self.scale = args.timeout_scale
        self.aliases: dict[str, tuple[str, Path]] = {}

    def binary(self, role: str, phase: str | None = None) -> Path:
        """A hard link of the engine, CLI or TUI with a name unique to this run, phase and role. The kernel drops
        a sandbox report that repeats a recent one from a process of the same name, so a fresh name keeps each
        phase's first denial in the log, and the name in a report tells which binary made the attempt."""
        phase = phase or self.phase
        source = {"engine": self.args.engine, "cli": self.args.cli, "tui": self.args.tui}[role]
        name = f"fo{self.run_id[:4]}{PHASE_CODES.get(phase, phase[:2])}{role[:3]}"
        if name not in self.aliases:
            contents = self.work / "bin" / name / "Contents"
            (contents / "MacOS").mkdir(parents=True, exist_ok=True)
            for sibling in ("Frameworks", "Resources"):
                original = source.parent.parent / sibling
                if original.is_dir() and not (contents / sibling).exists():
                    (contents / sibling).symlink_to(original)
            target = contents / "MacOS" / name
            try:
                os.link(source, target)
            except OSError:
                shutil.copy2(source, target)
            self.aliases[name] = (role, target)
        return self.aliases[name][1]

    # -- sandbox -----------------------------------------------------------------------------------------------
    def tag(self, phase: str | None = None) -> str:
        return f"fileid-offline-{self.run_id}-{phase or self.phase}"

    def profile(self, phase: str | None = None, tripwire: bool | None = None, proxy: bool = True) -> str:
        """Deny and tag every network operation. The tripwire kills only on IP sockets and the DNS resolver's
        socket: this macOS also runs the unix-socket rules on link() and rename() into a matching folder (they
        still succeed), so a kill on every unix-socket rule would stop ordinary file moves."""
        kill = (not self.args.log_only) if tripwire is None else tripwire
        message = f'(with message "{self.tag(phase)}")'
        text = (
            "(version 1)\n(allow default)\n"
            f"(deny network-outbound {message})\n"
            f"(deny network-bind {message})\n"
        )
        if kill:
            text += (
                f"(deny network-outbound (remote ip) {message} (with send-signal SIGKILL))\n"
                f'(deny network-outbound (remote unix-socket (path-literal "{DNS_SOCKET}")) {message} '
                "(with send-signal SIGKILL))\n"
                f"(deny network-bind (local ip) {message} (with send-signal SIGKILL))\n"
            )
        if proxy:
            text += f'(allow network-outbound (remote tcp "localhost:{self.recorder.port}"))\n'
        return text

    def sandboxed(self, argv: list[str], **kw) -> list[str]:
        return ["/usr/bin/sandbox-exec", "-p", self.profile(**kw), *argv]

    def env(self, state: Path, models: Path, proxy: bool = True) -> dict[str, str]:
        state.mkdir(parents=True, exist_ok=True)
        for sub in ("home", "tmp", "cache", "config"):
            (state / sub).mkdir(exist_ok=True)
        env = {
            "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
            "LANG": "en_US.UTF-8",
            "TERM": "xterm-256color",
            "TZ": "UTC",
            "HOME": str(state / "home"),
            "CFFIXED_USER_HOME": str(state / "home"),
            "TMPDIR": str(state / "tmp") + "/",
            "XDG_DATA_HOME": str(state),
            "XDG_CACHE_HOME": str(state / "cache"),
            "XDG_CONFIG_HOME": str(state / "config"),
            "FILEID_DB": str(state / "fileid.sqlite"),
            "FILEID_DATABASE_PATH": str(state / "fileid.sqlite"),
            "FILEID_MODELS_DIR": str(models),
            "FILEID_HF_CACHE_ROOT": str(models / "huggingface"),
            "FILEID_ENGINE_BIN": str(self.binary("engine")),
            "ORT_DISABLE_TELEMETRY": "1",
        }
        if proxy:
            url = f"http://127.0.0.1:{self.recorder.port}"
            for name in ("HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"):
                env[name] = env[name.lower()] = url
            env["NO_PROXY"] = env["no_proxy"] = ""
        return env

    def begin(self, phase: str) -> None:
        self.phase = self.recorder.phase = phase
        self.phase_windows.append((phase, time.strftime("%Y-%m-%d %H:%M:%S")))
        say(f"== phase {phase} (tag {self.tag()})")

    def set_step(self, name: str) -> None:
        self.step = self.recorder.step = name

    def note_exit(self, what: str, code: int | None) -> None:
        if code == -signal.SIGKILL or code == 128 + signal.SIGKILL:
            self.killed.append({"phase": self.phase, "step": self.step, "process": what, "exit": code})
            say(f"!! {what} was killed by the network tripwire at {self.phase}/{self.step}")

    def denials(self, since: str) -> list[dict]:
        command = ["/usr/bin/log", "show", "--style", "ndjson", "--start", since, "--predicate",
                   f'sender == "Sandbox" AND eventMessage CONTAINS "fileid-offline-{self.run_id}-"']
        out = subprocess.run(command, capture_output=True, text=True, check=False).stdout
        found = []
        for line in out.splitlines():
            if not line.startswith("{"):
                continue
            try:
                message = json.loads(line).get("eventMessage") or ""
            except ValueError:
                continue
            first, _, rest = message.partition("\n")
            match = DENIAL_RE.search(first)
            phase = rest.strip().rsplit("-", 1)[-1] if rest.strip().startswith(f"fileid-offline-{self.run_id}-") else "?"
            if match:
                record = {"phase": phase, **match.groupdict()}
                record["binary"] = self.aliases.get(record["process"], ("other", None))[0]
                found.append(record)
        return found

    # -- step runner --------------------------------------------------------------------------------------------
    def run_step(self, name: str, fn, required: bool = True):
        self.set_step(name)
        started = time.time()
        try:
            result = fn()
            status = "ok"
        except Exception as error:  # noqa: BLE001 - every failure is reported, not raised
            result, status = repr(error), "failed"
        entry = {"phase": self.phase, "step": name, "status": status,
                 "seconds": round(time.time() - started, 1), "result": short(result)}
        self.steps.append(entry)
        say(f"[{status:6}] {self.phase}/{name} ({entry['seconds']}s): {entry['result'][:220]}")
        if status != "ok" and required:
            self.coverage_failures.append(f"{self.phase}/{name}: {entry['result'][:300]}")
        return result if status == "ok" else None


def short(value, limit: int = 600) -> str:
    try:
        text = json.dumps(value, ensure_ascii=False, default=str)
    except (TypeError, ValueError):
        text = repr(value)
    return text[:limit]


class Engine:
    """One engine process over newline-delimited JSON IPC. Events can arrive on stdout or stderr."""

    def __init__(self, run: Run, state: Path, models: Path, proxy: bool = True, tripwire: bool | None = None) -> None:
        self.run = run
        self.events: queue.Queue = queue.Queue()
        env = run.env(state, models, proxy=proxy)
        self.stderr = open(state / "engine-stderr.log", "a", encoding="utf-8", errors="replace")
        self.process = subprocess.Popen(
            run.sandboxed([str(run.binary("engine"))], tripwire=tripwire, proxy=proxy),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            env=env, text=True, bufsize=1, errors="replace")
        for stream, keep in ((self.process.stdout, False), (self.process.stderr, True)):
            threading.Thread(target=self._pump, args=(stream, keep), daemon=True).start()

    def _pump(self, stream, keep: bool) -> None:
        for line in stream:
            if keep:
                self.stderr.write(line)
            text = line.strip()
            if not text.startswith("{"):
                continue
            try:
                event = json.loads(text)
            except ValueError:
                continue
            if isinstance(event, dict) and isinstance(event.get("payload"), dict) and event["payload"]:
                self.events.put(event)

    def send(self, name: str, body=None) -> str:
        command_id = str(uuid.uuid4())
        self.process.stdin.write(json.dumps({"id": command_id, "payload": {name: {} if body is None else body}}) + "\n")
        self.process.stdin.flush()
        return command_id

    def wait(self, predicate, timeout: float = 120):
        end = time.time() + timeout * self.run.scale
        while time.time() < end:
            try:
                event = self.events.get(timeout=0.5)
            except queue.Empty:
                if self.process.poll() is not None:
                    self.run.note_exit("engine", self.process.returncode)
                    raise RuntimeError(f"engine exited with {self.process.returncode}")
                continue
            if predicate(event):
                return event
        raise TimeoutError("no reply")

    def wait_kind(self, *kinds: str, timeout: float = 120):
        return inner(self.wait(lambda e: kind(e) in kinds, timeout))

    def call(self, name: str, body, *kinds: str, timeout: float = 120):
        self.send(name, body)
        event = self.wait(lambda e: kind(e) in kinds, timeout)
        return kind(event), inner(event)

    def catalog(self, action: str, timeout: float = 180, **fields):
        request_id = str(uuid.uuid4())
        self.send("catalogRequest", {"request": {"requestID": request_id, "action": action, **fields}})
        return inner(self.wait(lambda e: kind(e) == "catalogResponse" and inner(e).get("requestID") == request_id
                               or is_reply_error(e, request_id), timeout))

    def tool(self, action: str, timeout: float = 300, **fields):
        request_id = str(uuid.uuid4())
        self.send("toolRequest", {"request": {"requestID": request_id, "action": action, **fields}})
        return inner(self.wait(lambda e: kind(e) == "toolResponse" and inner(e).get("requestID") == request_id
                               or is_reply_error(e, request_id), timeout))

    def close(self) -> int | None:
        try:
            self.send("shutdown")
            self.process.stdin.close()
        except (OSError, ValueError):
            pass
        try:
            self.process.wait(timeout=60)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.run.note_exit("engine", self.process.returncode)
        self.stderr.close()
        return self.process.returncode


def is_reply_error(event, request_id: str) -> bool:
    """An error for this request; command_decode_failed carries no commandID, so it ends the wait too."""
    if kind(event) != "error":
        return False
    body = inner(event)
    return body.get("commandID") == request_id or body.get("kind") == "command_decode_failed"


def kind(event) -> str:
    return next(iter(event["payload"]))


def inner(event):
    value = event["payload"][kind(event)]
    if isinstance(value, dict) and set(value) == {"_0"}:
        value = value["_0"]
    return value if isinstance(value, dict) else {"value": value}


# -- flows ------------------------------------------------------------------------------------------------------
def engine_flows(run: Run, state: Path, library: Path, models: Path, out: Path) -> None:
    engine = Engine(run, state, models)
    step = run.run_step
    step("ready", lambda: engine.wait_kind("ready", timeout=120))
    db_path = state / "fileid.sqlite"

    def q(sql: str, *params):
        with sqlite3.connect(f"file:{db_path}?mode=ro", uri=True, timeout=30) as db:
            return db.execute(sql, params).fetchall()

    def ids(sql: str, *params) -> list[int]:
        try:
            return [row[0] for row in q(sql, *params)]
        except sqlite3.Error:
            return []

    step("healthCheck", lambda: engine.call("healthCheck", {"requestID": "h1"}, "healthCheckResult"))
    def list_models():
        catalog = engine.call("listModels", {"requestID": "m1"}, "modelCatalog")[1]
        return [(m.get("kind") or m.get("id"), m.get("installed") or m.get("state"))
                for m in catalog.get("items", catalog.get("models", []))][:20]

    step("listModels", list_models)
    step("acceptFaceGrouping", lambda: engine.catalog("acceptFaceGrouping"))

    def scan(rescan: bool):
        engine.send("startScan", {"rootPath": str(library), "rescan": rescan})
        errors: dict[str, int] = {}
        while True:
            event = engine.wait(lambda e: True, timeout=3600)
            if kind(event) == "error":
                key = str(inner(event).get("kind"))
                errors[key] = errors.get(key, 0) + 1
            if kind(event) == "scanComplete":
                return {"complete": inner(event), "errors": errors}

    step("scan-cold", lambda: scan(False))
    step("runFaceClustering", lambda: engine.call("runFaceClustering", {}, "faceClusteringComplete", "error",
                                                  timeout=900))
    step("rescan-full", lambda: scan(True))
    step("rescan-unchanged", lambda: scan(False))
    step("listRoots", lambda: engine.call("listRoots", {"requestID": "r1"}, "rootsList"))

    def search_text():
        return {query: len(engine.catalog("search", query=query, limit=20).get("hits") or [])
                for query in ("invoice", "receipt", "birthday", "dog", "beach", "2019", "Café", "日本語", "IMG")}

    step("search-text", search_text)

    def search_tags():
        return {tag: len(engine.catalog("search", query=tag, limit=50).get("hits") or [])
                for tag, in q("select tag from tags group by tag order by count(*) desc limit 5")}

    step("search-tag", search_tags)

    def clip_model():
        rows = q("select model from clip_embeddings limit 1")
        return rows[0][0] if rows else None

    def search_semantic():
        out_rows = {}
        for query in ("a person smiling", "a document with text", "a dog on grass"):
            name, reply = engine.call("embedTextQuery", {"query": query, "queryID": str(uuid.uuid4())},
                                      "clipTextEmbedding", "error")
            vector = reply.get("vector") or reply.get("embedding")
            if name == "error" or not vector or not clip_model():
                out_rows[query] = ("no vector", reply.get("kind") or reply.get("message"))
                continue
            hits = engine.catalog("search", searchMode="semantic", queryVector=vector,
                                  embeddingModel=clip_model(), limit=10).get("hits") or []
            out_rows[query] = len(hits)
        return out_rows

    step("search-semantic", search_semantic)

    def search_similar():
        file_ids = ids("select file_id from clip_embeddings limit 1 offset 5") or ids("select id from files limit 1")
        if not file_ids:
            return "no files"
        name, reply = engine.call("embedImageQuery", {"fileID": file_ids[0], "queryID": "iq1"},
                                  "clipTextEmbedding", "error")
        vector = reply.get("vector") or reply.get("embedding")
        if name == "error" or not vector or not clip_model():
            return ("no vector", reply.get("kind") or reply.get("message"))
        return len(engine.catalog("search", searchMode="semantic", queryVector=vector,
                                  embeddingModel=clip_model(), limit=5).get("hits") or [])

    step("search-similar", search_similar)
    step("detail", lambda: [engine.catalog("detail", fileID=file_id).get("status")
                            for file_id in ids("select id from files order by path_text limit 3")])

    def people():
        persons = ids("select p.id from persons p join face_prints f on f.person_id = p.id "
                      "group by p.id order by count(*) desc limit 2")
        result = {"persons": len(ids("select id from persons"))}
        if persons:
            engine.send("renamePerson", {"personID": persons[0], "firstName": "Pat", "lastName": "Example"})
            time.sleep(1)
            result["suggestions"] = engine.call("findMergeSuggestions", {}, "mergeSuggestions", "error",
                                                timeout=300)[0]
        if len(persons) == 2:
            faces = ids("select id from face_prints where person_id = ?", persons[1])
            engine.send("mergeClusters", {"sourcePersonID": persons[1], "destinationPersonID": persons[0]})
            time.sleep(2)
            engine.send("revertMerge", {"sourcePersonID": persons[1], "destinationPersonID": persons[0],
                                        "faceIDsToRevert": faces})
            time.sleep(2)
        result["review"] = engine.call("listFaceReview", {"requestID": "fr1"}, "faceReview", "error")[0]
        engine.send("markPersonsAsUnknown", {"personIDs": []})
        result["refresh"] = engine.catalog("enqueueFaceRefresh").get("status")
        return result

    step("people", people)

    def cleanup():
        image_ids = ids("select id from files where kind = 'image' order by path_text limit 6")
        return {
            "similarGroups": engine.catalog("similarGroups", limit=5).get("status"),
            "autoTakeGroups": engine.catalog("autoTakeGroups", limit=5).get("status"),
            "enqueueTakeGrouping": engine.catalog("enqueueTakeGrouping").get("status"),
            "takeGroupProposals": engine.catalog("takeGroupProposals").get("status"),
            "scoreTakes": engine.catalog("scoreTakes", fileIDs=image_ids).get("status"),
            "suggestTakeGroups": engine.catalog("suggestTakeGroups", fileIDs=image_ids).get("status"),
            "rankTakesWithGoal": engine.catalog("rankTakesWithGoal", query="everyone smiling",
                                                fileIDs=image_ids).get("status"),
        }

    step("cleanup", cleanup)

    def moments():
        videos = ids("select id from files where kind = 'video' limit 3")
        return {"enqueueTimeline": engine.catalog("enqueueTimeline", fileIDs=videos).get("status"),
                "listEvents": engine.catalog("listEvents").get("status"),
                "jobs": engine.catalog("jobs").get("status")}

    step("moments", moments)

    def deep_analyze():
        first = ids("select id from files where kind = 'image' limit 1")
        result = {}
        for vlm in ("gemma_3_4b", "qwen2_5_vl_7b"):
            if first:
                engine.send("deepAnalyzeFile", {"fileID": first[0], "modelKind": vlm})
                event = engine.wait(lambda e: kind(e) in ("error", "deepAnalyzeFileDone", "deepAnalyzeComplete"), 300)
                result[vlm] = (kind(event), inner(event).get("kind"))
        engine.send("deepAnalyzeFolder", {"pathPrefix": str(library), "modelKind": "gemma_3_4b"})
        event = engine.wait(lambda e: kind(e) in ("error", "deepAnalyzeComplete"), 300)
        result["folder"] = (kind(event), inner(event).get("kind"))
        engine.send("deepAnalyzeAll", {"modelKind": "gemma_3_4b", "skipExisting": True})
        event = engine.wait(lambda e: kind(e) in ("error", "deepAnalyzeComplete"), 300)
        result["all"] = (kind(event), inner(event).get("kind"))
        engine.send("deepAnalyzeCancel", {})
        return result

    step("deep-analyze", deep_analyze)

    def benchmark():
        name, reply = engine.call("benchmarkModel", {"requestID": "b1", "modelKind": "gemma_3_4b", "tune": False},
                                  "benchmarkResult", "error", timeout=600)
        return name, reply.get("status") or reply.get("kind")

    step("benchmarkModel", benchmark)

    def rename():
        files = ids("select id from files where kind = 'image' order by path_text limit 20")
        proposal = engine.catalog("proposeNames", fileIDs=files, naming={"style": "short", "maxLength": 40})
        hits = [h for h in proposal.get("hits") or [] if h.get("text") and "|group:" not in str(h.get("evidenceID"))]
        result = {"proposed": len(proposal.get("hits") or []), "named": len(hits)}
        if hits:
            hit = hits[0]
            old = Path(hit["path"]).name
            result["rename"] = engine.call("renameFiles", {"renames": [{"fileID": hit["fileID"],
                                                                        "newName": hit["text"]}]},
                                           "bulkActionResult", "error")[0]
            result["renameBack"] = engine.call("renameFiles", {"renames": [{"fileID": hit["fileID"], "newName": old}]},
                                               "bulkActionResult", "error")[0]
            result["learnNames"] = engine.catalog(
                "learnNames", naming={"style": "short", "maxLength": 40},
                nameEdits=[{"fileID": hit["fileID"], "proposed": hit["text"], "applied": hit["text"]}]).get("status")
        result["namePreferences"] = engine.catalog("namePreferences").get("status")
        result["resetNamePreferences"] = engine.catalog("resetNamePreferences").get("status")
        return result

    step("rename-suggestions", rename)

    def file_tools():
        out.mkdir(parents=True, exist_ok=True)
        capabilities = engine.tool("capabilities")
        photos = ids("select id from files where kind = 'image' and failed = 0 and lower(extension) in "
                     "('jpg', 'jpeg', 'png') order by path_text limit 3")
        preview = engine.tool("preview", fileIDs=photos, destination=str(out),
                              recipe={"kind": "photo", "format": "jpeg", "maxDimension": 1024})
        operation = preview.get("operationID")
        executed = engine.tool("execute", operationID=operation, destination=str(out), timeout=600) if operation else {}
        undone = engine.tool("undo", operationID=operation, destination=str(out)) if operation else {}
        videos = ids("select id from files where kind = 'video' and failed = 0 order by path_text limit 1")
        remux = engine.tool("preview", fileIDs=videos, destination=str(out),
                            recipe={"kind": "remux", "format": "mov", "maxDimension": 8192})
        if remux.get("operationID"):
            engine.tool("execute", operationID=remux["operationID"], destination=str(out), timeout=600)
        return {"capabilities": capabilities.get("status"), "preview": preview.get("status"),
                "execute": executed.get("status"), "undo": undone.get("status"), "remux": remux.get("status"),
                "history": engine.tool("history").get("status")}

    step("file-tools", file_tools)

    def chat():
        replies = []
        for text, use_model in (("how many photos do I have?", False), ("show me pictures of people", False),
                                ("find my invoices from 2019", False), ("describe my photos", True)):
            request_id = str(uuid.uuid4())
            engine.send("chatRequest", {"request": {"requestID": request_id, "conversationID": "c1", "action": "send",
                                                    "text": text, "useModel": use_model}})
            reply = inner(engine.wait(lambda e: kind(e) == "chatResponse" and inner(e).get("requestID") == request_id
                                      and inner(e).get("status") != "streaming", 300))
            replies.append((use_model, reply.get("status")))
        return replies

    step("chat", chat)

    def thumbnails():
        videos = [row[0] for row in q("select path_text from files where kind = 'video' and failed = 0 limit 2")]
        return [engine.call("generateVideoThumbnail", {"path": path}, "thumbnailGenerated", "error")[0]
                for path in videos]

    step("video-thumbnails", thumbnails)

    def tags():
        files = ids("select id from files order by id limit 3")
        return [engine.call("applyTags", {"fileIDs": files, "tags": ["offline-check"], "mode": mode},
                            "bulkActionResult", "error")[0] for mode in ("add", "remove")]

    step("apply-tags", tags)

    def organize():
        name, plan = engine.call("planRestructure", {"libraryRoot": str(library)}, "restructurePlan", "error",
                                 timeout=900)
        moves = plan.get("moves") or []
        if name == "error":
            return ("plan error", plan.get("message"))
        engine.send("applyRestructure", {"libraryRoot": str(library), "planID": plan.get("planID"), "moves": moves,
                                         "useSymlinks": False})
        applied = engine.wait_kind("restructureApplyResult", "error", timeout=1800)
        engine.send("undoRestructure", {"libraryRoot": str(library)})
        undone = engine.wait_kind("restructureApplyResult", "error", timeout=1800)
        return {"moves": len(moves), "applied": applied.get("applied"), "undone": undone.get("applied")}

    step("organize-plan-apply-undo", organize)
    def request_status():
        engine.send("requestStatus")
        try:
            return kind(engine.wait(lambda e: kind(e) in ("queueState", "progress", "error"), 15))
        except TimeoutError:
            return "no reply while idle"

    step("requestStatus", request_status)
    step("removeFaceGrouping", lambda: engine.catalog("removeFaceGrouping", timeout=600).get("status"))
    step("wipeLibrary", lambda: engine.call("wipeLibrary", {}, "libraryWiped", "error", timeout=300)[0])
    step("shutdown", lambda: engine.close())


def cli_flows(run: Run, state: Path, library: Path, models: Path) -> None:
    env = run.env(state, models)

    def cli(*argv: str, timeout: float = 600, ok_codes=(0,)):
        result = subprocess.run(run.sandboxed([str(run.binary("cli")), "--no-color", *argv]), env=env,
                                capture_output=True, text=True, errors="replace", timeout=timeout * run.scale,
                                stdin=subprocess.DEVNULL, check=False)
        run.note_exit("fileid " + " ".join(argv[:2]), result.returncode)
        if result.returncode not in ok_codes:
            raise RuntimeError(f"exit {result.returncode}: {(result.stderr or result.stdout).strip()[-300:]}")
        return (result.stdout.strip().splitlines() or [""])[-1][:200]

    step = run.run_step
    sample = next((p for p in sorted(library.rglob("*.jpg")) if p.is_file()), None)
    step("help", lambda: cli("--help"))
    step("scan", lambda: cli("scan", str(library)))
    step("scan-rescan", lambda: cli("scan", str(library), "--rescan"))
    step("scan-models", lambda: cli("scan", str(library), "--models", timeout=3600), required=has_models(models))
    step("search", lambda: cli("search", "invoice"))
    step("search-json", lambda: cli("--json", "search", "receipt", "--limit", "5"))
    if sample:
        step("search-similar", lambda: cli("search", "--similar", str(sample), ok_codes=(0, 1)))
        step("info", lambda: cli("info", str(sample)))
    step("people", lambda: cli("people"))
    step("dedupe", lambda: cli("dedupe"))
    step("dedupe-similar", lambda: cli("dedupe", "--similar", "--threshold", "6"))
    step("dedupe-apply-dry-run", lambda: cli("dedupe", "--apply", "--dry-run"))
    step("restructure-plan", lambda: cli("restructure", str(library)))
    step("restructure-apply", lambda: cli("restructure", "--apply", "--yes", str(library), timeout=1800))
    step("models-list", lambda: cli("models", "list"))
    step("models-download-dry-run", lambda: cli("models", "download", "--all", "--dry-run"))


class Tui:
    def __init__(self, run: Run, env: dict[str, str], db: Path) -> None:
        self.run = run
        self.screen = bytearray()
        self.status: int | None = None
        argv = run.sandboxed([str(run.binary("tui")), "--db", str(db)])
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            try:
                os.execve(argv[0], argv, env)
            finally:
                os._exit(127)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 45, 140, 0, 0))
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        while True:
            try:
                chunk = os.read(self.fd, 65536)
            except OSError:
                return
            if not chunk:
                return
            self.screen.extend(chunk)

    def keys(self, text: str, pause: float = 0.6) -> None:
        for ch in text:
            if not self.alive():
                raise RuntimeError(f"fileid-tui exited; screen: {self.text()[-300:]!r}")
            os.write(self.fd, ch.encode())
            time.sleep(0.05)
        time.sleep(pause)

    def text(self) -> str:
        return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", " ", self.screen.decode("utf-8", "replace"))

    def alive(self) -> bool:
        if self.status is None:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.status = status
        return self.status is None

    def quit(self, transcript: Path) -> int | None:
        transcript.write_text(self.text(), encoding="utf-8")
        if self.alive():
            self.keys("q", 1)
        end = time.time() + 30
        while time.time() < end and self.alive():
            time.sleep(0.5)
        if self.alive():
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
            return None
        code = -os.WTERMSIG(self.status) if os.WIFSIGNALED(self.status) else os.WEXITSTATUS(self.status)
        self.run.note_exit("fileid-tui", code)
        return code


def tui_flows(run: Run, state: Path, library: Path, models: Path, db: Path) -> None:
    env = run.env(state, models)

    def browse():
        tui = Tui(run, env, db)
        time.sleep(3)
        for key in "123456":
            tui.keys(key, 1.0)
        tui.keys("1/invoice\r", 1.5)
        tui.keys("\x1b?", 1.0)
        tui.keys("?r", 2.0)
        alive = tui.alive()
        code = tui.quit(state / "tui-browse.txt")
        if not alive:
            raise RuntimeError(f"fileid-tui exited early ({code})")
        return code

    run.run_step("tabs-search-reload", browse)

    def engine_running() -> bool:
        return subprocess.run(["/usr/bin/pgrep", "-f", str(run.binary("engine"))], capture_output=True,
                              check=False).returncode == 0

    def scan():
        tui = Tui(run, env, db)
        time.sleep(3)
        tui.keys("st", 1.0)
        tui.keys(str(library), 0.5)
        tui.keys("\t", 2.0)
        # The screen arrives as terminal diffs, so its text is not searched; the TUI's engine process is watched.
        end = time.time() + 60 * run.scale
        while time.time() < end and not engine_running():
            time.sleep(0.5)
        started = engine_running()
        end = time.time() + 3600 * run.scale
        while time.time() < end and engine_running() and tui.alive():
            time.sleep(2)
        time.sleep(5)
        code = tui.quit(state / "tui-scan.txt")
        with sqlite3.connect(f"file:{db}?mode=ro", uri=True) as connection:
            scanned = connection.execute("select count(*) from files where path_text like ?",
                                         (f"{library}/%",)).fetchone()[0]
        if not started or not scanned:
            raise RuntimeError(f"the TUI scan did not run (engine seen {started}, {scanned} files catalogued, "
                               f"exit {code}); screen in {state / 'tui-scan.txt'}")
        return {"catalogued": scanned, "exit": code}

    run.run_step("folder-browser-scan", scan, required=has_models(models))


def install_flows(run: Run, state: Path) -> None:
    models = state / "models-empty"
    models.mkdir(parents=True, exist_ok=True)
    env = run.env(state, models)
    step = run.run_step

    if run.args.cli:
        def cli_download():
            result = subprocess.run(run.sandboxed([str(run.binary("cli")), "--no-color", "models", "download",
                                                   "mobileclip_s2"]), env=env, capture_output=True, text=True,
                                    errors="replace", timeout=900 * run.scale, stdin=subprocess.DEVNULL, check=False)
            run.note_exit("fileid models download", result.returncode)
            return result.returncode, (result.stderr.strip().splitlines() or [""])[-1][:200]

        step("cli-models-download", cli_download)

    def prewarm():
        engine = Engine(run, state / "engine", models)
        engine.wait_kind("ready", timeout=120)
        engine.send("prewarmModel", {"modelKind": PREWARM_MODEL})
        event = engine.wait(lambda e: kind(e) == "error", 900)
        engine.close()
        return kind(event), inner(event).get("kind")

    step("engine-prewarmModel", prewarm)

    if run.args.tui:
        def tui_download():
            tui = Tui(run, env, state / "tui.sqlite")
            time.sleep(3)
            tui.keys("D", 1.5)
            tui.keys("y", 30)
            return tui.quit(state / "tui-download.txt")

        step("tui-download-key", tui_download)


def controls(run: Run, state: Path) -> None:
    env = run.env(state, state / "models-empty")
    env_direct = run.env(state, state / "models-empty", proxy=False)
    curl = ["/usr/bin/curl", "-sS", "-m", "10", "-o", "/dev/null"]
    since = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(time.time() - 2))
    tag_log = f"{run.phase}log"

    def denied_and_logged():
        result = subprocess.run(run.sandboxed([*curl, "--noproxy", "*", "https://example.com"],
                                              phase=tag_log, tripwire=False), env=env_direct,
                                capture_output=True, check=False)
        if result.returncode == 0:
            run.control_failures.append(f"{run.phase}: curl reached example.com under the profile (not enforced)")
        return result.returncode

    def tripwire():
        result = subprocess.run(run.sandboxed([*curl, "--noproxy", "*", "https://93.184.215.14"], tripwire=True),
                                env=env_direct, capture_output=True, check=False)
        if result.returncode != -signal.SIGKILL:
            run.control_failures.append(f"{run.phase}: the tripwire did not kill curl (exit {result.returncode})")
        return result.returncode

    def proxied():
        before = len(run.recorder.hits)
        subprocess.run(run.sandboxed([*curl, "https://example.com"], tripwire=True), env=env,
                       capture_output=True, check=False)
        hosts = [hit["host"] for hit in run.recorder.hits[before:]]
        if "example.com" not in hosts:
            run.control_failures.append(f"{run.phase}: the recorder did not see curl's request ({hosts})")
        del run.recorder.hits[before:]
        return hosts

    def engine_caught():
        models = state / "models-empty"
        engine = Engine(run, state / "engine", models, proxy=False, tripwire=not run.args.log_only)
        try:
            engine.wait_kind("ready", timeout=120)
            engine.send("prewarmModel", {"modelKind": PREWARM_MODEL})
            event = engine.wait(lambda e: kind(e) == "error", 300)
            result = (kind(event), inner(event).get("kind"))
        except RuntimeError as error:
            result = str(error)
        killed = engine.process.poll() == -signal.SIGKILL
        code = engine.close() if engine.process.poll() is None else engine.process.returncode
        return {"result": result, "killed": killed, "exit": code}

    run.run_step("curl-denied", denied_and_logged)
    run.run_step("curl-tripwire", tripwire)
    run.run_step("curl-through-recorder", proxied)
    engine_result = run.run_step("engine-download-without-proxy", engine_caught)
    time.sleep(4)
    records = run.denials(since)
    mine = [r for r in records if r["phase"] == tag_log and r["process"] == "curl"]
    if not mine:
        run.control_failures.append(f"{run.phase}: the unified log has no record of curl's denied attempt")
    engine_records = [r for r in records if r["phase"] == run.phase and r["binary"] == "engine"]
    if not run.args.log_only and not (engine_result or {}).get("killed"):
        run.control_failures.append(f"{run.phase}: the engine's download without the proxy was not stopped by "
                                    f"the tripwire ({engine_result})")
    if run.args.log_only and not engine_records:
        run.control_failures.append(f"{run.phase}: no logged denial for the engine's download without the proxy")
    say(f"control records: curl {len(mine)}, engine {len(engine_records)} "
        f"({sorted({(r['process'], r['operation'], r['target']) for r in engine_records})})")


def make_unsorted_folder(library: Path, count: int = 40) -> None:
    """Clone up to `count` files into one flat folder, the loose pile Organize plans moves for."""
    unsorted = library / "Unsorted"
    unsorted.mkdir(exist_ok=True)
    picked = sorted(p for p in library.rglob("*") if p.is_file() and unsorted not in p.parents)[::7][:count]
    for index, path in enumerate(picked):
        subprocess.run(["/bin/cp", "-c", str(path), str(unsorted / f"{index:03d}-{path.name}")], check=True)


def is_network(record: dict) -> bool:
    """An IP socket or the DNS resolver's socket; any other unix-domain socket is local IPC."""
    target = record["target"]
    return target.startswith(("remote:", "local:")) or target.replace("/private", "", 1) == DNS_SOCKET.replace(
        "/private", "", 1) or not target.startswith("/")


def has_models(models: Path) -> bool:
    return any(path.suffix == ".onnx" for path in models.rglob("*"))


def refuse_live(path: Path, what: str) -> None:
    resolved = path.resolve()
    for folder in LIVE_FOLDERS:
        live = Path(os.path.expanduser(folder)).resolve()
        if resolved == live or live in resolved.parents or resolved in live.parents:
            sys.exit(f"refusing {what} {path}: it is or contains {folder}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0],
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--engine", required=True, type=Path, help="release FileIDEngine (or the app's fileidd)")
    parser.add_argument("--cli", type=Path, help="release `fileid` CLI")
    parser.add_argument("--tui", type=Path, help="release `fileid-tui`")
    parser.add_argument("--library", required=True, type=Path, help="folder of test files (copied, never changed)")
    parser.add_argument("--models", type=Path, help="scratch copy of the model folder (FILEID_MODELS_DIR layout)")
    parser.add_argument("--work", required=True, type=Path, help="new or empty scratch folder for every state")
    parser.add_argument("--log-only", action="store_true", help="no SIGKILL tripwire; list every logged attempt")
    parser.add_argument("--skip-install", action="store_true", help="skip the model-install phase")
    parser.add_argument("--timeout-scale", type=float, default=1.0, help="multiply every timeout (slow machines)")
    args = parser.parse_args()

    if sys.platform != "darwin" or not Path("/usr/bin/sandbox-exec").exists():
        print("check_offline_capture.py runs only on macOS (needs /usr/bin/sandbox-exec and /usr/bin/log)")
        return 2
    for name in ("engine", "cli", "tui"):
        value = getattr(args, name)
        if value is not None:
            if not value.is_file():
                parser.error(f"--{name} {value} is not a file")
            setattr(args, name, value.resolve())
    refuse_live(args.work, "--work")
    if args.models:
        refuse_live(args.models, "--models")
    if args.work.exists() and any(args.work.iterdir()):
        parser.error(f"--work {args.work} must not exist or be empty")

    run = Run(args)
    work = run.work
    work.mkdir(parents=True, exist_ok=True)
    library = work / "library"
    subprocess.run(["/usr/bin/ditto", "--norsrc", "--noextattr", "--noacl", str(args.library), str(library)], check=True)

    def clone_models(name: str) -> Path:
        """A clone per phase: the engine phase removes face grouping, which deletes the face models."""
        target = work / name
        if args.models:
            subprocess.run(["/bin/cp", "-cR", str(args.models.resolve()), str(target)], check=True)
        else:
            target.mkdir()
        return target

    # Locked (uchg) files copied from a camera card or an exFAT drive would make Organize and renames refuse.
    subprocess.run(["/usr/bin/chflags", "-R", "nouchg", str(library)], check=True)
    make_unsorted_folder(library)
    files = sum(1 for p in library.rglob("*") if p.is_file())
    say(f"run {run.run_id}: {files} files copied, models {'cloned' if args.models else 'none'}, "
        f"recorder 127.0.0.1:{run.recorder.port}, tripwire {'off' if args.log_only else 'on'}")
    started = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(time.time() - 2))

    run.begin("control1")
    controls(run, work / "control1")
    if run.control_failures:
        return finish(run, started, files)

    run.begin("engine")
    engine_flows(run, work / "engine", library, clone_models("models-engine"), work / "tool-out")
    if args.cli:
        run.begin("cli")
        cli_library = work / "library-cli"
        subprocess.run(["/bin/cp", "-cR", str(library), str(cli_library)], check=True)
        cli_flows(run, work / "cli", cli_library, clone_models("models-cli"))
    if args.tui:
        run.begin("tui")
        tui_db = work / "cli" / "fileid.sqlite" if args.cli else work / "engine" / "fileid.sqlite"
        tui_library = work / "library-tui"
        subprocess.run(["/bin/cp", "-cR", str(library), str(tui_library)], check=True)
        tui_flows(run, work / "tui", tui_library, clone_models("models-tui"), tui_db)
    if not args.skip_install:
        run.begin("install")
        install_flows(run, work / "install")
    run.begin("control2")
    controls(run, work / "control2")
    return finish(run, started, files)


def finish(run: Run, started: str, files: int) -> int:
    time.sleep(4)
    records = run.denials(started)
    control_phases = {"control1", "control2", "control1log", "control2log"}
    flow_records = [r for r in records if r["phase"] not in control_phases]
    unexpected_denials = [r for r in flow_records if is_network(r)]
    local_sockets = [r for r in flow_records if not is_network(r)]
    flow_hits = [h for h in run.recorder.hits if h["phase"] not in control_phases]
    unexpected_hits = [h for h in flow_hits if h["phase"] != "install" or not hf_host(h["host"])]
    install_hits = [h for h in flow_hits if h["phase"] == "install" and hf_host(h["host"])]
    killed = [k for k in run.killed if k["phase"] not in control_phases]
    if not run.args.skip_install and not run.control_failures and not install_hits:
        run.coverage_failures.append("install: no download attempt reached the recorder")
    report = {
        "runID": run.run_id, "files": files, "tripwire": not run.args.log_only,
        "controlFailures": run.control_failures, "coverageFailures": run.coverage_failures,
        "unexpectedDenials": unexpected_denials, "unexpectedRecorderHits": unexpected_hits,
        "localSocketDenials": local_sockets,
        "tripwireKills": killed,
        "installDestinations": sorted({f"{h['method']} {h['host']}:{h['port']}" for h in install_hits}),
        "installAttempts": len(install_hits),
        "steps": run.steps,
    }
    (run.work / "offline-report.json").write_text(json.dumps(report, indent=1, ensure_ascii=False))
    run.recorder.close()
    print()
    print(f"Steps: {sum(s['status'] == 'ok' for s in run.steps)}/{len(run.steps)} ran")
    print(f"Install destinations: {report['installDestinations'] or 'none'} ({len(install_hits)} attempts)")
    for denial in unexpected_denials:
        print(f"UNEXPECTED denial [{denial['phase']}]: {denial['binary']} {denial['process']}({denial['pid']}) "
              f"{denial['operation']} {denial['target']}")
    for record in local_sockets:
        print(f"note: local socket (not network) [{record['phase']}]: {record['binary']} {record['operation']} "
              f"{record['target']}")
    for hit in unexpected_hits:
        print(f"UNEXPECTED request [{hit['phase']}/{hit['step']}]: {hit['method']} {hit['target']}")
    for kill in killed:
        print(f"UNEXPECTED tripwire kill [{kill['phase']}/{kill['step']}]: {kill['process']}")
    for failure in run.control_failures:
        print(f"CONTROL FAILED: {failure}")
    for failure in run.coverage_failures:
        print(f"FLOW FAILED: {failure}")
    print(f"Report: {run.work / 'offline-report.json'}")
    if unexpected_denials or unexpected_hits or killed:
        print("FAIL: unexpected network attempt")
        return 1
    if run.control_failures:
        print("FAIL: the sandbox was not enforced or not recorded")
        return 2
    if run.coverage_failures:
        print("FAIL: not every flow ran")
        return 3
    print("PASS: no network attempt except the user-started model download to huggingface.co")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
