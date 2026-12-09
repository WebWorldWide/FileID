#!/usr/bin/env python3
"""Writes the hand-built AIFF, CAF, Matroska/WebM and ID3v1 tag fixtures into the corpus directory.

Usage: gen_tag_fixtures.py CORPUS_DIR   (pure Python; reads ffmpeg_no_tags.mp3 and ffmpeg_plain.aac
from CORPUS_DIR for real MPEG and ADTS frames)

Every file is built byte by byte here so its tags, sizes and defects are exact. What each must give
is in expected_added.tsv.
"""
import os
import struct
import sys

out = sys.argv[1]

TITLE = "Sunrise Over Quiet Hills"
ARTIST = "Ada Marlowe"
ALBUM = "Field Recordings, Vol. 2"
ALBUM_ARTIST = "Marlowe & The Hills"
UNI_TITLE = "Café Ünïcode 日本語 \U0001f3b5"
UNI_ARTIST = "Björk Guðmundsdóttir"
UNI_ALBUM = "Всё время"


def read(name):
    with open(os.path.join(out, name), "rb") as f:
        return f.read()


def write(name, data):
    with open(os.path.join(out, name), "wb") as f:
        f.write(data)


# ---- AIFF / AIFC ----------------------------------------------------------------------------------

def iff_chunk(tag, data, declared=None):
    n = len(data) if declared is None else declared
    return tag + struct.pack(">I", n) + data + (b"\0" if len(data) % 2 else b"")


RATE_8000 = bytes.fromhex("400cfa00000000000000")
SAMPLES = bytes(range(64))


def aiff(chunks_before, chunks_after=b"", form=b"AIFF", declared_len=None):
    if form == b"AIFC":
        comm = struct.pack(">hIh", 1, 32, 16) + RATE_8000 + b"NONE" + b"\x0enot compressed\0"
        head = iff_chunk(b"FVER", struct.pack(">I", 0xA2805140))
    else:
        comm = struct.pack(">hIh", 1, 32, 16) + RATE_8000
        head = b""
    body = form + head + chunks_before + iff_chunk(b"COMM", comm)
    body += iff_chunk(b"SSND", struct.pack(">II", 0, 0) + SAMPLES) + chunks_after
    n = len(body) if declared_len is None else declared_len
    return b"FORM" + struct.pack(">I", n) + body


def syncsafe(n):
    return bytes([(n >> 21) & 0x7F, (n >> 14) & 0x7F, (n >> 7) & 0x7F, n & 0x7F])


def id3v23(frames):
    body = b""
    for fid, text in frames:
        payload = b"\x01" + "﻿".encode("utf-16-le") + text.encode("utf-16-le") if not text.isascii() else b"\x00" + text.encode("latin-1")
        body += fid.encode() + struct.pack(">I", len(payload)) + b"\0\0" + payload
    return b"ID3\x03\x00\x00" + syncsafe(len(body)) + body


write("aiff_text_chunks.aiff", aiff(
    iff_chunk(b"NAME", UNI_TITLE.encode())
    + iff_chunk(b"AUTH", UNI_ARTIST.encode("latin-1"))
    + iff_chunk(b"ANNO", b"an annotation")
    + iff_chunk(b"(c) ", b"2026 Somebody")))
write("aiff_empty_fields.aiff", aiff(iff_chunk(b"NAME", b"") + iff_chunk(b"AUTH", b"   ") + iff_chunk(b"AUTH", ARTIST.encode())))
write("aifc_id3_after_ssnd.aifc", aiff(b"", iff_chunk(b"id3 ", id3v23([("TIT2", TITLE), ("TPE1", ARTIST), ("TALB", ALBUM), ("TPE2", ALBUM_ARTIST)])), form=b"AIFC"))
bad_id3 = bytearray(id3v23([("TIT2", "Never Read")]))
bad_id3[6:10] = syncsafe(4000)
write("aiff_bad_id3_chunk.aiff", aiff(iff_chunk(b"NAME", b"Kept Title"), iff_chunk(b"ID3 ", bytes(bad_id3))))
# The trailing chunk declares 1000 bytes (and FORM counts them) but the file ends 12 bytes in.
cut_parts = (iff_chunk(b"NAME", b"Kept Title"), b"ID3 " + struct.pack(">I", 1000) + id3v23([("TIT2", "Cut Off")])[:12])
cut_len = len(aiff(*cut_parts)) - 8
write("aiff_truncated_trailing.aiff", aiff(*cut_parts, declared_len=cut_len - 12 + 1000))
write("aiff_huge_name.aiff", aiff(iff_chunk(b"NAME", b"x", declared=0xFFFFFFF0)))

# ---- CAF ------------------------------------------------------------------------------------------

def caf_chunk(tag, data, declared=None):
    n = len(data) if declared is None else declared
    return tag + struct.pack(">q", n) + data


DESC = caf_chunk(b"desc", struct.pack(">d", 8000.0) + b"lpcm" + struct.pack(">IIIII", 2, 2, 1, 1, 16))
DATA = caf_chunk(b"data", struct.pack(">I", 0) + SAMPLES)


def info(pairs, count=None):
    body = b"".join(k.encode() + b"\0" + v.encode() + b"\0" for k, v in pairs)
    return struct.pack(">I", len(pairs) if count is None else count) + body


def caf(*chunks):
    return b"caff" + struct.pack(">HH", 1, 0) + b"".join(chunks)


write("caf_info_unicode.caf", caf(DESC, caf_chunk(b"info", info([
    ("title", UNI_TITLE), ("artist", UNI_ARTIST), ("album", UNI_ALBUM), ("year", "2026"), ("genre", "Ambient"),
    ("track number", "3"), ("composer", "Someone Else"), ("comments", "a comment")])), DATA))
write("caf_info_empty.caf", caf(DESC, caf_chunk(b"info", info([("title", ""), ("artist", ARTIST), ("album", "   ")])), DATA))
truncated = info([("title", TITLE), ("artist", ARTIST)], count=1000) + b"album\0Field Rec"
write("caf_info_truncated.caf", caf(DESC, caf_chunk(b"info", truncated), DATA))
write("caf_info_after_data.caf", caf(DESC, DATA, caf_chunk(b"info", info([("Title", TITLE)]))))
write("caf_info_cut.caf", caf(DESC, DATA, caf_chunk(b"info", info([("title", TITLE), ("artist", ARTIST), ("album", ALBUM)]), declared=400))[:-12])
write("caf_info_huge_size.caf", caf(DESC, caf_chunk(b"info", info([("title", "Never Read")]), declared=0x7FFF_FFFF_FFFF_FFFF)))

# ---- Matroska / WebM ------------------------------------------------------------------------------

def vsize(n, width=None):
    w = width or next(w for w in range(1, 9) if n < (1 << (7 * w)) - 1)
    return (n | (1 << (7 * w))).to_bytes(w, "big")


def ebml_id(i):
    return i.to_bytes((i.bit_length() + 7) // 8, "big")


def el(i, payload, declared=None, width=None):
    n = len(payload) if declared is None else declared
    return ebml_id(i) + vsize(n, width) + payload


def u(i, v):
    return el(i, v.to_bytes(max(1, (v.bit_length() + 7) // 8), "big"))


def s(i, text):
    return el(i, text.encode())


SEGMENT, SEEK_HEAD, SEEK, SEEK_ID, SEEK_POS = 0x18538067, 0x114D9B74, 0x4DBB, 0x53AB, 0x53AC
INFO, TRACKS, CLUSTER, TAGS = 0x1549A966, 0x1654AE6B, 0x1F43B675, 0x1254C367
TAG, TARGETS, TTV, TT, TRACK_UID, CHAPTER_UID, ATTACH_UID = 0x7373, 0x63C0, 0x68CA, 0x63CA, 0x63C5, 0x63C4, 0x63C6
SIMPLE, NAME, STRING, LANG = 0x67C8, 0x45A3, 0x4487, 0x447A


def ebml_header(doc="matroska"):
    return el(0x1A45DFA3, u(0x4286, 1) + u(0x42F7, 1) + u(0x42F2, 4) + u(0x42F3, 8) + s(0x4282, doc) + u(0x4287, 4) + u(0x4285, 2))


def info_el(title=None):
    return el(INFO, u(0x2AD7B1, 1000000) + (s(0x7BA9, title) if title else b"") + s(0x4D80, "fixture"))


TRACKS_EL = el(TRACKS, el(0xAE, u(0xD7, 1) + u(0x73C5, 1) + u(0x83, 2) + s(0x86, "A_PCM/INT/LIT")
                         + el(0xE1, el(0xB5, struct.pack(">f", 8000.0)) + u(0x9F, 1))))
CLUSTER_EL = el(CLUSTER, u(0xE7, 0) + el(0xA3, b"\x81\x00\x00\x80" + SAMPLES))


def simple(name, value=None, nested=b""):
    return el(SIMPLE, s(NAME, name) + (s(STRING, value) if value is not None else b"") + nested)


def tag(simples, targets=None):
    return el(TAG, (el(TARGETS, targets) if targets is not None else b"") + b"".join(simples))


def mkv(children, doc="matroska", seek=None, segment_declared=None):
    """`seek` lists element ids to index in a leading SeekHead (positions are fixed up)."""
    if seek is not None:
        # Fixed-width positions so the head's size does not depend on them.
        def head(positions):
            return el(SEEK_HEAD, b"".join(el(SEEK, el(SEEK_ID, ebml_id(i)) + el(SEEK_POS, p.to_bytes(4, "big")))
                                          for i, p in positions))
        draft = head([(i, 0) for i in seek])
        at, offsets = len(draft), {}
        for c in children:
            offsets.setdefault(int.from_bytes(c[:4], "big"), at)
            at += len(c)
        positions = [(i, offsets.get(i, 0x0FFFFFFF)) for i in seek]
        children = [head(positions)] + children
    body = b"".join(children)
    return ebml_header(doc) + el(SEGMENT, body, declared=segment_declared, width=8)


write("mkv_targets.mka", mkv([
    info_el(), TRACKS_EL, CLUSTER_EL,
    el(TAGS, tag([simple("TITLE", ALBUM), simple("ARTIST", ALBUM_ARTIST)], u(TTV, 50) + s(TT, "ALBUM"))
       + tag([simple("TITLE", UNI_TITLE), simple("ARTIST", UNI_ARTIST)], u(TTV, 30) + s(TT, "TRACK") + u(TRACK_UID, 1))),
], seek=[INFO, TRACKS, TAGS]))
write("mkv_no_targets.mka", mkv([
    info_el("Segment Title"), TRACKS_EL, CLUSTER_EL,
    el(TAGS, tag([simple("TITLE", "Album Without Targets"),
                  simple("ARTIST", "First Artist", nested=simple("TITLE", "Nested Ignored") + simple("SORT_WITH", "Artist, First")),
                  simple("artist", "Second Artist")])),
]))
write("mkv_empty_values.webm", mkv([
    info_el(), TRACKS_EL,
    el(TAGS, tag([simple("TITLE", ""), simple("ARTIST"), simple("TITLE", "Second Title")], u(TTV, 30))),
    CLUSTER_EL,
], doc="webm"))
write("mkv_scoped_targets.mka", mkv([
    info_el(), TRACKS_EL, CLUSTER_EL,
    el(TAGS, tag([simple("TITLE", "Chapter Title")], u(TTV, 30) + u(CHAPTER_UID, 5))
       + tag([simple("TITLE", "Attachment Title")], u(ATTACH_UID, 9))
       + tag([simple("TITLE", "Collection Title")], u(TTV, 70))
       + tag([simple("TITLE", "Track Title")], u(TTV, 30) + u(CHAPTER_UID, 0))),
], seek=[INFO, TRACKS, TAGS]))
write("mkv_seekhead_bad_pos.mka", mkv([
    info_el("Only Segment Title"), TRACKS_EL, CLUSTER_EL,
], seek=[INFO, TRACKS, TAGS]))
complete = tag([simple("TITLE", "Complete Tag")], u(TTV, 30))
partial = tag([simple("ARTIST", "Cut Artist")], u(TTV, 30))
cut_tags = el(TAGS, complete + partial)
write("mkv_truncated_tags.mka", mkv([info_el(), TRACKS_EL, CLUSTER_EL, cut_tags], seek=[INFO, TRACKS, TAGS])[:-6])
second_tags = el(TAGS, tag([simple("TITLE", TITLE), simple("ARTIST", ARTIST)], u(TTV, 30)))
body = [info_el(), TRACKS_EL, CLUSTER_EL, second_tags]


def two_heads():
    """A second SeekHead at the end of the segment indexes Tags; the leading one only points at it."""
    def head(entries):
        return el(SEEK_HEAD, b"".join(el(SEEK, el(SEEK_ID, ebml_id(i)) + el(SEEK_POS, p.to_bytes(4, "big"))) for i, p in entries))
    lead = head([(INFO, 0), (TRACKS, 0), (SEEK_HEAD, 0)])
    at = len(lead)
    pos = {}
    for c in body:
        pos.setdefault(int.from_bytes(c[:4], "big"), at)
        at += len(c)
    tail = head([(TAGS, pos[TAGS])])
    lead = head([(INFO, pos[INFO]), (TRACKS, pos[TRACKS]), (SEEK_HEAD, at)])
    return ebml_header() + el(SEGMENT, lead + b"".join(body) + tail, width=8)


write("mkv_second_seekhead.mka", two_heads())
write("mkv_huge_tagstring.mka", mkv([
    info_el(), TRACKS_EL, CLUSTER_EL,
    el(TAGS, tag([simple("TITLE", "Before Huge")], u(TTV, 30))
       + el(TAG, el(TARGETS, u(TTV, 30)) + el(SIMPLE, s(NAME, "ARTIST") + el(STRING, b"tiny", declared=1 << 40, width=8)))),
], seek=[INFO, TRACKS, TAGS]))

# ---- ID3v1 ----------------------------------------------------------------------------------------

def mp3_frames():
    raw = read("ffmpeg_no_tags.mp3")
    if raw[:3] == b"ID3":
        size = (raw[6] << 21) | (raw[7] << 14) | (raw[8] << 7) | raw[9]
        raw = raw[10 + size:]
    return raw[:1200]


def v1(title, artist, album, year=b"2026", comment=b"", track=None, genre=255, pad=b"\0"):
    def field(b, n):
        return b[:n].ljust(n, pad)
    if track is None:
        tail = field(comment, 30)
    else:
        tail = field(comment, 28) + b"\0" + bytes([track])
    return b"TAG" + field(title, 30) + field(artist, 30) + field(album, 30) + field(year, 4) + tail + bytes([genre])


frames = mp3_frames()
write("id3v1_1_latin1.mp3", frames + v1("Café del Mar".encode("latin-1"), ARTIST.encode(), b"Field Recordings", comment=b"hi", track=7, genre=12))
# NUL-padded empty title, space-padded artist, empty album.
write("id3v1_empty_title.mp3", frames + b"TAG" + b"\0" * 30 + b"Ada Marlowe".ljust(30, b" ") + b"\0" * 30 + b"2026" + b"\0" * 30 + b"\x0c")
write("id3v2_title_id3v1_rest.mp3", id3v23([("TIT2", "V2 Title")]) + frames + v1(b"V1 Title", b"V1 Artist", b"V1 Album"))
write("adts_id3v1.aac", read("ffmpeg_plain.aac")[:1500] + v1(TITLE.encode(), ARTIST.encode(), b"Field Recordings"))
