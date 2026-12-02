#!/usr/bin/env python3
"""Generates the fileid-audio tag corpus: ffmpeg-made containers plus hand-built tag variants.

Usage: gen_corpus.py OUT_DIR   (needs ffmpeg and ffprobe on PATH; no other tools)
"""
import os
import struct
import subprocess
import sys

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
tmp = os.path.join(out, "_tmp")
os.makedirs(tmp, exist_ok=True)

TITLE = "Sunrise Over Quiet Hills"
ARTIST = "Ada Marlowe"
ALBUM = "Field Recordings, Vol. 2"
ALBUM_ARTIST = "Marlowe & The Hills"
UNI_TITLE = "Café Ünïcode 日本語 \U0001f3b5"
UNI_ARTIST = "Björk Guðmundsdóttir"
UNI_ALBUM = "Всё время"


def ff(args, dst):
    cmd = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"] + args + [os.path.join(out, dst)]
    subprocess.run(cmd, check=True)


SINE = ["-f", "lavfi", "-i", "sine=frequency=440:duration=0.4:sample_rate=22050"]
SINE2 = ["-f", "lavfi", "-i", "sine=frequency=440:duration=0.4:sample_rate=44100", "-ac", "2"]


def meta(title=TITLE, artist=ARTIST, album=ALBUM, album_artist=ALBUM_ARTIST):
    args = []
    for k, v in (("title", title), ("artist", artist), ("album", album), ("album_artist", album_artist)):
        if v is not None:
            args += ["-metadata", f"{k}={v}"]
    return args


def read(name):
    with open(os.path.join(out, name), "rb") as f:
        return f.read()


def write(name, data):
    with open(os.path.join(out, name), "wb") as f:
        f.write(data)


ff(SINE + ["-ac", "1", "-c:a", "libmp3lame", "-b:a", "32k", "-map_metadata", "-1", "-write_id3v2", "0", "-write_xing", "0"], "_base_mono.mp3")
ff(SINE2 + ["-c:a", "libmp3lame", "-b:a", "64k", "-map_metadata", "-1", "-write_id3v2", "0"], "_base_stereo.mp3")
ff(SINE + ["-ac", "1", "-c:a", "mp2", "-b:a", "64k", "-map_metadata", "-1", "-write_id3v2", "0"], "_base.mp2")
base_mono = read("_base_mono.mp3")
base_stereo = read("_base_stereo.mp3")
base_mp2 = read("_base.mp2")
for n in ("_base_mono.mp3", "_base_stereo.mp3", "_base.mp2"):
    os.remove(os.path.join(out, n))

# ffmpeg-written ID3 in every version it supports.
for v in (3, 4):
    ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k"] + meta() + ["-id3v2_version", str(v)], f"ffmpeg_id3v2_{v}.mp3")
    ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST) + ["-id3v2_version", str(v)], f"ffmpeg_id3v2_{v}_unicode.mp3")
ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k"] + meta() + ["-id3v2_version", "4", "-write_id3v1", "1"], "ffmpeg_id3v2_4_id3v1.mp3")
ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k", "-id3v2_version", "0", "-write_id3v1", "1"] + meta(), "ffmpeg_id3v1_only.mp3")
ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k"] + meta(None, None, None, None) + ["-id3v2_version", "3"], "ffmpeg_no_tags.mp3")
ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k"] + meta(title="  padded title \t", artist=ARTIST + " ") + ["-id3v2_version", "3"], "ffmpeg_whitespace.mp3")
ff(SINE2 + ["-c:a", "libmp3lame", "-b:a", "128k"] + meta() + ["-id3v2_version", "4"], "ffmpeg_stereo_128k.mp3")
ff(SINE + ["-c:a", "libmp3lame", "-ar", "22050", "-b:a", "24k", "-write_xing", "0"] + meta() + ["-id3v2_version", "4"], "ffmpeg_no_xing.mp3")
ff(SINE + ["-c:a", "mp2", "-b:a", "64k"] + meta() + ["-id3v2_version", "3"], "ffmpeg_id3v2_3.mp2")

# Covers.
ff(["-f", "lavfi", "-i", "color=c=red:s=16x16:d=1", "-frames:v", "1"], "_cover.png")
cover = read("_cover.png")
os.remove(os.path.join(out, "_cover.png"))
cover_path = os.path.join(tmp, "cover.png")
with open(cover_path, "wb") as f:
    f.write(cover)

ff(SINE + ["-i", cover_path, "-map", "0:a", "-map", "1:v", "-c:a", "libmp3lame", "-b:a", "32k", "-c:v", "copy", "-disposition:v", "attached_pic"] + meta() + ["-id3v2_version", "3"], "ffmpeg_id3v2_3_cover.mp3")

# FLAC.
ff(SINE + ["-c:a", "flac"] + meta(), "ffmpeg.flac")
ff(SINE + ["-c:a", "flac"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_unicode.flac")
ff(SINE2 + ["-c:a", "flac"] + meta(), "ffmpeg_stereo.flac")
ff(SINE + ["-i", cover_path, "-map", "0:a", "-map", "1:v", "-c:a", "flac", "-c:v", "copy", "-disposition:v", "attached_pic"] + meta(), "ffmpeg_cover.flac")
ff(SINE + ["-c:a", "flac"] + meta(None, None, None, None), "ffmpeg_no_tags.flac")

# MP4 family.
for name, extra in (
    ("ffmpeg_aac.m4a", ["-c:a", "aac", "-b:a", "48k"]),
    ("ffmpeg_alac.m4a", ["-c:a", "alac"]),
):
    ff(SINE + extra + meta(), name)
ff(SINE + ["-c:a", "aac", "-b:a", "48k"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_aac_unicode.m4a")
ff(SINE + ["-c:a", "aac", "-b:a", "48k", "-movflags", "+faststart"] + meta(), "ffmpeg_aac_faststart.m4a")
ff(SINE + ["-c:a", "aac", "-b:a", "48k", "-movflags", "+frag_keyframe+empty_moov"] + meta(), "ffmpeg_aac_fragmented.m4a")
ff(SINE + ["-i", cover_path, "-map", "0:a", "-map", "1:v", "-c:a", "aac", "-b:a", "48k", "-c:v", "copy", "-disposition:v", "attached_pic"] + meta(), "ffmpeg_aac_cover.m4a")
ff(SINE + ["-f", "lavfi", "-i", "color=c=blue:s=64x64:d=0.4:r=10", "-c:a", "aac", "-b:a", "48k", "-c:v", "mpeg4", "-shortest"] + meta(), "ffmpeg_video.mp4")
ff(SINE + ["-c:a", "aac", "-b:a", "48k"] + meta(None, None, None, None), "ffmpeg_no_tags.m4a")
ff(SINE + ["-c:a", "aac", "-b:a", "48k", "-f", "ipod"] + meta(), "ffmpeg_ipod.m4a")
ff(SINE + ["-c:a", "aac", "-b:a", "48k", "-f", "mov"] + meta(), "ffmpeg_aac.mov")

# Ogg.
ff(SINE + ["-c:a", "vorbis", "-strict", "-2", "-ac", "2"] + meta(), "ffmpeg_vorbis.ogg")
ff(SINE + ["-c:a", "vorbis", "-strict", "-2", "-ac", "2"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_vorbis_unicode.ogg")
ff(SINE + ["-c:a", "libopus", "-b:a", "24k"] + meta(), "ffmpeg_opus.opus")
ff(SINE + ["-c:a", "libopus", "-b:a", "24k"] + meta(), "ffmpeg_opus.ogg")
ff(SINE + ["-c:a", "libopus", "-b:a", "24k"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_opus_unicode.opus")
ff(SINE + ["-c:a", "flac", "-f", "ogg"] + meta(), "ffmpeg_flac.oga")
ff(SINE + ["-c:a", "vorbis", "-strict", "-2", "-ac", "2"] + meta(None, None, None, None), "ffmpeg_no_tags.ogg")

# WAV / AIFF / CAF.
ff(SINE + ["-c:a", "pcm_s16le"] + meta(), "ffmpeg_info.wav")
ff(SINE + ["-c:a", "pcm_s16le"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_info_unicode.wav")
ff(SINE + ["-c:a", "pcm_s16le", "-write_id3v2", "1"] + meta(), "ffmpeg_info_id3.wav")
ff(SINE + ["-c:a", "pcm_f32le"] + meta(), "ffmpeg_float.wav")
ff(SINE + ["-c:a", "pcm_s24le"] + meta(), "ffmpeg_s24.wav")
ff(SINE2 + ["-c:a", "pcm_s16le"] + meta(), "ffmpeg_stereo.wav")
ff(SINE + ["-c:a", "pcm_s16le"] + meta(None, None, None, None), "ffmpeg_no_tags.wav")
ff(SINE + ["-c:a", "pcm_s16be"] + meta(), "ffmpeg_tags.aiff")
ff(SINE + ["-c:a", "pcm_s16be", "-write_id3v2", "1"] + meta(), "ffmpeg_id3.aiff")
ff(SINE + ["-c:a", "pcm_s16be"] + meta(), "ffmpeg.caf")
ff(SINE + ["-c:a", "alac"] + meta(), "ffmpeg_alac.caf")

# Matroska.
ff(SINE + ["-c:a", "libopus", "-b:a", "24k"] + meta(), "ffmpeg_opus.mka")
ff(SINE + ["-c:a", "flac"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_flac_unicode.mka")
ff(SINE + ["-c:a", "libopus", "-b:a", "24k"] + meta(), "ffmpeg_opus.webm")
ff(SINE + ["-c:a", "libmp3lame", "-b:a", "32k"] + meta(), "ffmpeg_mp3.mka")
ff(SINE + ["-c:a", "aac", "-b:a", "48k"] + meta(), "ffmpeg_aac.mka")
ff(SINE + ["-c:a", "libopus", "-b:a", "24k"] + meta(None, None, None, None), "ffmpeg_no_tags.mka")
ff(SINE + ["-f", "lavfi", "-i", "color=c=blue:s=64x64:d=0.4:r=10", "-c:a", "libopus", "-c:v", "mpeg4", "-shortest"] + meta(), "ffmpeg_video.mkv")

# ADTS.
ff(SINE + ["-c:a", "aac", "-b:a", "48k", "-f", "adts"] + meta(), "ffmpeg_plain.aac")
ff(SINE + ["-c:a", "aac", "-b:a", "48k", "-f", "adts", "-write_id3v2", "1"] + meta(), "ffmpeg_id3.aac")
ff(SINE2 + ["-c:a", "aac", "-b:a", "96k", "-f", "adts", "-write_id3v2", "1"] + meta(UNI_TITLE, UNI_ARTIST, UNI_ALBUM, UNI_ARTIST), "ffmpeg_id3_unicode.aac")


# Hand-built ID3v2.
def syncsafe(n):
    return bytes([(n >> 21) & 0x7F, (n >> 14) & 0x7F, (n >> 7) & 0x7F, n & 0x7F])


def enc_text(s, enc):
    if enc == 0:
        return s.encode("latin-1"), b"\0"
    if enc == 1:
        return b"\xff\xfe" + s.encode("utf-16-le"), b"\0\0"
    if enc == "1be":
        return b"\xfe\xff" + s.encode("utf-16-be"), b"\0\0"
    if enc == 2:
        return s.encode("utf-16-be"), b"\0\0"
    if enc == 3:
        return s.encode("utf-8"), b"\0"
    raise ValueError(enc)


def text_body(values, enc, terminate=True, bom_each=True):
    code = {0: 0, 1: 1, "1be": 1, 2: 2, 3: 3}[enc]
    parts = []
    for i, v in enumerate(values):
        data, term = enc_text(v, enc)
        if not bom_each and i > 0 and enc in (1, "1be"):
            data = data[2:]
        parts.append(data)
    sep = enc_text("", enc)[1]
    body = sep.join(parts)
    if terminate:
        body += sep
    return bytes([code]) + body


def frame(version, fid, body, flags=0):
    if version == 2:
        return fid.encode() + len(body).to_bytes(3, "big") + body
    size = len(body).to_bytes(4, "big") if version == 3 else syncsafe(len(body))
    return fid.encode() + size + struct.pack(">H", flags) + body


def tag(version, frames, flags=0, padding=0, ext=None, footer=False):
    body = b"".join(frames)
    if ext is not None:
        body = ext + body
    body += b"\0" * padding
    header = b"ID3" + bytes([version, 0, flags]) + syncsafe(len(body))
    out = header + body
    if footer:
        out += b"3DI" + bytes([version, 0, flags]) + syncsafe(len(body))
    return out


def unsync(data):
    res = bytearray()
    for i, b in enumerate(data):
        res.append(b)
        if b == 0xFF and (i + 1 == len(data) or data[i + 1] == 0 or data[i + 1] & 0xE0 == 0xE0):
            res.append(0)
    return bytes(res)


def put(name, tag_bytes, base=base_mono):
    write(name, tag_bytes + base)


ids = {2: dict(title="TT2", artist="TP1", album="TAL", aartist="TP2"), 3: dict(title="TIT2", artist="TPE1", album="TALB", aartist="TPE2"), 4: dict(title="TIT2", artist="TPE1", album="TALB", aartist="TPE2")}
for v in (2, 3, 4):
    f = ids[v]
    for enc in (0, 1, "1be", 2, 3):
        if v < 4 and enc in (2, 3):
            continue
        txt = (lambda s: s) if enc == 0 else (lambda s: s)
        title = TITLE if enc == 0 else UNI_TITLE
        artist = ARTIST if enc == 0 else UNI_ARTIST
        album = ALBUM if enc == 0 else UNI_ALBUM
        frames = [
            frame(v, f["title"], text_body([title], enc)),
            frame(v, f["artist"], text_body([artist], enc)),
            frame(v, f["album"], text_body([album], enc)),
            frame(v, f["aartist"], text_body([ALBUM_ARTIST], enc)),
        ]
        put(f"id3v2_{v}_enc_{enc}.mp3", tag(v, frames))

    # Latin-1 with high bytes and control characters.
    frames = [
        frame(v, f["title"], b"\0" + "Señor Ångström\x01\x1f\x7f\x80\xff".encode("latin-1")),
        frame(v, f["artist"], b"\0" + b"A\x00B"),
        frame(v, f["album"], b"\0" + b"no terminator"),
    ]
    put(f"id3v2_{v}_latin1_odd.mp3", tag(v, frames))

    # Null-separated multi values, trailing and doubled terminators.
    for enc in (0, 1, 3, 2):
        if v < 4 and enc in (2, 3):
            continue
        frames = [
            frame(v, f["title"], text_body(["First Title", "Second Title", ""], enc)),
            frame(v, f["artist"], text_body(["Artist One", "Artist Two", "Artist Three"], enc)),
            frame(v, f["album"], text_body(["Album One", "Album Two"], enc, bom_each=False)),
            frame(v, f["aartist"], text_body(["", "Only Second"], enc)),
        ]
        put(f"id3v2_{v}_multi_enc_{enc}.mp3", tag(v, frames))

    # Padding, junk frames around the interesting ones.
    junk = [
        frame(v, "TXXX" if v > 2 else "TXX", text_body(["desc", "value"], 0)),
        frame(v, "COMM" if v > 2 else "COM", b"\0eng" + b"short\0long comment"),
        frame(v, "APIC" if v > 2 else "PIC", b"\0" + (b"image/png\0" if v > 2 else b"PNG") + b"\x03" + b"cover\0" + cover),
        frame(v, "TCON" if v > 2 else "TCO", text_body(["Rock"], 0)),
        frame(v, "PRIV", b"owner\0" + bytes(range(40))) if v > 2 else frame(v, "TRK", text_body(["3/12"], 0)),
        frame(v, "WXXX" if v > 2 else "WXX", b"\0desc\0http://example.com/"),
        frame(v, "XXXX" if v > 2 else "XXX", b"unknown frame"),
    ]
    frames = junk[:3] + [frame(v, f["title"], text_body([TITLE], 3 if v == 4 else 0))] + junk[3:] + [frame(v, f["artist"], text_body([ARTIST], 0)), frame(v, f["album"], text_body([ALBUM], 0))]
    put(f"id3v2_{v}_junk_frames.mp3", tag(v, frames, padding=300))
    put(f"id3v2_{v}_junk_frames_stereo.mp3", tag(v, frames, padding=0), base=base_stereo)

    # Empty text frames and a tag with only empty values.
    put(f"id3v2_{v}_empty_values.mp3", tag(v, [frame(v, f["title"], b"\0"), frame(v, f["artist"], text_body([""], 0)), frame(v, f["album"], text_body(["   "], 0))]))

    # Duplicate frames, tags on both fields.
    put(f"id3v2_{v}_duplicates.mp3", tag(v, [frame(v, f["artist"], text_body(["First"], 0)), frame(v, f["aartist"], text_body(["Second"], 0)), frame(v, f["artist"], text_body(["Third"], 0)), frame(v, f["title"], text_body(["T1"], 0)), frame(v, f["title"], text_body(["T2"], 0))]))

# Two leading tags: the first wins.
two = tag(3, [frame(3, "TIT2", text_body(["First Tag Title"], 0))]) + tag(4, [frame(4, "TIT2", text_body(["Second Tag Title"], 3)), frame(4, "TPE1", text_body(["Second Artist"], 3))])
put("id3v2_two_tags.mp3", two)

# Extended headers.
ext3 = struct.pack(">IHI", 6, 0, 0)
put("id3v2_3_ext_header.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "TPE1", text_body([ARTIST], 0))], flags=0x40, ext=ext3))
ext3crc = struct.pack(">IHI", 10, 0x8000, 0) + struct.pack(">I", 0x12345678)
put("id3v2_3_ext_header_crc.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0))], flags=0x40, ext=ext3crc))
ext4 = syncsafe(6) + b"\x01\x00"
put("id3v2_4_ext_header.mp3", tag(4, [frame(4, "TIT2", text_body([TITLE], 3)), frame(4, "TPE1", text_body([ARTIST], 3))], flags=0x40, ext=ext4))
ext4b = syncsafe(12) + b"\x01\x70" + b"\x01\x00" + b"\x05" + syncsafe(0x1234567) + b"\x00" + b"\x01\x40"
put("id3v2_4_ext_header_flags.mp3", tag(4, [frame(4, "TIT2", text_body([TITLE], 3))], flags=0x40, ext=ext4b))
put("id3v2_4_footer.mp3", tag(4, [frame(4, "TIT2", text_body([TITLE], 3))], flags=0x10, footer=True))

# Unsynchronisation.
title_ff = "Café ÿþ test"
frames3 = [frame(3, "TIT2", text_body([title_ff], 0)), frame(3, "TPE1", text_body([UNI_ARTIST], 1)), frame(3, "TALB", text_body([ALBUM], 0))]
body3 = unsync(b"".join(frames3))
put("id3v2_3_unsync_tag.mp3", b"ID3\x03\x00\x80" + syncsafe(len(body3)) + body3)
frames2 = [frame(2, "TT2", text_body([title_ff], 0)), frame(2, "TP1", text_body([UNI_ARTIST], 1))]
body2 = unsync(b"".join(frames2))
put("id3v2_2_unsync_tag.mp3", b"ID3\x02\x00\x80" + syncsafe(len(body2)) + body2)
raw_ff = text_body([UNI_ARTIST], 1)
f4 = frame(4, "TPE1", unsync(raw_ff), flags=0x02) + frame(4, "TIT2", unsync(text_body([title_ff], 3)), flags=0x03)
f4b = frame(4, "TALB", text_body([ALBUM], 3), flags=0x00)
f4c = frame(4, "TIT3", struct.pack(">B", 7) + b"\0")  # grouping id absent: ordinary
put("id3v2_4_unsync_frames.mp3", tag(4, [f4, f4b]))
fgroup = frame(4, "TIT2", b"\x07" + text_body([TITLE], 3), flags=0x40)
put("id3v2_4_group_id_flag.mp3", tag(4, [fgroup, frame(4, "TPE1", text_body([ARTIST], 3))]))
fgroup3 = frame(3, "TIT2", b"\x07" + text_body([TITLE], 0), flags=0x20)
put("id3v2_3_group_id_flag.mp3", tag(3, [fgroup3, frame(3, "TPE1", text_body([ARTIST], 0))]))
fdl = frame(4, "TIT2", syncsafe(40) + text_body([TITLE], 3), flags=0x01)
put("id3v2_4_data_length_flag.mp3", tag(4, [fdl, frame(4, "TPE1", text_body([ARTIST], 3))]))

# Frame IDs in v2.3 / v2.4 that the reader does not know, and ones it treats as text.
put("id3v2_4_other_text_frames.mp3", tag(4, [frame(4, "TDRC", text_body(["2024-05-06"], 3)), frame(4, "TRCK", text_body(["1/10"], 3)), frame(4, "TIT2", text_body([TITLE], 3)), frame(4, "TSOP", text_body(["Marlowe, Ada"], 3)), frame(4, "TPE2", text_body([ALBUM_ARTIST], 3)), frame(4, "GRP1", text_body(["grouping"], 3))]))

# Tag with a bad text encoding byte in an unrelated frame (the whole tag is refused).
put("id3v2_3_bad_encoding_elsewhere.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "TCON", b"\x09Rock")]))
put("id3v2_3_bad_encoding_title.mp3", tag(3, [frame(3, "TIT2", b"\x07" + b"Title")]))
put("id3v2_3_compressed_frame.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "TCON", text_body(["x"], 0), flags=0x0080)]))
put("id3v2_3_flag_bits_set.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0), flags=0x0100)]))
put("id3v2_4_flag_bits_set.mp3", tag(4, [frame(4, "TIT2", text_body([TITLE], 3), flags=0x8000)]))
put("id3v2_3_pcnt_short.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "PCNT", b"\0\0")]))
put("id3v2_3_pcnt_ok.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "PCNT", b"\0\0\0\x05")]))
put("id3v2_3_popm.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "POPM", b"me@example.com\0\xc8\0\0\0\x01")]))
put("id3v2_3_popm_truncated.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "POPM", b"me@example.com")]))
put("id3v2_3_comm_short.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0)), frame(3, "COMM", b"\0en")]))
put("id3v2_3_zero_size_frame.mp3", tag(3, [frame(3, "TIT2", b""), frame(3, "TPE1", text_body([ARTIST], 0))]))
put("id3v2_3_size_overrun.mp3", tag(3, [b"TIT2\x00\x00\x10\x00\x00\x00" + b"\0abc"]))
put("id3v2_empty_tag.mp3", b"ID3\x03\x00\x00" + syncsafe(0))
put("id3v2_only_padding.mp3", b"ID3\x03\x00\x00" + syncsafe(64) + b"\0" * 64)
put("id3v2_unsupported_version.mp3", b"ID3\x05\x00\x00" + syncsafe(0))
put("id3v2_big_junk_after.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0))], padding=70000), base=base_stereo)
put("id3v2_ascii_garbage_prefix.mp3", b"garbage before the tag\x00\x01\x02" + tag(3, [frame(3, "TIT2", text_body([TITLE], 0))]))
put("id3v2_no_audio.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0))]), base=b"")
put("id3v2_text_audio.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0))]), base=b"this is not audio at all, just text padding for the probe " * 20)
put("id3v2_4_utf8_invalid.mp3", tag(4, [frame(4, "TIT2", b"\x03Bad \xff\xfe bytes \xc3\x28 end"), frame(4, "TPE1", text_body([ARTIST], 3))]))
put("id3v2_4_utf16_odd.mp3", tag(4, [frame(4, "TIT2", b"\x01\xff\xfeA\x00B\x00C"), frame(4, "TPE1", b"\x01\xff\xfe\x00\xd8A\x00"), frame(4, "TALB", b"\x02\xd8\x00\xdc\x00\x00\x41")]))
put("id3v2_4_utf16_surrogates.mp3", tag(4, [frame(4, "TIT2", b"\x01\xff\xfe\x3d\xd8\x4e\xdc\x00\x00"), frame(4, "TPE1", b"\x02\xd8\x3d\xdc\x4e\x00\x41\x00\x00"), frame(4, "TALB", b"\x03\xef\xbb\xbfWith BOM")]))
put("id3v2_4_utf16_bom_be_lone.mp3", tag(4, [frame(4, "TIT2", b"\x01\xfe\xff\x00A\x00B\x00\x00\x00C\x00\x00")]))

# A tag followed directly by an MP2 stream and an ADTS stream.
put("id3v2_3_over_mp2.mp3", tag(3, [frame(3, "TIT2", text_body([TITLE], 0))]), base=base_mp2)

# FLAC variants.
fl = read("ffmpeg_no_tags.flac")


def flac_with_blocks(blocks, name, strip=True):
    assert fl[:4] == b"fLaC"
    pos = 4
    blks = []
    while True:
        h = fl[pos]
        n = int.from_bytes(fl[pos + 1:pos + 4], "big")
        blks.append((h & 0x7F, fl[pos + 4:pos + 4 + n]))
        pos += 4 + n
        if h & 0x80:
            break
    audio = fl[pos:]
    info = [b for b in blks if b[0] == 0]
    out_blocks = info + blocks
    body = b"fLaC"
    for i, (t, d) in enumerate(out_blocks):
        last = 0x80 if i == len(out_blocks) - 1 else 0
        body += bytes([last | t]) + len(d).to_bytes(3, "big") + d
    write(name, body + audio)


def vorbis_comment(vendor, comments, raw=False):
    out = struct.pack("<I", len(vendor)) + vendor
    out += struct.pack("<I", len(comments))
    for c in comments:
        b = c if isinstance(c, bytes) else c.encode("utf-8")
        out += struct.pack("<I", len(b)) + b
    return out


def vc(*comments):
    return vorbis_comment(b"fileid test", list(comments))


flac_with_blocks([(4, vc("TITLE=" + TITLE, "ARTIST=" + ARTIST, "ALBUM=" + ALBUM, "ALBUMARTIST=" + ALBUM_ARTIST))], "flac_basic.flac")
flac_with_blocks([(4, vc("title=lower", "Artist=Mixed", "ALBUM ARTIST=Spaced", "album=" + ALBUM))], "flac_key_case.flac")
flac_with_blocks([(4, vc("ARTIST=One", "ARTIST=Two", "ARTIST=Three", "ALBUMARTIST=AA", "TITLE=A=B=C", "TITLE="))], "flac_multi_values.flac")
flac_with_blocks([(4, vc("TITLE=" + UNI_TITLE, "ARTIST=" + UNI_ARTIST, "ALBUM=" + UNI_ALBUM, "NOEQUALS", "=novalue", "ARTIST=\n multi\nline"))], "flac_unicode_odd.flac")
flac_with_blocks([(4, vorbis_comment(b"v", [b"TITLE=bad \xff\xfe utf8", b"ARTIST=" + ARTIST.encode()]))], "flac_invalid_utf8.flac")
flac_with_blocks([(1, b"\0" * 100), (4, vc("TITLE=" + TITLE)), (6, struct.pack(">II", 3, 9) + b"image/png" + struct.pack(">I", 5) + b"front" + struct.pack(">IIIII", 16, 16, 24, 0, len(cover)) + cover), (4, vc("ARTIST=" + ARTIST))], "flac_two_comment_blocks_picture.flac")
flac_with_blocks([(6, struct.pack(">II", 3, 9) + b"image/png" + struct.pack(">I", 0) + struct.pack(">IIIII", 16, 16, 24, 0, len(cover)) + cover), (4, vc("TITLE=" + TITLE))], "flac_picture_first.flac")
flac_with_blocks([(4, vc("TITLE=" + TITLE)), (4, vc("TITLE=Second block"))], "flac_two_comment_blocks.flac")
flac_with_blocks([(4, vc("TITLE=" + TITLE)), (3, b"\0" * 36), (3, b"\0" * 18)], "flac_two_seektables.flac")
flac_with_blocks([(4, vc("TITLE=" + TITLE)), (2, b"abcd"), (2, b"abc")], "flac_short_application.flac")
flac_with_blocks([(4, vc("TITLE=" + TITLE)), (2, b"abcdpayload"), (99, b"unknown block")], "flac_application_unknown.flac")
flac_with_blocks([(4, struct.pack("<I", 100) + b"short")], "flac_comment_truncated.flac")
flac_with_blocks([(4, vorbis_comment(b"v", ["TITLE=" + TITLE] * 3))], "flac_comment_repeated.flac")
flac_with_blocks([(4, vc("METADATA_BLOCK_PICTURE=Zm9v", "TITLE=" + TITLE))], "flac_picture_comment.flac")
with open(os.path.join(out, "ffmpeg_no_tags.flac"), "rb") as f:
    pass
write("flac_id3_prefix.flac", tag(3, [frame(3, "TIT2", text_body(["Prefix Title"], 0)), frame(3, "TPE1", text_body(["Prefix Artist"], 0))]) + read("ffmpeg.flac"))
write("flac_no_frames.flac", read("ffmpeg.flac")[: len(read("ffmpeg.flac")) - 0][:0] + b"fLaC" + b"\x80" + (34).to_bytes(3, "big") + read("ffmpeg_no_tags.flac")[8:42])
write("flac_truncated.flac", read("ffmpeg.flac")[:120])

# Truncations of container files.
for name in ("ffmpeg_id3v2_3.mp3", "ffmpeg.flac", "ffmpeg_aac.m4a", "ffmpeg_vorbis.ogg", "ffmpeg_opus.opus", "ffmpeg_info.wav", "ffmpeg_tags.aiff", "ffmpeg_opus.mka", "ffmpeg_id3.aac", "ffmpeg.caf"):
    data = read(name)
    stem, ext = os.path.splitext(name)
    for frac in (0.9, 0.5, 0.2):
        write(f"trunc_{stem}_{int(frac * 100)}{ext}", data[: int(len(data) * frac)])

# Ogg variations built from ffmpeg's pages.
def ogg_pages(data):
    pages = []
    pos = 0
    while pos < len(data):
        assert data[pos:pos + 4] == b"OggS"
        nseg = data[pos + 26]
        segs = data[pos + 27:pos + 27 + nseg]
        body = sum(segs)
        end = pos + 27 + nseg + body
        pages.append(data[pos:end])
        pos = end
    return pages


def ogg_crc(page):
    crc = 0
    table = []
    for i in range(256):
        r = i << 24
        for _ in range(8):
            r = ((r << 1) ^ 0x04C11DB7) & 0xFFFFFFFF if r & 0x80000000 else (r << 1) & 0xFFFFFFFF
        table.append(r)
    p = bytearray(page)
    p[22:26] = b"\0\0\0\0"
    for b in p:
        crc = ((crc << 8) & 0xFFFFFFFF) ^ table[((crc >> 24) ^ b) & 0xFF]
    return crc


def fix_crc(page):
    p = bytearray(page)
    p[22:26] = struct.pack("<I", ogg_crc(bytes(p)))
    return bytes(p)


def ogg_with_junk_page(data):
    pages = ogg_pages(data)
    return b"".join(pages[:1]) + b"junk between pages OggS" + b"".join(pages[1:])


write("ogg_junk_between_pages.ogg", ogg_with_junk_page(read("ffmpeg_vorbis.ogg")))
pages = ogg_pages(read("ffmpeg_vorbis.ogg"))
bad = bytearray(pages[1])
bad[-1] ^= 0xFF
write("ogg_bad_crc_header_page.ogg", pages[0] + bytes(bad) + b"".join(pages[2:]))
write("ogg_bad_crc_last_page.ogg", b"".join(pages[:-1]) + bytes(bytearray(pages[-1][:-1]) + bytes([pages[-1][-1] ^ 1])))
write("ogg_id3_prefix.ogg", tag(3, [frame(3, "TIT2", text_body(["Prefix Title"], 0))]) + read("ffmpeg_vorbis.ogg"))
write("ogg_chained.ogg", read("ffmpeg_vorbis.ogg") + read("ffmpeg_opus.ogg"))
write("ogg_vorbis_then_junk.ogg", read("ffmpeg_vorbis.ogg") + b"\0" * 50)


def vorbis_rebuilt(comments, split):
    # Rebuilds a vorbis stream with a custom comment packet (optionally split over pages).
    data = read("ffmpeg_vorbis.ogg")
    pgs = ogg_pages(data)
    # packet lacing: gather packets from first three pages
    packets = []
    cur = b""
    meta_pages = []
    for pg in pgs[:3]:
        nseg = pg[26]
        segs = pg[27:27 + nseg]
        body = pg[27 + nseg:]
        off = 0
        for s in segs:
            cur += body[off:off + s]
            off += s
            if s < 255:
                packets.append(cur)
                cur = b""
    ident, comment, setup = packets[0], packets[1], packets[2]
    new_comment = b"\x03vorbis" + comments + b"\x01"
    serial = struct.unpack("<I", pgs[0][14:18])[0]

    def lace(packet):
        n = len(packet)
        segs = [255] * (n // 255) + [n % 255]
        return segs

    def page(seq, flags, absgp, segs, body):
        h = b"OggS\0" + bytes([flags]) + struct.pack("<QIII", absgp, serial, seq, 0) + bytes([len(segs)]) + bytes(segs)
        return fix_crc(h + body)

    out = [pgs[0]]
    segs = lace(new_comment)
    if split:
        half = max(1, len(segs) // 2)
        b1 = new_comment[: sum(segs[:half])]
        b2 = new_comment[sum(segs[:half]):]
        out.append(page(1, 0, 0, segs[:half], b1))
        out.append(page(2, 1, 0, segs[half:], b2))
        seq = 3
    else:
        out.append(page(1, 0, 0, segs, new_comment))
        seq = 2
    out.append(page(seq, 0, 0, lace(setup), setup))
    seq += 1
    rest = pgs[3:]
    for pg in rest:
        p = bytearray(pg)
        p[18:22] = struct.pack("<I", seq)
        seq += 1
        out.append(fix_crc(bytes(p)))
    return b"".join(out)


write("ogg_vorbis_custom_comments.ogg", vorbis_rebuilt(vc("TITLE=" + TITLE, "ARTIST=A1", "artist=A2", "ALBUMARTIST=AA", "ALBUM=" + ALBUM)[len(b""):], False))
big = vc("TITLE=" + TITLE, "ARTIST=" + ARTIST, "DESCRIPTION=" + "x" * 70000, "ALBUM=" + ALBUM)
write("ogg_vorbis_comment_split_pages.ogg", vorbis_rebuilt(big, True))
write("ogg_vorbis_comment_truncated.ogg", vorbis_rebuilt(struct.pack("<I", 200) + b"short", False))

# WAV / RIFF variants.
wav = read("ffmpeg_no_tags.wav")


def riff_chunk(tag4, data):
    out = tag4 + struct.pack("<I", len(data)) + data
    if len(data) % 2:
        out += b"\0"
    return out


def wav_with(chunks_before, name, after=b""):
    assert wav[:4] == b"RIFF"
    body = wav[12:]
    # split fmt and data
    fmt_end = 8 + struct.unpack("<I", body[4:8])[0]
    fmt = body[:fmt_end]
    rest = body[fmt_end:]
    # drop LIST chunk ffmpeg wrote, keep data
    i = rest.find(b"data")
    data = rest[i:]
    inner = b"WAVE" + fmt + b"".join(chunks_before) + data + after
    write(name, b"RIFF" + struct.pack("<I", len(inner)) + inner)


def info_list(items):
    body = b"INFO" + b"".join(riff_chunk(k, v) for k, v in items)
    return riff_chunk(b"LIST", body)


wav_with([info_list([(b"INAM", TITLE.encode() + b"\0"), (b"IART", ARTIST.encode() + b"\0"), (b"IPRD", ALBUM.encode() + b"\0")])], "wav_info_basic.wav")
wav_with([info_list([(b"inam", b"lower"), (b"Titl", b"mixed title"), (b"IART", b"x"), (b"iart", b"y")])], "wav_info_case.wav")
wav_with([info_list([(b"INAM", UNI_TITLE.encode("utf-8")), (b"IART", UNI_ARTIST.encode("latin-1", "replace")), (b"IPRD", b"odd length")])], "wav_info_odd_encodings.wav")
wav_with([info_list([(b"INAM", b"First")]), info_list([(b"INAM", b"Second"), (b"IART", b"Second Artist")])], "wav_two_info_lists.wav")
wav_with([riff_chunk(b"LIST", b"adtl" + riff_chunk(b"labl", b"\0\0\0\0xx")), info_list([(b"INAM", TITLE.encode())])], "wav_other_list_first.wav")
wav_with([riff_chunk(b"JUNK", b"j" * 33), info_list([(b"INAM", TITLE.encode())]), riff_chunk(b"id3 ", tag(3, [frame(3, "TIT2", text_body(["WAV ID3 Title"], 0))]))], "wav_junk_and_id3.wav")
wav_with([riff_chunk(b"fact", struct.pack("<I", 100)), info_list([(b"INAM", TITLE.encode())])], "wav_fact.wav")
wav_with([riff_chunk(b"fact", struct.pack("<II", 100, 5)), info_list([(b"INAM", TITLE.encode())])], "wav_fact_bad_len.wav")
wav_with([info_list([(b"INAM", TITLE.encode())])], "wav_info_after.wav", after=info_list([(b"IART", b"after data")]))
write("wav_id3_prefix.wav", tag(3, [frame(3, "TIT2", text_body(["Prefix"], 0))]) + read("ffmpeg_info.wav"))
write("wav_zero_sample_rate.wav", read("ffmpeg_info.wav")[:24] + b"\0\0\0\0" + read("ffmpeg_info.wav")[28:])

# AIFF with prefix.
write("aiff_id3_prefix.aiff", tag(3, [frame(3, "TIT2", text_body(["Prefix"], 0))]) + read("ffmpeg_tags.aiff"))

# MP4 variants.
def atom(kind, payload):
    return struct.pack(">I", 8 + len(payload)) + kind + payload


def full_atom(kind, payload, version=0, flags=0):
    return atom(kind, struct.pack(">B", version) + flags.to_bytes(3, "big") + payload)


def data_atom(dtype, payload, version=0):
    return full_atom(b"data", b"\0\0\0\0" + payload, version=version, flags=dtype)


def item(kind, *datas):
    return atom(kind, b"".join(datas))


def freeform(mean, name, *datas):
    return atom(b"----", full_atom(b"mean", mean.encode()) + full_atom(b"name", name.encode()) + b"".join(datas))


def meta_atom(items, with_ilst=True):
    hdlr = full_atom(b"hdlr", b"\0\0\0\0mdir" + b"appl" + b"\0" * 9)
    return full_atom(b"meta", hdlr + (atom(b"ilst", b"".join(items)) if with_ilst else b""))


def top_atoms(data):
    pos = 0
    out = []
    while pos < len(data):
        n = struct.unpack(">I", data[pos:pos + 4])[0]
        out.append((data[pos + 4:pos + 8], data[pos:pos + n]))
        pos += n
    return out


def mp4_with(base_name, name, moov_extra=b"", top_before_moov=b"", strip_udta=True):
    data = read(base_name)
    pieces = []
    for kind, raw in top_atoms(data):
        if kind == b"moov":
            inner = raw[8:]
            kept = b""
            for k, r in top_atoms(inner):
                if k == b"udta" and strip_udta:
                    continue
                kept += r
            new = atom(b"moov", kept + moov_extra)
            pieces.append(top_before_moov + new)
        else:
            pieces.append(raw)
    write(name, b"".join(pieces))


def udta(*metas):
    return atom(b"udta", b"".join(metas))


NAM = b"\xa9nam"
ART = b"\xa9ART"
ALB = b"\xa9alb"
utf16_title = b"\xfe\xff" + "Caf\u00e9 \u65e5\u672c".encode("utf-16-be")
sjis_title = "\u30c6\u30b9\u30c8 Test \uff71".encode("shift_jis")
base = "ffmpeg_no_tags.m4a"
mp4_with(base, "mp4_utf8_basic.m4a", udta(meta_atom([item(NAM, data_atom(1, TITLE.encode())), item(ART, data_atom(1, ARTIST.encode())), item(b"aART", data_atom(1, ALBUM_ARTIST.encode())), item(ALB, data_atom(1, ALBUM.encode()))])))
mp4_with(base, "mp4_data_types_text.m4a", udta(meta_atom([item(NAM, data_atom(2, utf16_title)), item(ART, data_atom(3, sjis_title)), item(ALB, data_atom(0, b"No Type Album\0junk")), item(b"aART", data_atom(4, b"Sort Typed"))])))
mp4_with(base, "mp4_data_types_utf16_odd.m4a", udta(meta_atom([item(NAM, data_atom(2, b"\xff\xfeA\0B\0C")), item(ART, data_atom(5, b"\x00A\xd8\x00")), item(ALB, data_atom(3, b"\xef\xbb\xbfBOM in sjis")), item(b"aART", data_atom(3, b"\xff\xfeZ\0"))])))
mp4_with(base, "mp4_data_types_numeric.m4a", udta(meta_atom([item(NAM, data_atom(21, b"\xff\xfe")), item(ART, data_atom(22, b"\x00\x2a")), item(ALB, data_atom(77, b"\x00\x00\x01\x00")), item(b"aART", data_atom(75, b"\x07"))])))
mp4_with(base, "mp4_data_types_numeric_more.m4a", udta(meta_atom([item(NAM, data_atom(65, b"\xf0")), item(ART, data_atom(66, b"\x80\x00")), item(ALB, data_atom(74, b"\xff" * 8)), item(b"aART", data_atom(78, b"\x00\x00\x00\x01\x00\x00\x00\x00"))])))
mp4_with(base, "mp4_data_types_ignored.m4a", udta(meta_atom([item(NAM, data_atom(23, b"\x40\x49\x0f\xdb")), item(ART, data_atom(13, b"jpeg-ish")), item(ALB, data_atom(76, b"\x00")), item(b"aART", data_atom(1, b"Kept"))])))
mp4_with(base, "mp4_multiple_values.m4a", udta(meta_atom([item(ART, data_atom(1, b"First"), data_atom(1, b"Second"), data_atom(2, b"\x00T\x00h\x00i\x00r\x00d")), item(NAM, data_atom(1, b"T1")), item(NAM, data_atom(1, b"T2"))])))
mp4_with(base, "mp4_freeform_artists.m4a", udta(meta_atom([freeform("com.apple.iTunes", "ARTISTS", data_atom(1, b"One;Two"), data_atom(1, b"Three")), freeform("com.apple.iTunes", "artists", data_atom(1, b"wrong case")), freeform("com.apple.iTunes", "ALBUMARTIST", data_atom(1, b"ignored")), item(ART, data_atom(1, b"Main"))])))
mp4_with(base, "mp4_lowercase_art_ignored.m4a", udta(meta_atom([item(b"\xa9art", data_atom(1, b"lowercase ignored")), item(ART, data_atom(1, b"Upper"))])))
mp4_with(base, "mp4_two_metas_last_wins.m4a", udta(meta_atom([item(NAM, data_atom(1, b"First meta"))]), meta_atom([item(NAM, data_atom(1, b"Second meta"))])))
mp4_with(base, "mp4_meta_without_ilst_last.m4a", udta(meta_atom([item(NAM, data_atom(1, b"First meta"))]), meta_atom([], with_ilst=False)))
mp4_with(base, "mp4_two_ilst_last_wins.m4a", udta(full_atom(b"meta", full_atom(b"hdlr", b"\0" * 21) + atom(b"ilst", item(NAM, data_atom(1, b"First ilst"))) + atom(b"ilst", item(NAM, data_atom(1, b"Second ilst"))))))
mp4_with(base, "mp4_two_udta_last_wins.m4a", udta(meta_atom([item(NAM, data_atom(1, b"First udta"))])) + udta(meta_atom([item(NAM, data_atom(1, b"Second udta"))])))
mp4_with(base, "mp4_top_level_meta_first.m4a", udta(meta_atom([item(NAM, data_atom(1, b"Moov meta"))])), top_before_moov=meta_atom([item(NAM, data_atom(1, b"Top meta"))]))
mp4_with(base, "mp4_top_level_meta_empty_first.m4a", udta(meta_atom([item(NAM, data_atom(1, b"Moov meta"))])), top_before_moov=meta_atom([item(b"trkn", data_atom(0, b"\0" * 8))]))
mp4_with(base, "mp4_data_version_nonzero.m4a", udta(meta_atom([item(NAM, data_atom(1, b"Bad version", version=1))])))
mp4_with(base, "mp4_genre_short.m4a", udta(meta_atom([item(NAM, data_atom(1, TITLE.encode())), item(b"gnre", data_atom(0, b"\x01"))])))
mp4_with(base, "mp4_genre_ok.m4a", udta(meta_atom([item(NAM, data_atom(1, TITLE.encode())), item(b"gnre", data_atom(0, b"\x00\x05"))])))
mp4_with(base, "mp4_unknown_items.m4a", udta(meta_atom([item(b"zzzz", data_atom(1, b"x")), item(b"covr", data_atom(14, cover), data_atom(13, b"jpg")), item(b"trkn", data_atom(0, b"\0\0\0\x03\0\x0c\0\0")), item(b"tmpo", data_atom(21, b"\x00\x78")), item(NAM, data_atom(1, b"After unknowns"))])))
mp4_with(base, "mp4_data_extra_children.m4a", udta(meta_atom([atom(NAM, atom(b"junk", b"abc") + data_atom(1, b"With junk sibling") + full_atom(b"name", b"x"))])))
mp4_with(base, "mp4_no_udta.m4a", b"")
mp4_with(base, "mp4_empty_ilst.m4a", udta(meta_atom([])))
mp4_with(base, "mp4_atom_size_zero_ilst_item.m4a", udta(meta_atom([item(NAM, data_atom(1, b"before")), b"\x00\x00\x00\x00zzzz"])))

m4a = read("ffmpeg_aac.m4a")
write("mp4_id3_prefix.m4a", tag(3, [frame(3, "TIT2", text_body(["Prefix"], 0))]) + m4a)
write("mp4_trailing_junk.m4a", m4a + b"\0" * 100)
write("mp4_free_atom_prefix.m4a", m4a[:4] + m4a[4:])

# ADTS with and without ID3 title.
aac = read("ffmpeg_plain.aac")
write("adts_with_v24_tag.aac", tag(4, [frame(4, "TIT2", text_body([TITLE], 3)), frame(4, "TPE1", text_body([ARTIST], 3))]) + aac)
write("adts_two_tags.aac", tag(3, [frame(3, "TIT2", text_body(["Tag One"], 0))]) + tag(3, [frame(3, "TPE1", text_body(["Tag Two"], 0))]) + aac)

# Not audio.
write("not_audio.txt", b"just some text\n" * 50)
write("empty.bin", b"")
write("one_byte.bin", b"\xff")
write("sync_only.mp3", b"\xff\xfb\x90\x00")
write("random_looking.bin", bytes((i * 131 + 17) % 256 for i in range(4000)))

# Clean up.
for name in os.listdir(tmp):
    os.remove(os.path.join(tmp, name))
os.rmdir(tmp)
print(len(os.listdir(out)), "files")
