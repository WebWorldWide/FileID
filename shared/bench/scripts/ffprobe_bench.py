#!/usr/bin/env python3
"""ffprobe header probe and ffmpeg single-frame extraction timings, one JSON line per file: ffprobe_bench.py RUNS FILE..."""
import json, os, statistics, subprocess, sys, time

runs, files = int(sys.argv[1]), sys.argv[2:]
for f in files:
    duration = float(subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", f],
                                    capture_output=True, text=True).stdout.strip() or 0)
    probe, frame = [], []
    for _ in range(runs):
        s = time.perf_counter()
        subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration:stream=width,height", "-of", "json", f],
                       capture_output=True)
        probe.append((time.perf_counter() - s) * 1e3)
        s = time.perf_counter()
        subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{duration * 0.25:.3f}", "-i", f, "-frames:v", "1", "-f", "rawvideo",
                        "-pix_fmt", "rgb24", "-"], capture_output=True)
        frame.append((time.perf_counter() - s) * 1e3)
    print(json.dumps({"impl": "ffprobe", "file": os.path.basename(f), "probe_ms": statistics.median(probe),
                      "keyframe_decode_ms": statistics.median(frame), "runs": runs}))
