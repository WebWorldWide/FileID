#!/usr/bin/env python3
"""Medians across runs of the records run-rest.py wrote, one line per (tag, side, case, format).

usage: report-rest.py <results.jsonl>
"""
import collections, json, statistics, sys

METRICS = ("ns_per_op", "ns_per_file", "dump_ns_per_file", "files_per_s", "us_per_file", "heap_peak_max",
           "heap_peak_mean", "peak_rss_bytes", "peak_rss_before", "seconds", "wall_seconds")
groups = collections.defaultdict(list)
for line in open(sys.argv[1]):
    record = json.loads(line)
    key = (record["tag"], record.get("side", ""), record.get("case", ""), record.get("format", ""))
    groups[key].append(record)

for key in sorted(groups):
    records = groups[key]
    loads = [r["runner_load_start"] for r in records]
    fields = {m: statistics.median(r[m] for r in records) for m in METRICS if all(m in r for r in records)}
    counts = {c: records[0][c] for c in ("files", "ok", "files_with_tags", "ops", "head_bytes", "bytes") if c in records[0]}
    shown = ", ".join(f"{k}={v:,.1f}" if isinstance(v, float) else f"{k}={v:,}" for k, v in {**counts, **fields}.items())
    print(f"{' / '.join(k for k in key if k)}: n={len(records)} load {min(loads):.2f}-{max(loads):.2f}: {shown}")
