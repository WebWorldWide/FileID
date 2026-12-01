#!/usr/bin/env python3
"""Writes pdfium's text for each PDF in a list, in the layout pdfkit_text.swift uses.

usage: pdfium_text.py <list file> <out dir>   (run with a Python that has pypdfium2)
Each <out dir>/<n>.txt starts with "<path>\t<page count>" and then the text, or holds FAIL.
"""
import sys
from pathlib import Path

import pypdfium2 as pdfium

paths = [p for p in Path(sys.argv[1]).read_text().split("\n") if p]
out = Path(sys.argv[2])
opened = 0
for i, path in enumerate(paths):
    try:
        doc = pdfium.PdfDocument(path)
        pages = len(doc)
        text = "\n".join(doc[n].get_textpage().get_text_range() for n in range(pages))
        (out / f"{i}.txt").write_text(f"{path}\t{pages}\n{text}", encoding="utf-8", errors="replace")
        opened += 1
    except Exception:
        (out / f"{i}.txt").write_text("FAIL\n")
print(f"opened {opened}/{len(paths)}")
