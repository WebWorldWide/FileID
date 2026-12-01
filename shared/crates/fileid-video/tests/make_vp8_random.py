#!/usr/bin/env python3
"""Differential-test streams for the VP8 key-frame decoder.

Usage: python3 -I make_vp8_random.py OUTDIR [FILES]

Writes IVF files whose key frames have a controlled header (loop filter type, sharpness, segmentation,
partition count, quantizer deltas, probability updates) followed by random bytes. Every byte string decodes
to some valid symbol sequence in a VP8 bool decoder, so the random tail exercises every mode, token and
context path. ffmpeg's native decoder and libvpx then write reference YUV for each file; frames on which the
two disagree are listed in OUTDIR/disagree.txt and skipped by the Rust test.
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


def first_partition(rng, mb_count):
    e = BoolEncoder()
    e.flag(0)
    e.flag(rng.randrange(2))
    seg = rng.random() < 0.5
    e.flag(seg)
    if seg:
        update_map = rng.randrange(2)
        update_data = rng.randrange(2)
        e.flag(update_map)
        e.flag(update_data)
        if update_data:
            e.flag(rng.randrange(2))
            for _ in range(4):
                e.optional_signed(rng, 7, 0.8)
            for _ in range(4):
                e.optional_signed(rng, 6, 0.8)
        if update_map:
            for _ in range(3):
                if rng.random() < 0.7:
                    e.flag(1)
                    e.literal(rng.randrange(256), 8)
                else:
                    e.flag(0)
    e.flag(rng.randrange(2))
    e.literal(rng.choice([0, 1, 5, 12, 20, 32, 45, 63, rng.randrange(64)]), 6)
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
    e.literal(rng.choice([rng.randrange(128), rng.randrange(40), rng.randrange(100, 128)]), 7)
    for _ in range(5):
        e.optional_signed(rng, 4, 0.3)
    e.flag(rng.randrange(2))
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
    head = e.finish()
    tail = bytes(rng.randrange(256) for _ in range(mb_count * 24))
    return head + tail, 1 << partitions_log2


def frame(rng, w, h):
    mbs = ((w + 15) // 16) * ((h + 15) // 16)
    first, parts = first_partition(rng, mbs)
    sizes = []
    data = b""
    for i in range(parts):
        n = mbs * 400 // parts + 64
        chunk = bytes(rng.randrange(256) for _ in range(n))
        sizes.append(len(chunk))
        data += chunk
    table = b"".join(struct.pack("<I", s)[:3] for s in sizes[:-1])
    tag = 0 | (0 << 1) | (1 << 4) | (len(first) << 5)
    head = struct.pack("<I", tag)[:3] + b"\x9d\x01\x2a" + struct.pack("<HH", w, h)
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
            ["ffmpeg", "-v", "error", "-y", "-c:v", dec, "-i", os.path.join(out, name + ".ivf"), "-an",
             "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", os.path.join(out, f"{name}.{suffix}")],
            capture_output=True, text=True)
        if r.returncode != 0:
            print(name, dec, "ffmpeg failed:", r.stderr.strip()[:200])
    open(os.path.join(out, name + ".size"), "w").write(f"{w},{h}\n")
print("done")
