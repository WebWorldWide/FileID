#!/usr/bin/env python3
"""Differential-test streams for the VP8 decoder.

Usage: python3 -I make_vp8_random.py OUTDIR [KEY_STREAMS [INTER_STREAMS]]

Writes rand*.ivf (independent key frames) and inter*.ivf (a key frame followed by inter frames, some hidden,
some key) whose frames have a controlled header (loop filter type, sharpness, segmentation,
partition count, quantizer deltas, probability updates) followed by random bytes. Every byte string decodes
to some valid symbol sequence in a VP8 bool decoder, so the random tail exercises every mode, token and
context path. ffmpeg's native decoder and libvpx then write reference YUV for each file; frames on which the
two disagree are skipped by the Rust tests; an inter stream is compared up to its first such frame.
"""
import os
import random
import re
import struct
import subprocess
import sys

out = sys.argv[1]
count = int(sys.argv[2]) if len(sys.argv) > 2 else 40
os.makedirs(out, exist_ok=True)

here = os.path.dirname(os.path.abspath(__file__))
tables = open(os.path.join(here, "..", "src", "codec", "vp8", "tables.rs")).read()
block = tables[tables.index("COEFF_UPDATE_PROBS") :]
block = block[: block.index("];\n\npub const DEFAULT")] if "pub const DEFAULT" in block else block
UPDATE = [int(x) for x in re.findall(r"\d+", block.split("=", 1)[1])][:1056]
assert len(UPDATE) == 1056


class BoolEncoder:
    def __init__(self):
        self.out = bytearray()
        self.range = 255
        self.bottom = 0
        self.bit_count = 24

    def _carry(self):
        i = len(self.out) - 1
        while i >= 0 and self.out[i] == 255:
            self.out[i] = 0
            i -= 1
        if i >= 0:
            self.out[i] += 1

    def put(self, bit, prob):
        split = 1 + (((self.range - 1) * prob) >> 8)
        if bit:
            self.bottom += split
            self.range -= split
        else:
            self.range = split
        while self.range < 128:
            self.range <<= 1
            if self.bottom & (1 << 31):
                self._carry()
            self.bottom = (self.bottom << 1) & 0xFFFFFFFF
            self.bit_count -= 1
            if self.bit_count == 0:
                self.out.append(self.bottom >> 24)
                self.bottom &= (1 << 24) - 1
                self.bit_count = 8

    def flag(self, bit):
        self.put(bit, 128)

    def literal(self, value, bits):
        for i in range(bits - 1, -1, -1):
            self.flag((value >> i) & 1)

    def optional_signed(self, rng, bits, chance):
        if rng.random() < chance:
            self.flag(1)
            self.literal(rng.randrange(1 << bits), bits)
            self.flag(rng.randrange(2))
        else:
            self.flag(0)

    def finish(self):
        for _ in range(32):
            self.flag(0)
        return bytes(self.out)


previous_frame_segmented = False


def first_partition(rng, mb_count, key=True, safe=False):
    global previous_frame_segmented
    e = BoolEncoder()
    if key:
        e.flag(0)
        e.flag(rng.randrange(2))
    seg = rng.random() < 0.5
    e.flag(seg)
    map_available = previous_frame_segmented
    previous_frame_segmented = seg
    if seg:
        # A map that is not sent is carried over from the previous frame; the decoders only agree on
        # that when the previous frame had one, so a key frame or a first segmented frame sends it.
        update_map = 1 if key or not map_available else rng.randrange(2)
        update_data = rng.randrange(2)
        e.flag(update_map)
        e.flag(update_data)
        if update_data:
            absolute = rng.randrange(2)
            e.flag(absolute)
            for bits, abs_range, delta_range in ((7, (20, 110), (-20, 20)), (6, (10, 50), (-10, 10))):
                for _ in range(4):
                    if safe:
                        value = rng.randint(*(abs_range if absolute else delta_range))
                        e.flag(1)
                        e.literal(abs(value), bits)
                        e.flag(value < 0)
                    else:
                        e.optional_signed(rng, bits, 0.8)
        if update_map:
            for _ in range(3):
                if rng.random() < 0.7:
                    e.flag(1)
                    e.literal(rng.randrange(256), 8)
                else:
                    e.flag(0)
    e.flag(rng.randrange(2))
    e.literal(rng.randint(20, 40) if safe else rng.choice([0, 1, 5, 12, 20, 32, 45, 63, rng.randrange(64)]), 6)
    e.literal(rng.randrange(8), 3)
    adj = rng.random() < 0.5
    e.flag(adj)
    if adj:
        upd = rng.random() < 0.8
        e.flag(upd)
        if upd:
            for _ in range(8):
                e.optional_signed(rng, 6, 0.6)
    partitions_log2 = rng.randrange(4)
    e.literal(partitions_log2, 2)
    e.literal(rng.randint(40, 90) if safe else rng.choice([rng.randrange(128), rng.randrange(40), rng.randrange(100, 128)]), 7)
    for _ in range(5):
        e.optional_signed(rng, 4, 0.3)
    if key:
        e.flag(rng.randrange(2))
    else:
        refresh_golden = rng.random() < 0.15
        refresh_alt = rng.random() < 0.15
        e.flag(refresh_golden)
        e.flag(refresh_alt)
        if not refresh_golden:
            e.literal(rng.choice([0, 0, 0, 1, 2]), 2)
        if not refresh_alt:
            e.literal(rng.choice([0, 0, 0, 1, 2]), 2)
        e.flag(rng.random() < 0.3)
        e.flag(rng.random() < 0.3)
        e.flag(rng.random() < 0.7)
        e.flag(rng.random() < 0.85)
    update_rate = rng.choice([0.0, 0.02, 0.3])
    for p in UPDATE:
        if rng.random() < update_rate:
            e.put(1, p)
            e.literal(rng.randrange(1, 256), 8)
        else:
            e.put(0, p)
    skip = rng.random() < 0.6
    e.flag(skip)
    if skip:
        e.literal(rng.randrange(256), 8)
    if not key:
        e.literal(rng.choice([0, 10, 40, 128, rng.randrange(256)]), 8)
        e.literal(rng.randrange(256), 8)
        e.literal(rng.randrange(256), 8)
        for count in (4, 3):
            update = rng.random() < 0.3
            e.flag(update)
            if update:
                for _ in range(count):
                    e.literal(rng.randrange(256), 8)
        mv_rate = rng.choice([0.0, 0.1, 0.5])
        short_only = rng.random() < 0.7
        for row in MV_UPDATE:
            for i, p in enumerate(row):
                if short_only and i == 0:
                    e.put(1, p)
                    e.literal(rng.randrange(100, 128), 7)
                elif rng.random() < mv_rate:
                    e.put(1, p)
                    e.literal(rng.randrange(128), 7)
                else:
                    e.put(0, p)
    head = e.finish()
    tail = bytes(rng.randrange(256) for _ in range(mb_count * (24 if key else 200)))
    return head + tail, 1 << partitions_log2


MV_UPDATE = [
    [237, 246, 253, 253, 254, 254, 254, 254, 254, 254, 254, 254, 254, 254, 250, 250, 252, 254, 254],
    [231, 243, 245, 253, 254, 254, 254, 254, 254, 254, 254, 254, 254, 254, 251, 251, 254, 254, 254],
]


def frame(rng, w, h, key=True, version=0, show=True, safe=False):
    mbs = ((w + 15) // 16) * ((h + 15) // 16)
    first, parts = first_partition(rng, mbs, key, safe)
    sizes = []
    data = b""
    for i in range(parts):
        n = mbs * (400 if key else 2000) // parts + 64
        chunk = bytes(rng.randrange(256) for _ in range(n))
        sizes.append(len(chunk))
        data += chunk
    table = b"".join(struct.pack("<I", s)[:3] for s in sizes[:-1])
    tag = (0 if key else 1) | (version << 1) | (int(show) << 4) | (len(first) << 5)
    head = struct.pack("<I", tag)[:3]
    if key:
        head += b"\x9d\x01\x2a" + struct.pack("<HH", w, h)
    return head + first + table + data


def ivf(frames, w, h):
    hdr = b"DKIF" + struct.pack("<HH4sHHIII", 0, 32, b"VP80", w, h, 10, 1, len(frames)) + b"\0\0\0\0"
    body = b"".join(struct.pack("<IQ", len(f), i) + f for i, f in enumerate(frames))
    return hdr + body


SIZES = [(16, 16), (48, 32), (64, 48), (33, 17), (100, 60), (176, 144), (17, 65), (130, 70), (1, 1), (7, 9)]
for n in range(count):
    rng = random.Random(1000 + n)
    w, h = SIZES[n % len(SIZES)]
    frames = [frame(rng, w, h) for _ in range(6)]
    name = f"rand{n:03d}"
    open(os.path.join(out, name + ".ivf"), "wb").write(ivf(frames, w, h))
    for dec, suffix in (("vp8", "yuv"), ("libvpx", "libvpx.yuv")):
        r = subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-threads", "1", "-cpuflags", "0", "-c:v", dec, "-i", os.path.join(out, name + ".ivf"), "-an",
             "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", os.path.join(out, f"{name}.{suffix}")],
            capture_output=True, text=True)
        if r.returncode != 0:
            print(name, dec, "ffmpeg failed:", r.stderr.strip()[:200])
    open(os.path.join(out, name + ".size"), "w").write(f"{w},{h}\n")


def inter_stream(rng, w, h, length, safe):
    global previous_frame_segmented
    previous_frame_segmented = False
    version = rng.choice([0, 0, 0, 1, 2, 3])
    frames = [frame(rng, w, h, True, version, True, safe)]
    for _ in range(length - 1):
        if rng.random() < 0.08:
            frames.append(frame(rng, w, h, True, version, True, safe))
        else:
            frames.append(frame(rng, w, h, False, version, rng.random() > 0.1, safe))
    return frames


INTER_COUNT = int(sys.argv[3]) if len(sys.argv) > 3 else 60
for n in range(INTER_COUNT):
    rng = random.Random(5000 + n)
    w, h = SIZES[n % len(SIZES)]
    name = f"inter{n:03d}"
    open(os.path.join(out, name + ".ivf"), "wb").write(ivf(inter_stream(rng, w, h, 8, n % 2 == 1), w, h))
    for dec, suffix in (("vp8", "yuv"), ("libvpx", "libvpx.yuv")):
        r = subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-threads", "1", "-cpuflags", "0", "-c:v", dec, "-i", os.path.join(out, name + ".ivf"), "-an",
             "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", os.path.join(out, f"{name}.{suffix}")],
            capture_output=True, text=True)
        if r.returncode != 0:
            print(name, dec, "ffmpeg failed:", r.stderr.strip()[:200])
    open(os.path.join(out, name + ".size"), "w").write(f"{w},{h}\n")
print("done")
