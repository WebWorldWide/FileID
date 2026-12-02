#!/usr/bin/env python3
"""Builds the hash and zip tables of BENCH.md from the raw results.

usage: report-w4.py <data dir> <binaries dir>
reads <data dir>/micro.jsonl and sizes.json (baseline, hash-new/old and zip-new/old), with the rules of report.py.
"""
import os, sys

source = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "report.py")).read()
exec(source[: source.index("# hex ---")])

t = Table("hash", "sha2 0.11")
for case, label in (("1mib", "1 MiB in one update"), ("1mib-64k-chunks", "1 MiB in 64 KiB updates"), ("1gib", "1 GiB in 1 MiB updates")):
    t.add(f"{label}, MB/s", med("hash", "new", "mb_s", lambda r: r["case"] == case), med("hash", "old", "mb_s", lambda r: r["case"] == case), "higher", "{:,.0f}")
section("util::sha256 (ring) vs sha2", [t.render()], "hash",
        "Median of 7 process runs of 11 timed batches each (one batch for 1 GiB). The in-house side is `util::sha256`, a wrapper over `ring::digest`; ring is already built for TLS, so the comparison is the wrapper against the crate it replaces.", t, "hash")

t = Table("zip", "zip 9.0.5 (deflate, zlib-rs)")
for key, label, fmt in (
    ("docx_read_ops_s", "docx-like archive (27 entries, 400 KB document.xml): open and read three members, archives/s", "{:,.0f}"),
    ("docx_open_ops_s", "docx-like archive: open only, archives/s", "{:,.0f}"),
    ("list10k_ops_s", "10,000-entry archive: open and list every name, archives/s", "{:,.0f}"),
    ("inflate_whole_mb_s", "128 MiB of XML-like text (7:1), whole entry into memory, MB/s", "{:,.0f}"),
    ("inflate_stream_mb_s", "same, streamed through 64 KiB reads, MB/s", "{:,.0f}"),
    ("text_whole_mb_s", "64 MiB of Rust source text (3:1), whole entry, MB/s", "{:,.0f}"),
    ("text_stream_mb_s", "same, streamed, MB/s", "{:,.0f}"),
    ("noise_whole_mb_s", "32 MiB of random bytes (stored blocks), whole entry, MB/s", "{:,.0f}"),
    ("noise_stream_mb_s", "same, streamed, MB/s", "{:,.0f}"),
):
    t.add(label, med("zip", "new", key), med("zip", "old", key), "higher", fmt)
section("fileid-zip vs zip", [t.render()], "zip",
        "Median of 7 process runs, each the median of 11 timed batches (7 for the large entries). Archives are in memory (`Cursor` over a byte slice); both sides verify CRC-32.", t, "zip")

print("\n".join(sections))
