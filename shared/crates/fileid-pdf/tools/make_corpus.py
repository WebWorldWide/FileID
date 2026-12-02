#!/usr/bin/env python3
"""Builds the generated PDF corpus for fileid-pdf.

Usage: make_corpus.py OUT_DIR

Writes OUT_DIR/synthetic/*.pdf with a matching .txt of the expected text, and
OUT_DIR/producer/*.pdf made by other PDF writers (Ghostscript, cairo, CUPS/Quartz, poppler)
from the same texts. A .txt containing only "#ENCRYPTED" or "#NOTEXT" marks files whose
expected outcome is a refusal or an empty text layer.
"""
import base64
import os
import random
import shutil
import subprocess
import sys
import zlib

WORDS = """the of and to in is you that it he was for on are as with his they at be this from have or by one had not but
what all were when we there can an your which their said if do will each about how up out them then she many some so
these would other into has more her two like him see time could no make than first been its who now people my made
over did down only way find use may water long little very after words called just where most know document report
invoice meeting budget project summary table quarter customer order total payment account balance review notes""".split()
ACCENTED = ["café", "naïve", "résumé", "Zürich", "señor", "façade", "über", "déjà", "öffentlich"]
GLYPH_NAMES = {"é": "eacute", "ï": "idieresis", "ü": "udieresis", "ñ": "ntilde", "ö": "odieresis",
               "ç": "ccedilla", "à": "agrave"}
HELV = [278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278] + [556] * 10 + \
       [278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
        667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556,
        278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
        260, 334, 584]


def width(font, ch):
    if font == "Courier":
        return 600
    c = ord(ch)
    if 32 <= c < 127:
        return HELV[c - 32] if font == "Helvetica" else int(HELV[c - 32] * 0.9)
    return 556 if font == "Helvetica" else 500


def text_width(font, s, size):
    return sum(width(font, c) for c in s) * size / 1000.0


def make_lines(rng, n_lines, accents, max_words=11):
    lines = []
    for _ in range(n_lines):
        words = []
        for _ in range(rng.randint(min(5, max_words), max_words)):
            r = rng.random()
            if accents and r < 0.12:
                words.append(rng.choice(ACCENTED))
            elif r < 0.18:
                words.append(str(rng.randint(1, 99999)))
            elif r < 0.22:
                words.append(rng.choice(WORDS).capitalize() + ",")
            else:
                words.append(rng.choice(WORDS))
        words[-1] += "."
        lines.append(words)
    return lines


def lit(b):
    out = bytearray(b"(")
    for c in b:
        if c in b"()\\":
            out += b"\\"
            out.append(c)
        elif c == 13:
            out += b"\\r"
        elif c == 10:
            out += b"\\n"
        else:
            out.append(c)
    return bytes(out + b")")


def lzw_encode(data):
    table = {bytes([i]): i for i in range(256)}
    nxt, bits = 258, 9
    out, acc, nacc = bytearray(), 0, 0

    def put(code, width_):
        nonlocal acc, nacc
        acc = (acc << width_) | code
        nacc += width_
        while nacc >= 8:
            out.append((acc >> (nacc - 8)) & 0xFF)
            nacc -= 8
        acc &= (1 << nacc) - 1

    put(256, bits)
    cur = b""
    for byte in data:
        cand = cur + bytes([byte])
        if cand in table:
            cur = cand
            continue
        put(table[cur], bits)
        table[cand] = nxt
        nxt += 1
        bits = 9 if nxt <= 511 else 10 if nxt <= 1023 else 11 if nxt <= 2047 else 12
        if nxt >= 4094:
            put(256, bits)
            table = {bytes([i]): i for i in range(256)}
            nxt, bits = 258, 9
        cur = bytes([byte])
    if cur:
        put(table[cur], bits)
    put(257, bits)
    if nacc:
        out.append((acc << (8 - nacc)) & 0xFF)
    return bytes(out)


def a85(data):
    return base64.a85encode(data, adobe=False) + b"~>"


def rle(data):
    out = bytearray()
    for i in range(0, len(data), 128):
        chunk = data[i:i + 128]
        out.append(len(chunk) - 1)
        out += chunk
    out.append(128)
    return bytes(out)


def png_predict(data, columns):
    out = bytearray()
    prev = bytes(columns)
    for i in range(0, len(data), columns):
        row = data[i:i + columns].ljust(columns, b" ")
        out.append(2)
        out += bytes((row[j] - prev[j]) & 0xFF for j in range(columns))
        prev = row
    return bytes(out)


def encode_stream(data, mode):
    """Returns (dict entries, encoded bytes) for a content/stream payload."""
    if mode == "none":
        return "", data
    if mode == "flate":
        return "/Filter /FlateDecode", zlib.compress(data, 6)
    if mode == "lzw":
        return "/Filter /LZWDecode", lzw_encode(data)
    if mode == "a85":
        return "/Filter /ASCII85Decode", a85(data)
    if mode == "ahx":
        return "/Filter /ASCIIHexDecode", data.hex().encode() + b">"
    if mode == "rl":
        return "/Filter /RunLengthDecode", rle(data)
    if mode == "flate_a85":
        return "/Filter [/ASCII85Decode /FlateDecode]", a85(zlib.compress(data, 9))
    if mode == "flate_png":
        cols = 64
        pred = png_predict(data, cols)
        return f"/Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns {cols} >>", zlib.compress(pred, 6)
    raise ValueError(mode)


class Pdf:
    def __init__(self):
        self.objs = []

    def add(self, body):
        self.objs.append(body if isinstance(body, bytes) else body.encode("latin-1"))
        return len(self.objs)

    def reserve(self):
        return self.add(b"null")

    def set(self, num, body):
        self.objs[num - 1] = body if isinstance(body, bytes) else body.encode("latin-1")

    def stream(self, entries, data):
        head = f"<< {entries} /Length {len(data)} >>\nstream\n".encode("latin-1")
        return self.add(head + data + b"\nendstream")

    def classic(self, root, trailer_extra="", header=b"%PDF-1.4\n"):
        out = bytearray(header)
        offs = []
        for i, body in enumerate(self.objs):
            offs.append(len(out))
            out += f"{i + 1} 0 obj\n".encode() + body + b"\nendobj\n"
        xref = len(out)
        out += f"xref\n0 {len(self.objs) + 1}\n0000000000 65535 f \n".encode()
        for o in offs:
            out += f"{o:010d} 00000 n \n".encode()
        out += f"trailer\n<< /Size {len(self.objs) + 1} /Root {root} 0 R {trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n".encode()
        return bytes(out)

    def compressed(self, root, pack):
        """PDF 1.5 layout: non-stream objects in an object stream, xref stream. `pack` lists object numbers to pack."""
        pack = [n for n in pack if not self.objs[n - 1].rstrip().endswith(b"endstream")]
        out = bytearray(b"%PDF-1.5\n")
        entries = {}
        for i, body in enumerate(self.objs):
            num = i + 1
            if num in pack:
                continue
            entries[num] = (1, len(out), 0)
            out += f"{num} 0 obj\n".encode() + body + b"\nendobj\n"
        header, bodies = b"", b""
        for idx, num in enumerate(pack):
            header += f"{num} {len(bodies)} ".encode()
            bodies += self.objs[num - 1] + b"\n"
            entries[num] = (2, len(self.objs) + 1, idx)
        raw = header + bodies
        data = zlib.compress(raw)
        ostm = len(self.objs) + 1
        entries[ostm] = (1, len(out), 0)
        out += f"{ostm} 0 obj\n<< /Type /ObjStm /N {len(pack)} /First {len(header)} /Filter /FlateDecode /Length {len(data)} >>\nstream\n".encode() + data + b"\nendstream\nendobj\n"
        xnum = ostm + 1
        xoff = len(out)
        entries[xnum] = (1, xoff, 0)
        rows = bytearray(b"\x00\x00\x00\x00\x00\xff\xff")
        for n in range(1, xnum + 1):
            t, a, b = entries.get(n, (0, 0, 0))
            rows += bytes([t]) + a.to_bytes(4, "big") + b.to_bytes(2, "big")
        xdata = zlib.compress(bytes(rows))
        out += f"{xnum} 0 obj\n<< /Type /XRef /Size {xnum + 1} /W [1 4 2] /Root {root} 0 R /Filter /FlateDecode /Length {len(xdata)} >>\nstream\n".encode() + xdata + b"\nendstream\nendobj\n"
        out += f"startxref\n{xoff}\n%%EOF\n".encode()
        return bytes(out)


def to_codes(enc, text):
    if enc == "winansi":
        return text.encode("cp1252")
    return text.encode("mac_roman")


def build_document(rng, spec):
    max_words = 4 if spec["columns"] == 2 else 11
    pages_lines = [make_lines(rng, rng.randint(12 if max_words == 4 else 6, 26), spec["accents"], max_words) for _ in range(spec["pages"])]
    pdf = Pdf()
    cat, tree = pdf.reserve(), pdf.reserve()
    font_name = spec["font"]
    size = 12
    enc = spec["enc"]
    differences = ""
    cid_map = {}
    if enc == "differences":
        chars = sorted({c for ls in pages_lines for ws in ls for w in ws for c in w if ord(c) > 127})
        if any(ch not in GLYPH_NAMES for ch in chars):
            raise ValueError("unmapped accent")
        differences = "128 " + " ".join("/" + GLYPH_NAMES[ch] for ch in chars)
        spec["diff_map"] = {ch: 128 + i for i, ch in enumerate(chars)}
    if enc == "type0":
        chars = sorted({c for ls in pages_lines for ws in ls for w in ws for c in w} | {" "})
        cid_map = {ch: i + 1 for i, ch in enumerate(chars)}
    widths_arr = ""
    if spec["widths"]:
        widths_arr = "/FirstChar 32 /LastChar 255 /Widths [" + " ".join(str(width(font_name, chr(c))) for c in range(32, 256)) + "]"

    def encode(s):
        if enc == "type0":
            return b"".join(cid_map[c].to_bytes(2, "big") for c in s)
        if enc == "differences":
            return bytes(spec["diff_map"].get(c, ord(c) if ord(c) < 128 else 63) for c in s)
        return to_codes(enc, s)

    if enc == "type0":
        cm = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n1 begincodespacerange <0000> <FFFF> endcodespacerange\n"
        items = sorted(cid_map.items(), key=lambda kv: kv[1])
        for i in range(0, len(items), 100):
            part = items[i:i + 100]
            cm += f"{len(part)} beginbfchar\n" + "".join(f"<{cid:04X}> <{ord(ch):04X}>\n" for ch, cid in part) + "endbfchar\n"
        cm += "endcmap end end"
        tou = pdf.stream("", cm.encode())
        w = " ".join(f"{cid} [{width(font_name, ch)}]" for ch, cid in items)
        desc = pdf.add(f"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{font_name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 1000 /W [{w}] >>")
        font = pdf.add(f"<< /Type /Font /Subtype /Type0 /BaseFont /{font_name} /Encoding /Identity-H /DescendantFonts [{desc} 0 R] /ToUnicode {tou} 0 R >>")
    else:
        enc_entry = {"winansi": "/WinAnsiEncoding", "macroman": "/MacRomanEncoding",
                     "differences": f"<< /BaseEncoding /WinAnsiEncoding /Differences [{differences}] >>"}[enc]
        subtype = "TrueType" if spec["truetype"] else "Type1"
        font = pdf.add(f"<< /Type /Font /Subtype /{subtype} /BaseFont /{font_name} /Encoding {enc_entry} {widths_arr} >>")
    resources = f"<< /Font << /F1 {font} 0 R >> >>"
    kids = []
    for lines in pages_lines:
        content = page_content(spec, lines, font_name, size, encode)
        entries, payload = encode_stream(content, spec["filter"])
        if spec["form"]:
            form = pdf.stream(f"/Type /XObject /Subtype /Form /BBox [0 0 612 792] /Resources {resources} {entries}", payload)
            content_ref = pdf.stream("", b"q /Fm0 Do Q")
            page_res = f"<< /XObject << /Fm0 {form} 0 R >> >>"
        elif spec["split_contents"]:
            half = len(content) // 2
            cut = content.rfind(b"\n", 0, half)
            cut = cut if cut > 0 else half
            a = pdf.stream(*encode_stream(content[:cut], spec["filter"]))
            b = pdf.stream(*encode_stream(content[cut:], spec["filter"]))
            content_ref = None
            content_arr = f"[{a} 0 R {b} 0 R]"
            page_res = None
        else:
            content_ref = pdf.stream(entries, payload)
            page_res = None
        parts = [f"/Type /Page /Parent {tree} 0 R"]
        if not spec["inherit"]:
            parts.append("/MediaBox [0 0 612 792]")
            parts.append(f"/Resources {page_res or resources}" if not spec["form"] else f"/Resources {page_res}")
        elif page_res:
            parts.append(f"/Resources {page_res}")
        if spec["rotate"]:
            parts.append(f"/Rotate {spec['rotate']}")
        parts.append(f"/Contents {content_arr if content_ref is None else str(content_ref) + ' 0 R'}")
        kids.append(pdf.add("<< " + " ".join(parts) + " >>"))
    inherit = f"/MediaBox [0 0 612 792] /Resources {resources}" if spec["inherit"] else ""
    if spec["nested"] and len(kids) > 1:
        mid = len(kids) // 2
        left = pdf.add(f"<< /Type /Pages /Parent {tree} 0 R /Kids [{' '.join(f'{k} 0 R' for k in kids[:mid])}] /Count {mid} >>")
        right = pdf.add(f"<< /Type /Pages /Parent {tree} 0 R /Kids [{' '.join(f'{k} 0 R' for k in kids[mid:])}] /Count {len(kids) - mid} >>")
        pdf.set(tree, f"<< /Type /Pages /Kids [{left} 0 R {right} 0 R] /Count {len(kids)} {inherit} >>")
    else:
        pdf.set(tree, f"<< /Type /Pages /Kids [{' '.join(f'{k} 0 R' for k in kids)}] /Count {len(kids)} {inherit} >>")
    pdf.set(cat, f"<< /Type /Catalog /Pages {tree} 0 R >>")
    truth = "\n".join("\n".join(" ".join(ws) for ws in lines) for lines in pages_lines)
    if spec["columns"] == 2:
        truth = "\n".join(two_column_truth(lines) for lines in pages_lines)
    return pdf, cat, truth, pages_lines


def two_column_truth(lines):
    half = (len(lines) + 1) // 2
    return "\n".join(" ".join(ws) for ws in lines[:half] + lines[half:])


def page_content(spec, lines, font, size, encode):
    if spec["columns"] == 2:
        return two_column_content(lines, encode)
    style = spec["show"]
    out = bytearray(b"BT /F1 12 Tf 14 TL 72 740 Td\n")
    for i, ws in enumerate(lines):
        text = " ".join(ws)
        if style == "line":
            out += lit(encode(text)) + b" Tj T*\n"
        elif style == "quote":
            out += lit(encode(text)) + b" '\n"
        elif style == "tm":
            out += f"1 0 0 1 72 {740 - 14 * i} Tm ".encode() + lit(encode(text)) + b" Tj\n"
        elif style == "array":
            pieces = []
            for k, w in enumerate(ws):
                pieces.append(lit(encode(w)))
                if k < len(ws) - 1:
                    pieces.append(b"-250")
            out += b"[" + b" ".join(pieces) + b"] TJ T*\n"
        elif style == "word":
            out += f"1 0 0 1 72 {740 - 14 * i} Tm ".encode()
            for k, w in enumerate(ws):
                out += lit(encode(w)) + b" Tj "
                if k < len(ws) - 1:
                    out += f"{text_width(font, w + ' ', size):.3f} 0 Td ".encode()
            out += b"\n"
    return bytes(out + b"ET")


def two_column_content(lines, encode):
    half = (len(lines) + 1) // 2
    out = bytearray()
    for i in range(half):
        for x0, column in ((60, lines[:half]), (330, lines[half:])):
            if i < len(column):
                text = " ".join(column[i])
                out += f"BT /F1 12 Tf 1 0 0 1 {x0} {740 - i * 16} Tm ".encode() + lit(encode(text)) + b" Tj ET\n"
    return bytes(out)


def damage(data, kind):
    if kind == "cut_tail":
        return data[: len(data) - min(len(data) // 20 + 40, len(data) - 1)]
    if kind == "bad_startxref":
        i = data.rfind(b"startxref")
        return data[: i] + b"startxref\n12345678\n%%EOF\n"
    if kind == "no_xref":
        return data[: data.rfind(b"xref\n0 ")] if b"xref\n0 " in data else data[: data.rfind(b"startxref")]
    if kind == "junk_prefix":
        return b"GARBAGE" * 40 + b"\n" + data
    if kind == "shifted_offsets":
        i = data.rfind(b"xref\n0 ")
        if i < 0:
            return data
        head, tail = data[:i], data[i:]
        lines = tail.split(b"\n")
        fixed = []
        for ln in lines:
            if len(ln) == 18 and ln.endswith(b" n ") or (len(ln) == 19 and ln.endswith(b" n ")):
                off = int(ln[:10]) + 7
                ln = f"{off:010d}".encode() + ln[10:]
            fixed.append(ln)
        return head + b"\n".join(fixed)
    raise ValueError(kind)


def write(path, data):
    with open(path, "wb") as f:
        f.write(data)


def main():
    out = sys.argv[1]
    syn, prod = os.path.join(out, "synthetic"), os.path.join(out, "producer")
    for d in (syn, prod):
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(d)
    rng = random.Random(20261201)
    fonts = ["Helvetica", "Times-Roman", "Courier"]
    encs = ["winansi", "macroman", "differences", "type0"]
    shows = ["line", "quote", "array", "word", "tm"]
    filters = ["none", "flate", "lzw", "a85", "ahx", "rl", "flate_a85", "flate_png"]
    damages = ["cut_tail", "bad_startxref", "no_xref", "junk_prefix", "shifted_offsets"]
    count = 0

    def emit(name, data, truth):
        nonlocal count
        write(os.path.join(syn, name + ".pdf"), data)
        write(os.path.join(syn, name + ".txt"), truth.encode("utf-8"))
        count += 1

    for i in range(120):
        spec = {
            "pages": rng.choice([1, 1, 2, 3, 5, 8]),
            "font": fonts[i % 3],
            "enc": encs[(i // 3) % 4],
            "show": shows[(i // 2) % 5],
            "filter": filters[i % 8],
            "accents": (i % 4) != 0,
            "widths": (i % 5) != 0,
            "truetype": i % 7 == 0,
            "inherit": i % 3 == 0,
            "nested": i % 4 == 1,
            "form": i % 11 == 0,
            "split_contents": i % 13 == 0 and i % 11 != 0,
            "rotate": [0, 0, 0, 90, 180, 270][i % 6] if i % 9 == 0 else 0,
            "columns": 2 if i % 10 == 3 else 1,
        }
        try:
            pdf, cat, truth, _ = build_document(rng, spec)
        except ValueError:
            continue
        layout = i % 4
        if layout == 0 and spec["filter"] == "none" and not spec["form"]:
            data = pdf.compressed(cat, list(range(1, len(pdf.objs) + 1)))
        elif layout == 2:
            data = pdf.compressed(cat, [n for n in range(1, len(pdf.objs) + 1) if n % 2])
        else:
            data = pdf.classic(cat)
        emit(f"doc{i:03d}_{spec['enc']}_{spec['show']}_{spec['filter']}_{spec['font']}", data, truth)
    base_specs = {"pages": 2, "font": "Helvetica", "enc": "winansi", "show": "line", "filter": "flate", "accents": False,
                  "widths": True, "truetype": False, "inherit": False, "nested": False, "form": False,
                  "split_contents": False, "rotate": 0, "columns": 1}
    for j, kind in enumerate(damages * 4):
        spec = dict(base_specs, show=shows[j % 5], enc=["winansi", "type0"][j % 2], pages=1 + j % 3)
        pdf, cat, truth, _ = build_document(rng, spec)
        data = damage(pdf.classic(cat), kind)
        emit(f"damaged{j:02d}_{kind}", data, truth)
    for j in range(3):
        pdf, cat, truth, _ = build_document(rng, dict(base_specs, pages=1))
        data = pdf.classic(cat)
        emit(f"incremental{j}", incremental_update(data, pdf, cat), "UPDATED PAGE TEXT")
    for j in range(3):
        pdf, cat, _, _ = build_document(rng, dict(base_specs))
        enc = pdf.add("<< /Filter /Standard /V 1 /R 2 /O (xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx) /U (yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy) /P -4 >>")
        emit(f"encrypted{j}", pdf.classic(cat, f"/Encrypt {enc} 0 R"), "#ENCRYPTED")
    for j in range(4):
        pdf = Pdf()
        cat, tree = pdf.reserve(), pdf.reserve()
        img = pdf.stream("/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode", zlib.compress(bytes(range(64))))
        content = pdf.stream("", b"q 500 0 0 500 50 100 cm /Im0 Do Q")
        page = pdf.add(f"<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im0 {img} 0 R >> >> /Contents {content} 0 R >>")
        pdf.set(tree, f"<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>")
        pdf.set(cat, f"<< /Type /Catalog /Pages {tree} 0 R >>")
        emit(f"imageonly{j}", pdf.classic(cat), "#NOTEXT")
    print(f"synthetic: {count} files")
    make_producer_files(syn, prod, rng)


def incremental_update(data, pdf, cat):
    """Appends a revision that replaces the first page's content stream."""
    num = max(i + 1 for i, b in enumerate(pdf.objs) if b.rstrip().endswith(b"endstream"))
    new_content = b"BT /F1 12 Tf 72 700 Td (UPDATED PAGE TEXT) Tj ET"
    body = f"{num} 0 obj\n<< /Length {len(new_content)} >>\nstream\n".encode() + new_content + b"\nendstream\nendobj\n"
    prev = int(data[data.rfind(b"startxref") + 10:].split()[0])
    at = len(data)
    xref = at + len(body)
    tail = f"xref\n{num} 1\n{at:010d} 00000 n \ntrailer\n<< /Size {len(pdf.objs) + 1} /Root {cat} 0 R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return data + body + tail


def run(cmd, **kw):
    return subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60, **kw)


def make_producer_files(syn, prod, rng):
    names = sorted(n[:-4] for n in os.listdir(syn) if n.endswith(".txt") and n.startswith("doc"))
    plain = [n for n in names if not open(os.path.join(syn, n + ".txt"), encoding="utf-8").read().startswith("#")]
    made = 0
    kept = set()

    def keep(name, truth):
        """Registers a produced file; `truth` is None when only the poppler comparison is meaningful."""
        nonlocal made
        path = os.path.join(prod, name + ".pdf")
        if os.path.exists(path) and os.path.getsize(path) > 200:
            if truth is not None:
                write(os.path.join(prod, name + ".txt"), truth.encode("utf-8"))
            kept.add(name + ".pdf")
            made += 1

    for n in plain[:30]:
        truth = open(os.path.join(syn, n + ".txt"), encoding="utf-8").read()
        if shutil.which("pdftocairo"):
            run(["pdftocairo", "-pdf", os.path.join(syn, n + ".pdf"), os.path.join(prod, f"cairo_{n}.pdf")])
            keep(f"cairo_{n}", truth)
    for n in plain[30:60]:
        truth = open(os.path.join(syn, n + ".txt"), encoding="utf-8").read()
        for level in ("1.4", "1.7"):
            run(["gs", "-q", "-dNOPAUSE", "-dBATCH", "-sDEVICE=pdfwrite", f"-dCompatibilityLevel={level}",
                 f"-sOutputFile={os.path.join(prod, f'gs{level}_{n}.pdf')}", os.path.join(syn, n + ".pdf")])
            keep(f"gs{level}_{n}", truth)
    for k in range(12):
        lines = make_lines(rng, rng.randint(10, 60), True)
        txt = os.path.join(prod, f"plain{k}.src")
        write(txt, "\n".join(" ".join(ws) for ws in lines).encode("latin-1", "replace"))
        if shutil.which("cupsfilter"):
            r = subprocess.run(["cupsfilter", "-m", "application/pdf", txt], capture_output=True, timeout=60)
            if r.stdout.startswith(b"%PDF"):
                write(os.path.join(prod, f"cups{k}.pdf"), r.stdout)
                keep(f"cups{k}", None)
        ps = "%!PS\n/Times-Roman findfont 12 scalefont setfont\n" + "".join(
            f"72 {740 - 14 * i} moveto ({' '.join(ws).encode('ascii', 'ignore').decode().replace('(', '').replace(')', '')}) show\n" for i, ws in enumerate(lines[:48])
        ) + "showpage\n"
        write(os.path.join(prod, f"ps{k}.ps"), ps.encode())
        ascii_truth = "\n".join(" ".join(ws).encode("ascii", "ignore").decode().replace("(", "").replace(")", "") for ws in lines[:48])
        run(["gs", "-q", "-dNOPAUSE", "-dBATCH", "-sDEVICE=pdfwrite", f"-sOutputFile={os.path.join(prod, f'gsps{k}.pdf')}", os.path.join(prod, f"ps{k}.ps")])
        keep(f"gsps{k}", ascii_truth)
        os.remove(os.path.join(prod, f"ps{k}.ps"))
        os.remove(txt)
    for k in range(6):
        picks = rng.sample(plain, 3)
        if shutil.which("pdfunite"):
            run(["pdfunite"] + [os.path.join(syn, p + ".pdf") for p in picks] + [os.path.join(prod, f"united{k}.pdf")])
            truth = "\n".join(open(os.path.join(syn, p + ".txt"), encoding="utf-8").read() for p in picks)
            keep(f"united{k}", truth)
    for f in os.listdir(prod):
        if f.endswith(".pdf") and f not in kept:
            os.remove(os.path.join(prod, f))
    print(f"producer: {made} files")


if __name__ == "__main__":
    main()
