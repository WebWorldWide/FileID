"""Scan inert fixtures through a real FileID engine and check the resulting catalog."""
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import threading
import uuid


def run(engine, scratch):
    state = scratch / "FileID"
    assets = scratch / "assets"
    models = scratch / "models"
    for folder in (state, assets, models):
        folder.mkdir()
    files = {
        "chair.BLEND": "model", "body.step": "model", "car.glb": "model",
        "rig.fbx": "model", "building.dwg": "model", "world.UMAP": "other",
        "project.godot": "other", "props.uasset": "other", "game.pak": "other",
        "checkpoint.sav": "other", "bundle.zip": "other", "README": "other",
        "binary.unrecognized": "other", "copy.pak": "other",
    }
    for name in files:
        (assets / name).write_bytes(b"\0\xff" + ("game.pak" if name == "copy.pak" else name).encode())
    db = state / "fileid.sqlite"
    env = {k: v for k, v in os.environ.items() if not k.startswith("FILEID_")}
    env.update(LOCALAPPDATA=str(scratch), XDG_DATA_HOME=str(scratch), FILEID_DB=str(db),
               FILEID_MODELS_DIR=str(models), HTTP_PROXY="http://127.0.0.1:9",
               HTTPS_PROXY="http://127.0.0.1:9")
    for attempt in range(2):
        with subprocess.Popen([str(engine)], cwd=scratch, env=env, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                              text=True, encoding="utf8") as proc:
            def send(op, args):
                print(json.dumps({"id": str(uuid.uuid4()), "payload": {op: args}}),
                      file=proc.stdin, flush=True)

            timer = threading.Timer(90, proc.kill)
            timer.start()
            complete = False
            try:
                for line in proc.stdout:
                    event = json.loads(line)["payload"]
                    if "ready" in event:
                        send("startScan", {"rootPath": str(assets), "rescan": False})
                    elif "error" in event:
                        raise RuntimeError(event["error"])
                    elif "scanComplete" in event:
                        complete = True
                        send("shutdown", {})
                if proc.wait() or not complete:
                    raise RuntimeError("Engine stopped before scan completion")
            finally:
                timer.cancel()
        with sqlite3.connect(db) as conn:
            rows = conn.execute("SELECT path_text,kind,failed,content_hash FROM files").fetchall()
            found = {Path(path).name: kind for path, kind, failed, _ in rows if not failed}
            if found != files or len(rows) != len(files):
                raise AssertionError(found)
            hashes = {Path(path).name: digest for path, _, _, digest in rows}
            if not hashes["game.pak"] or hashes["game.pak"] != hashes["copy.pak"]:
                raise AssertionError("Duplicate package content was not hashed consistently")
            if not attempt:
                # Simulate an older catalog, then rescan with unchanged size and timestamps.
                conn.execute("UPDATE files SET kind='other' WHERE kind='model' AND lower(extension)='blend'")
        conn.close()
    print(f"Verified {len(files)} mixed assets, duplicate package hashes and incremental reclassification.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="fileid-asset-scan-") as temp:
        run(Path(sys.argv[1]).resolve(strict=True), Path(temp))
