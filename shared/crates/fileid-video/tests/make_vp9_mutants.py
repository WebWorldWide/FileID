#!/usr/bin/env python3
"""Usage: python3 -I make_vp9_mutants.py OUTDIR FIXTUREDIR

Rewrites the uncompressed header of real key frames (loop filter, quantiser, segmentation, intra-only) and keeps
the compressed header and tile data. Every result is a valid stream, so ffmpeg's native VP9 decoder and libvpx
give the reference YUV for paths that encoders hardly ever produce. Files on which the two disagree or fail are
left out. Output is IVF; each file's .yuv holds one picture per shown frame.
"""
import os
import random
import struct
import subprocess
import sys

out, fixtures = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)

SOURCES = ["allkey.webm", "hiq_noise.webm", "odd.webm", "loq.webm", "midq.webm", "p10.webm", "tiles2.webm"]


class Bits:
    def __init__(self, data):
        self.data, self.pos = data, 0

    def read(self, n):
        value = 0
        for _ in range(n):
            byte = self.data[self.pos >> 3]
            value = value << 1 | (byte >> (7 - (self.pos & 7))) & 1
            self.pos += 1
        return value


class Writer:
    def __init__(self):
        self.bits = []

    def put(self, value, n):
        self.bits.extend((value >> (n - 1 - i)) & 1 for i in range(n))

    def bytes(self):
        bits = self.bits + [0] * (-len(self.bits) % 8)
        return bytes(sum(b << (7 - j) for j, b in enumerate(bits[i : i + 8])) for i in range(0, len(bits), 8))


def parse(frame):
    r = Bits(frame)
    h = {}
    assert r.read(2) == 2
    low, high = r.read(1), r.read(1)
    h["profile"] = low | high << 1
    assert h["profile"] in (0, 2)
    assert r.read(1) == 0 and r.read(1) == 0
    h["show_frame"], h["error_res"] = r.read(1), r.read(1)
    assert r.read(24) == 0x498342
    if h["profile"] == 2:
        h["twelve"] = r.read(1)
        assert h["twelve"] == 0
    h["color_space"] = r.read(3)
    h["color_range"] = r.read(1)
    h["width"], h["height"] = r.read(16), r.read(16)
    h["render"] = r.read(1)
    h["render_size"] = r.read(32) if h["render"] else 0
    if not h["error_res"]:
        h["refresh_ctx"], h["parallel"] = r.read(1), r.read(1)
    h["ctx_idx"] = r.read(2)
    h["level"], h["sharpness"] = r.read(6), r.read(3)
    h["delta_enabled"] = r.read(1)
    h["delta_update"] = 0
    h["ref_deltas"] = [None] * 4
    h["mode_deltas"] = [None] * 2
    if h["delta_enabled"]:
        h["delta_update"] = r.read(1)
        if h["delta_update"]:
            for key, n in (("ref_deltas", 4), ("mode_deltas", 2)):
                for i in range(n):
                    if r.read(1):
                        magnitude = r.read(6)
                        h[key][i] = -magnitude if r.read(1) else magnitude
    h["base_q"] = r.read(8)
    h["q_deltas"] = []
    for _ in range(3):
        if r.read(1):
            magnitude = r.read(4)
            h["q_deltas"].append(-magnitude if r.read(1) else magnitude)
        else:
            h["q_deltas"].append(0)
    h["seg_enabled"] = r.read(1)
    assert h["seg_enabled"] == 0, "source frames must not use segmentation"
    h["tile_bits_pos"] = r.pos
    # Tile and size fields are copied verbatim: everything up to the 16-bit compressed-header size.
    mi_cols = (h["width"] + 1 + 7) // 8
    sb_cols = (mi_cols + 7) // 8
    min_log2 = 0
    while (64 << min_log2) < sb_cols:
        min_log2 += 1
    max_log2 = 1
    while (sb_cols >> max_log2) >= 4:
        max_log2 += 1
    max_log2 -= 1
    tile_bits = []
    log2 = min_log2
    while log2 < max_log2:
        bit = r.read(1)
        tile_bits.append(bit)
        if not bit:
            break
        log2 += 1
    rows = r.read(1)
    tile_bits.append(rows)
    if rows:
        tile_bits.append(r.read(1))
    h["tile_bits"] = tile_bits
    h["compressed_size"] = r.read(16)
    h["header_bytes"] = (r.pos + 7) // 8
    h["payload"] = frame[h["header_bytes"] :]
    return h


def signed(w, value, n):
    w.put(abs(value), n)
    w.put(1 if value < 0 else 0, 1)


def build(h, intra_only=False):
    w = Writer()
    w.put(2, 2)
    w.put(h["profile"] & 1, 1)
    w.put(h["profile"] >> 1, 1)
    w.put(0, 1)
    error_res = 1 if intra_only else h["error_res"]
    if intra_only:
        w.put(1, 1)
        w.put(0, 1)
        w.put(error_res, 1)
        w.put(1, 1)
    else:
        w.put(0, 1)
        w.put(h["show_frame"], 1)
        w.put(error_res, 1)
    w.put(0x498342, 24)
    if h["profile"] == 2:
        w.put(0, 1)
    if not intra_only or h["profile"] > 0:
        w.put(h["color_space"], 3)
        w.put(h["color_range"], 1)
    if intra_only:
        w.put(0xFF, 8)
    w.put(h["width"], 16)
    w.put(h["height"], 16)
    w.put(h["render"], 1)
    if h["render"]:
        w.put(h["render_size"], 32)
    if not error_res:
        w.put(h.get("refresh_ctx", 0), 1)
        w.put(h.get("parallel", 0), 1)
    w.put(0 if intra_only else h["ctx_idx"], 2)
    w.put(h["level"], 6)
    w.put(h["sharpness"], 3)
    w.put(h["delta_enabled"], 1)
    if h["delta_enabled"]:
        w.put(h["delta_update"], 1)
        if h["delta_update"]:
            for key in ("ref_deltas", "mode_deltas"):
                for value in h[key]:
                    w.put(0 if value is None else 1, 1)
                    if value is not None:
                        signed(w, value, 6)
    w.put(h["base_q"], 8)
    for value in h["q_deltas"]:
        w.put(1 if value else 0, 1)
        if value:
            signed(w, value, 4)
    seg = h.get("segmentation")
    if not seg:
        w.put(0, 1)
    else:
        w.put(1, 1)
        w.put(0, 1)
        w.put(1, 1)
        w.put(seg["abs"], 1)
        for segment in range(8):
            for feature, bits in enumerate((8, 6, 2, 0)):
                data = seg["features"].get((segment, feature))
                w.put(0 if data is None else 1, 1)
                if data is not None:
                    w.put(abs(data), bits)
                    if feature < 2:
                        w.put(1 if data < 0 else 0, 1)
    for bit in h["tile_bits"]:
        w.put(bit, 1)
    w.put(h["compressed_size"], 16)
    return w.bytes() + h["payload"]


def ivf(path, frames, width, height):
    with open(path, "wb") as f:
        f.write(b"DKIF" + struct.pack("<HH4sHHIIII", 0, 32, b"VP90", width, height, 10, 1, len(frames), 0))
        for i, frame in enumerate(frames):
            f.write(struct.pack("<IQ", len(frame), i) + frame)


def read_ivf(path):
    data = open(path, "rb").read()
    pos, frames = 32, []
    while pos < len(data):
        size = struct.unpack_from("<I", data, pos)[0]
        frames.append(data[pos + 12 : pos + 12 + size])
        pos += 12 + size
    return frames


def reference(path, decoder, pix_fmt):
    yuv = path + (".yuv" if decoder == "vp9" else ".libvpx.yuv")
    result = subprocess.run(["ffmpeg", "-v", "error", "-y", "-c:v", decoder, "-i", path, "-an", "-fps_mode", "passthrough",
                             "-f", "rawvideo", "-pix_fmt", pix_fmt, yuv], capture_output=True)
    return yuv if result.returncode == 0 and not result.stderr.strip() else None


kept = skipped = 0


def emit(name, frames, h, shown):
    global kept, skipped
    path = os.path.join(out, name)
    ivf(path, frames, h["width"] + 1, h["height"] + 1)
    pix_fmt = "yuv420p10le" if h["profile"] == 2 else "yuv420p"
    a, b = reference(path, "vp9", pix_fmt), reference(path, "libvpx-vp9", pix_fmt)
    if not a or not b or open(a, "rb").read() != open(b, "rb").read() or not os.path.getsize(a):
        skipped += 1
        for stale in (path, path + ".yuv", path + ".libvpx.yuv"):
            if os.path.exists(stale):
                os.remove(stale)
        return
    os.remove(b)
    kept += 1


rng = random.Random(9)
for source in SOURCES:
    ivf_path = os.path.join(out, source + ".src.ivf")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", os.path.join(fixtures, source), "-c", "copy", "-f", "ivf",
                    ivf_path], check=True)
    frame = read_ivf(ivf_path)[0]
    os.remove(ivf_path)
    base = parse(frame)
    tag = source.split(".")[0]

    def variant(label, **changes):
        h = dict(base)
        h.update(changes)
        emit(f"{tag}_{label}.ivf", [build(h)], base, 1)

    for sharp in (1, 2, 4, 5, 7):
        variant(f"sharp{sharp}", sharpness=sharp, level=rng.choice([8, 20, 36, 60]))
    for level in (1, 9, 33, 63):
        variant(f"level{level}", level=level, sharpness=rng.randrange(8))
    variant("nodeltas", delta_enabled=0, level=30)
    variant("deltas", delta_enabled=1, delta_update=1, level=40, ref_deltas=[-20, None, None, None], mode_deltas=[5, None])
    variant("deltas2", delta_enabled=1, delta_update=1, level=50, ref_deltas=[30, 2, -3, 4], mode_deltas=[-1, 6])
    variant("qdeltas", q_deltas=[3, -5, 7])
    variant("qdeltas0", q_deltas=[-7, 0, 15], base_q=max(base["base_q"], 20))
    variant("qlow", base_q=1)
    variant("qhigh", base_q=255, level=40)
    variant("lossless_flip", base_q=0, q_deltas=[0, 0, 0])
    for abs_delta in (0, 1):
        variant(f"seg_lf{abs_delta}", level=30, segmentation={"abs": abs_delta, "features": {(0, 1): 25 if abs_delta else -12}})
        variant(f"seg_q{abs_delta}", segmentation={"abs": abs_delta, "features": {(0, 0): 90 if abs_delta else 25}})
        variant(f"seg_both{abs_delta}", level=20, sharpness=3,
                segmentation={"abs": abs_delta, "features": {(0, 0): 60 if abs_delta else -30, (0, 1): 40 if abs_delta else 20}})
    variant("seg_skip", segmentation={"abs": 0, "features": {(0, 3): 0}})
    variant("seg_ref", segmentation={"abs": 0, "features": {(0, 2): 1}})
    h = dict(base)
    h["show_frame"] = 0
    intra = build(h, intra_only=True)
    marker = 2 << 6 | (h["profile"] & 1) << 5 | (h["profile"] >> 1) << 4 | 1 << 3
    emit(f"{tag}_intraonly.ivf", [intra, bytes([marker])], base, 1)

print(f"kept {kept}, skipped {skipped}", file=sys.stderr)
