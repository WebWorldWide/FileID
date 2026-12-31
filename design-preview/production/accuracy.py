"""Compare pinned vision models on generated images with a local llama-server."""
import argparse
import base64
import datetime
import json
from pathlib import Path
import re
import secrets
import socket
import struct
import subprocess
import time
from http.client import HTTPConnection, HTTPException
import uuid
import zlib

import track

SIDE = 448
COLORS = {"R": ("red", b"\xeb\x12\x12"), "B": ("blue", b"\x12\x32\xed"),
          "G": ("green", b"\x00\xa0\x20"), "Y": ("yellow", b"\xff\xe0\x00")}
DIGITS = ("75557", "26227", "71747", "71717", "55711",
          "74717", "74757", "71111", "75757", "75717")


def png(grid="", number=""):
    rows = [bytearray(b"\xff" * SIDE * 3) for _ in range(SIDE)]

    def block(x, y, width, height, rgb):
        for line in rows[y:y + height]:
            line[3*x:3*(x+width)] = rgb * width

    for i, color in enumerate(grid):
        if color != ".":
            block(32 + i % 4 * 104, 32 + i // 4 * 104, 72, 72, COLORS[color][1])
    for i, digit in enumerate(number):
        for y, bits in enumerate(DIGITS[int(digit)]):
            for x in range(3):
                if int(bits) & (4 >> x):
                    block(44 + 96*i + 24*x, 164 + 24*y, 24, 24, bytes(3))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">2I5B", SIDE, SIDE, 8, 2, 0, 0, 0)
    data = zlib.compress(b"".join(b"\0" + line for line in rows))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", data) + chunk(b"IEND", b"")


def cases():
    grids = ("RBGRBYGRGBYYRBBG", "YYBGRGGBBRBGGGRY", "BRBYRBBGYRYYRGBB", "GBYGRGYYRRBRGYRY")
    for i, grid in enumerate(grids):
        image = png(grid)
        color = "RBGY"[i]
        yield "count", image, f"How many {COLORS[color][0]} squares are there? Answer with one digit.", str(grid.count(color))
        row, col = ((2, 3), (4, 2), (1, 4), (3, 1))[i]
        yield "position", image, (f"Counting from the top left starting at 1, what color is the square "
                                 f"in row {row}, column {col}? Answer with one color word."), COLORS[grid[4*(row-1)+col-1]][0]
        shade = "BYRG"[i]
        yield "json", image, ('Return only a JSON object with one key "count" whose integer value is the '
                             f'number of {COLORS[shade][0]} squares.'), grid.count(shade)
        absent = grid.replace("R", ".") if i % 2 else grid
        yield "presence", png(absent), "Is there at least one red square? Answer only yes or no.", "yes" if "R" in absent else "no"
    for code in ("8062", "3917", "0456", "9125", "6048", "2539", "7803", "1450"):
        yield "ocr", png(number=code), "Transcribe the four digits exactly. Return digits only.", code


def score(answer, expected):
    if not isinstance(answer, str):
        return False
    if isinstance(expected, str):
        return answer.strip().casefold() == expected
    try:
        obj = json.loads(answer, object_pairs_hook=lambda pairs: pairs)
        return obj == [("count", expected)] and type(obj[0][1]) is int
    except ValueError:
        return False


def answer_correct(answer, expected):
    """Allow a final period for words and a single code fence around an otherwise exact object."""
    if not isinstance(answer, str):
        return False
    answer = answer.strip()
    if isinstance(expected, int):
        fenced = re.fullmatch(r"```(?:json)?\s*(\{.*\})\s*```", answer, re.DOTALL | re.IGNORECASE)
        if fenced:
            answer = fenced[1]
    elif expected.isalpha():
        answer = answer.removesuffix(".")
    return score(answer, expected)


def files(root, item):
    pins = item["files"]
    if (item["role"] != "vision" or item["format"] != "gguf" or item["termsRequired"]
            or len(pins) != 2 or {x["role"] for x in pins} != {"model", "projector"}):
        raise ValueError("Expected a single ungated vision GGUF and projector")
    paths = {}
    for pin in pins:
        path = root / ("catalog-" + item["id"]) / ("model.gguf" if pin["role"] == "model" else "mmproj.gguf")
        track.verify_file(path, pin)
        paths[pin["role"]] = str(path)
    return paths


def protocol(extended):
    template = {"enable_thinking": False}
    if extended:
        template["reasoning_effort"] = "none"
    return ("fileid-vision-v3-512" if extended else "fileid-vision-v3",
            {"max_tokens": 512 if extended else 64, "chat_template_kwargs": template})


def measure(args, item, probes):
    suite, settings = protocol(args.extended)
    paths = files(args.directory, item)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    key = secrets.token_hex(32)

    def call(endpoint, payload=None):
        # Never follow redirects or pass the temporary key to a proxy.
        conn = HTTPConnection("127.0.0.1", port, timeout=120 if payload else 2)
        try:
            body = json.dumps(payload).encode() if payload else None
            conn.request("POST" if payload else "GET", "/" + endpoint, body=body,
                         headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"})
            result = conn.getresponse()
            if result.status != 200:
                raise RuntimeError(f"Local server HTTP {result.status}")
            return json.load(result)
        finally:
            conn.close()

    command = [str(args.runner.resolve(strict=True)), "--host", "127.0.0.1", "--port", str(port),
               "--api-key", key, "-m", paths["model"], "--mmproj", paths["projector"],
               "-c", "4096", "-t", "4", "-np", "1", "--no-warmup", "--device", args.device,
               "-ngl", "0" if args.device == "none" else "99"]
    if args.device == "none":
        command += ["--no-mmproj-offload", "--no-op-offload"]
    proc = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    counts = {}
    exact = blank = 0
    try:
        deadline = time.monotonic() + 180
        while proc.poll() is None and time.monotonic() < deadline:
            try:
                if call("health").get("status") == "ok":
                    break
            except (OSError, HTTPException, RuntimeError):
                pass
            time.sleep(.3)
        else:
            raise RuntimeError("Local server failed to start")
        for group, image, prompt, expected in probes:
            if proc.poll() is not None:
                raise RuntimeError("Local server stopped before completing the suite")
            url = "data:image/png;base64," + base64.b64encode(image).decode()
            content = [{"type": "image_url", "image_url": {"url": url}}, {"type": "text", "text": prompt}]
            reply = call("v1/chat/completions", {"messages": [{"role": "user", "content": content}],
                                                "temperature": 0, "seed": 17, "cache_prompt": False, **settings})
            answer = reply["choices"][0]["message"]["content"]
            if args.show_answers:
                print(json.dumps([group, expected, answer]), flush=True)
            group_score = counts.setdefault(group, [0, 0])
            exact += int(score(answer, expected))
            blank += int(not isinstance(answer, str) or not answer.strip())
            group_score[0] += int(answer_correct(answer, expected))
            group_score[1] += 1
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
    return dict(model=item["id"], revision=item["revision"], suite=suite, exact=exact, blank=blank,
                device=args.device, hardware=args.hardware, runtime="llama.cpp", groups=counts,
                correct=sum(x[0] for x in counts.values()), total=len(probes),
                measuredAt=datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", type=Path, required=True)
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--device", required=True, help="Device from --list-devices or none for CPU")
    parser.add_argument("--hardware", required=True, help="Public hardware label for this run")
    parser.add_argument("--extended", action="store_true", help="Run separate 512-token test with minimum reasoning")
    parser.add_argument("--show-answers", action="store_true", help="Print synthetic answers to the console")
    parser.add_argument("models", nargs="+")
    args = parser.parse_args()
    entries = json.loads((track.ROOT / "shared/models/catalog.json").read_text(encoding="utf-8"))["entries"]
    models = {m["id"]: m for m in entries}
    batch = uuid.uuid4().hex[:10]
    probes = list(cases())
    failed = False
    queue = list(dict.fromkeys(args.models))
    if any(key not in models for key in queue):
        raise SystemExit("Unknown catalog ID")
    for index, key in enumerate(queue):
        with track.change() as state:
            if state["mode"] != "active":
                raise SystemExit("No active plan")
            state["accuracyRun"] = dict(batch=batch, device=args.device, total=len(queue), finished=index,
                                        testing=key, at=int(time.time()))
        print("Testing", key, flush=True)
        try:
            row = measure(args, models[key], probes)
        except (OSError, HTTPException, RuntimeError, ValueError, KeyError, IndexError, TypeError) as exc:
            print("Failed", key, str(exc), flush=True)
            failed = True
            with track.change() as state:
                state["accuracyRun"].update(testing=None, finished=index + 1, at=int(time.time()))
                track.log(state, "", "test", f"Vision accuracy ({'512' if args.extended else '64'} tokens) failed · {key} · no score", "Model lab", batch)
            continue
        with track.change() as state:
            state["accuracyRun"].update(testing=None, finished=index + 1, at=int(time.time()))
            state.setdefault("accuracyResults", []).append(dict(**row, batch=batch))
            track.log(state, "", "test", f"Vision accuracy ({'512' if args.extended else '64'} tokens) · {key} · {row['correct']}/{row['total']}", "Model lab", batch)
        print(json.dumps(row), flush=True)
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
