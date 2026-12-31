"""Offline CPU smoke test for pinned ChatML text candidates. No personal files or model downloads."""
import argparse
import datetime
import json
from pathlib import Path
import platform
import statistics
import subprocess
import time
import uuid

import track

PROBES = (
    ("Which filename is a photo? notes.txt, sky.jpg, budget.csv", "sky.jpg"),
    ("Which is the newest folder? 2023-08, 2021-02, 2024-01", "2024-01"),
    ("Which filename is audio? logo.svg, song.wav, book.pdf", "song.wav"),
    ("Which is largest? sea.jpg (5 MB), car.jpg (7 MB), bird.jpg (2 MB)", "car.jpg"),
    ("Which filename appears twice? a.png, b.png, b.png, c.png", "b.png"),
)


def completion(output):
    return output.removesuffix("\n").strip().removesuffix("[end of text]").strip()


def check_model(path, item):
    if (item["role"] != "text" or item["format"] != "gguf" or item["termsRequired"]
            or item["license"] not in {"MIT", "Apache-2.0"} or len(item["files"]) != 1
            or not item["upstream"].startswith(("Qwen/Qwen3-", "HuggingFaceTB/SmolLM2-"))):
        raise ValueError("Expected an eligible single-file Qwen3 or SmolLM2 text model")
    pin = item["files"][0]
    if pin["role"] != "model":
        raise ValueError("Expected model weights")
    track.verify_file(path, pin)


def measure(binary, path, item):
    check_model(path, item)
    times, correct = [], 0
    for question, expected in PROBES:
        prefix = "<think>\n\n</think>\n\n" if item["upstream"].startswith("Qwen/") else ""
        prompt = ("<|im_start|>user\n" + question + " Return only the exact filename or folder name."
                  "<|im_end|>\n<|im_start|>assistant\n" + prefix)
        command = [str(binary), "-m", str(path), "-ngl", "0", "--device", "none", "--no-op-offload",
                   "--no-conversation", "--no-display-prompt", "--no-warmup", "--simple-io", "--temp", "0",
                   "-t", "4", "-c", "512", "-n", "24", "-p", prompt]
        start = time.monotonic()
        run = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                             encoding="utf-8", errors="replace", timeout=120, check=True)
        times.append(time.monotonic() - start)
        correct += completion(run.stdout) == expected
    return dict(model=item["id"], revision=item["revision"], correct=correct, total=len(PROBES),
                suite="fileid-text-v1", device="CPU", threads=4, runtime="llama.cpp",
                hardware=f"{platform.system()} {platform.machine()}",
                medianSeconds=round(statistics.median(times), 3),
                measuredAt=datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", required=True, type=Path, help="Trusted local llama-completion binary")
    parser.add_argument("--directory", required=True, type=Path, help="Directory holding <catalog-id>.gguf files")
    parser.add_argument("models", nargs="+")
    args = parser.parse_args()
    catalog = json.loads((track.ROOT / "shared/models/catalog.json").read_text(encoding="utf-8"))
    entries = {m["id"]: m for m in catalog["entries"]}
    batch = uuid.uuid4().hex[:10]
    for key in dict.fromkeys(args.models):
        if track.read()["mode"] != "active":
            raise SystemExit("No active test plan")
        if key not in entries:
            raise SystemExit("Unknown catalog ID")
        row = measure(args.runner.resolve(strict=True), args.directory / (key + ".gguf"), entries[key])
        with track.change() as state:
            state.setdefault("textResults", []).append(dict(**row, batch=batch))
            track.log(state, "", "test", f"CPU text test · {key} · {row['correct']}/{row['total']}", "Model lab", batch)
        print(json.dumps(row), flush=True)


if __name__ == "__main__":
    main()
