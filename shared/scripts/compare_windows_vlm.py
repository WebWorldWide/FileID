"""Local cold-start parity check on ten deterministic synthetic shapes. No model downloads."""
from pathlib import Path
import argparse
import json
import statistics
import struct
import subprocess
import tempfile
import time
import zlib


def chunk(tag, payload):
    return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload))


def draw(root, shape, color):
    width = 224
    pixels = bytearray()
    for y in range(width):
        for x in range(width):
            dx, dy = x - 112, y - 112
            inside = (dx*dx + dy*dy < 70*70) if shape == "circle" else max(abs(dx), abs(dy)) < 65
            pixels.extend(color if inside else (249, 249, 249))
    (root / "image.ppm").write_bytes(b"P6\n224 224\n255\n" + pixels)
    header = struct.pack(">IIBBBBB", width, width, 8, 2, 0, 0, 0)
    rows = b"".join(b"\x00" + pixels[i:i+width*3] for i in range(0, len(pixels), width*3))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    (root / "image.png").write_bytes(png)


def run(args):
    prompt = "What color and shape is on the image? Answer in three words."
    colors = dict(red=(215,20,20), blue=(25,25,225), green=(5,150,5), yellow=(255,225,0), black=(0,0,0))
    times = {"fileid": [], "llama": []}
    hits = dict.fromkeys(times, 0)
    matches = 0
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for i in range(10):
            name = list(colors)[i % 5]
            shape = "circle" if i < 5 else "square"
            draw(root, shape, colors[name])
            weights, projector = args.model / "model.gguf", args.model / "mmproj.gguf"
            commands = {
                "fileid": [args.fileid, "describe", "--model", weights, "--mmproj", projector,
                           "--image", root/"image.ppm", "--vulkan", "--threads", "4", "--prompt", prompt, "--max-tokens", "16"],
                "llama": [args.llama, "-m", weights, "--mmproj", projector, "--image", root/"image.png", "-p", prompt,
                          "-n", "16", "-t", "4", "-ngl", "99", "--device", args.device, "--temp", "0", "-c", "4096"],
            }
            outputs = {}
            for backend in list(commands)[::1 if i % 2 == 0 else -1]:
                start = time.monotonic()
                proc = subprocess.run(commands[backend], capture_output=True, text=True, encoding="utf-8", timeout=180, check=True)
                times[backend].append(time.monotonic() - start)
                raw = proc.stdout
                if backend == "fileid":
                    stats = json.loads(raw)
                    raw = stats["text"]
                    if i == 0:
                        print(json.dumps({k: stats[k] for k in ("text_device", "vision_device")}), flush=True)
                outputs[backend] = raw.split("<|im_start|>")[0].strip()
                words = outputs[backend].lower().strip(".").split()
                hits[backend] += int(name in words and shape in words)
            matches += int(outputs["fileid"] == outputs["llama"])
            print(json.dumps(dict(expected=name+" "+shape, answers=outputs)), flush=True)
    print(json.dumps(dict(exact_after_trimming=matches, correct=hits,
                          median_cold_seconds={k:round(statistics.median(v),3) for k,v in times.items()})))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("fileid", "llama", "model"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--device", required=True, help="llama.cpp device ID from --list-devices")
    run(parser.parse_args())
