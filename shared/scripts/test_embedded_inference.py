"""Manual integration test for an embedded-only FileID build, with generated pixels only."""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import threading
import uuid


def run(engine, models, scratch):
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "design-preview/production"))
    from accuracy import png
    state = scratch / "FileID"
    state.mkdir()
    database = state / "fileid.sqlite"
    images = scratch / "images"
    images.mkdir()
    (images / "grid.png").write_bytes(png("RBYG" * 4))
    (state / "app-settings.json").write_text('{"gpuExecutionProviderOverride":"cpu"}', encoding="utf8")
    env = {k: v for k, v in os.environ.items() if not k.startswith("FILEID_")}
    env.update(LOCALAPPDATA=str(scratch), XDG_DATA_HOME=str(scratch), FILEID_DB=str(database),
               FILEID_OWN_LLM_VULKAN="0", FILEID_OWN_LLM_THREADS="4",
               FILEID_LLAMA_SERVER=str(scratch / "unavailable-server"),
               FILEID_LLAMA_CLI=str(scratch / "unavailable-cli"),
               HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9")
    if models:
        env["FILEID_MODELS_DIR"] = str(models)
    with subprocess.Popen([str(engine)], cwd=scratch, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8") as proc:
        def send(operation, params):
            print(json.dumps({"id":str(uuid.uuid4()), "payload":{operation:params}}), file=proc.stdin, flush=True)

        deadline = threading.Timer(600, proc.kill)
        deadline.start()
        complete = False
        try:
            for line in proc.stdout:
                event = json.loads(line)["payload"]
                if "error" in event:
                    raise RuntimeError("Engine error during generated image test")
                if "ready" in event:
                    send("startScan", dict(rootPath=str(images), rescan=False))
                elif "scanComplete" in event:
                    print("Scan complete. Requesting a CPU caption.", flush=True)
                    send("deepAnalyzeAll", dict(modelKind="qwen3_vl_4b", skipExisting=False,
                                                tagsOnly=False, proposeRenames=False))
                elif "deepAnalyzeComplete" in event:
                    status = event["deepAnalyzeComplete"]
                    status = status.get("_0", status)
                    if status["processed"] != 1 or status["failed"] or status["cancelled"]:
                        raise RuntimeError(f"Caption request incomplete: {status}")
                    complete = True
                    send("shutdown", {})
                    break
            proc.communicate(timeout=30)
            if proc.returncode or not complete:
                raise RuntimeError("Engine exited before finishing the embedded test")
        finally:
            deadline.cancel()
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    db = sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)
    try:
        records = db.execute("SELECT vlm_model, vlm_description, vlm_proposed_name FROM files").fetchall()
        if len(records) != 1:
            raise RuntimeError("Expected one generated image")
        model, caption, proposal = records[0]
        if model != "qwen3_vl_4b" or not (caption or "").strip() or proposal:
            raise RuntimeError("Missing caption, wrong model or unexpected rename proposal")
        print(f"Embedded CPU caption saved ({len(caption)} characters), no rename proposal.")
    finally:
        db.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("engine", type=Path)
    parser.add_argument("--models", type=Path, help="Linux model directory. Omit on Windows to check the packaged models.")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="fileid-embedded-") as folder:
        run(args.engine.resolve(strict=True), args.models.resolve(strict=True) if args.models else None,
            Path(folder).resolve())
