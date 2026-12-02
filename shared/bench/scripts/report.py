#!/usr/bin/env python3
"""Builds the per-component tables of BENCH.md from the raw results.

usage: report.py <data dir> <binaries dir>
reads <data dir>/micro.jsonl, sizes.json, native-sizes.json and the engine/CLI/TUI binaries in <binaries dir>.
A ratio is in-house / old. "Better" says which direction wins; a difference under 5% is a tie.
"""
import json, os, statistics, sys
from collections import defaultdict

data, bins = sys.argv[1], sys.argv[2]
rows = [json.loads(line) for line in open(os.path.join(data, "micro.jsonl")) if line.strip()]
sizes = {r["label"]: r for r in json.load(open(os.path.join(data, "sizes.json")))}
native_path = os.path.join(data, "native-sizes.json")
native = {r["label"]: r for r in json.load(open(native_path))} if os.path.exists(native_path) else {}
TIE = 0.05


def med(tag, side, key, where=None):
    values = [r[key] for r in rows if r.get("tag") == tag and r.get("side") == side and r.get(key) is not None
              and (where is None or where(r))]
    return statistics.median(values) if values else None


def quiet_share(tag):
    mine = [r for r in rows if r.get("tag") == tag]
    return (sum(1 for r in mine if r.get("quiet")), len(mine))


def judge(ratio, better):
    if ratio is None:
        return "n/a"
    gain = ratio if better == "higher" else (1 / ratio if ratio else float("inf"))
    return "WIN" if gain > 1 + TIE else "LOSE" if gain < 1 - TIE else "TIE"


def rollup(verdicts):
    verdicts = [v for v in verdicts if v != "n/a"]
    if not verdicts:
        return "n/a"
    if "LOSE" in verdicts:
        return "LOSE" if verdicts.count("LOSE") >= verdicts.count("WIN") else "MIXED"
    return "WIN" if "WIN" in verdicts else "TIE"


class Table:
    def __init__(self, title, header_old="Old"):
        self.title, self.header_old, self.lines, self.verdicts, self.memory = title, header_old, [], [], []

    def add(self, name, new, old, better, fmt="{:,.1f}", primary=True):
        memory = any(word in name for word in ("RSS", "heap", "memory", "snapshot size")) and "ns per call" not in name
        ratio = None if new is None or old in (None, 0) else new / old
        verdict = judge(ratio, better)
        f = lambda v: "-" if v is None else fmt.format(v)
        self.lines.append(f"| {name} | {f(new)} | {f(old)} | {'-' if ratio is None else f'{ratio:.2f}'} | {better} | {verdict} |")
        if primary:
            (self.memory if memory else self.verdicts).append(verdict)

    def render(self):
        head = f"| Metric | In-house | {self.header_old} | In-house / old | Better | Verdict |\n|---|---|---|---|---|---|"
        return f"{head}\n" + "\n".join(self.lines)

    def speed_verdict(self):
        return rollup(self.verdicts)

    def memory_verdict(self):
        return rollup(self.memory)


FLOOR = min(r["stripped_bytes"] for label, r in sizes.items() if label != "baseline")


def size_block(component):
    """Contribution is the harness binary's size above the smallest harness binary (std plus the shared scaffolding)."""
    new, old = sizes[f"{component}-new"], sizes[f"{component}-old"]
    new_c, old_c = new["stripped_bytes"] - FLOOR, old["stripped_bytes"] - FLOOR
    diff = new["stripped_bytes"] - old["stripped_bytes"]
    verdict = "TIE" if abs(diff) < 1024 or abs(diff) < TIE * max(old_c, new_c, 1) else ("WIN" if diff < 0 else "LOSE")
    return new, old, new_c, old_c, verdict


def size_table(component):
    new, old, new_c, old_c, verdict = size_block(component)
    ratio = new["stripped_bytes"] / old["stripped_bytes"]
    contribution = f"{new_c / old_c:.2f}" if old_c > 0 else "-"
    return (
        "| Measure | In-house | Old | In-house / old |\n|---|---|---|---|\n"
        f"| Stripped harness binary (bytes) | {new['stripped_bytes']:,} | {old['stripped_bytes']:,} | {ratio:.3f} |\n"
        f"| Contribution over the smallest harness binary, {FLOOR:,} bytes (bytes) | {new_c:,} | {old_c:,} | {contribution} |\n"
        f"| Clean compile time, release, seconds (load {new['load_before']:.0f} / {old['load_before']:.0f}) | {new['compile_seconds']} | {old['compile_seconds']} | {new['compile_seconds'] / old['compile_seconds']:.2f} |\n"
    ), verdict


sections = []


def quiet_note(prefixes):
    mine = [r for r in rows if r.get("tag", "").startswith(prefixes)]
    quiet = sum(1 for r in mine if r.get("quiet"))
    loads = sorted(r["load_start"] for r in mine if r.get("load_start") is not None)
    spread = f"; load at start of each record: median {statistics.median(loads):.1f}, highest {loads[-1]:.1f}" if loads else ""
    return f"Records taken at load under 6: {quiet} of {len(mine)}{spread}. Numbers from busier records are indicative."


def section(title, tables, component, notes, speed_table=None, prefixes=None):
    if component and f"{component}-new" not in sizes:
        return
    size_md, size_verdict = size_table(component) if component else ("", "n/a")
    speed = speed_table.speed_verdict() if speed_table else "n/a"
    memory = speed_table.memory_verdict() if speed_table else "n/a"
    overall = "LOSE" if "LOSE" in (speed, size_verdict) else "WIN" if speed == "WIN" and size_verdict in ("WIN", "TIE") else "WIN" if size_verdict == "WIN" and speed == "TIE" else "TIE" if speed == "TIE" and size_verdict == "TIE" else "MIXED"
    sections.append(f"## {title}\n\n**Verdict: {overall}** (speed {speed}, memory {memory}, stripped size {size_verdict})\n\n" + "\n\n".join(tables) + f"\n\n{size_md}\n{notes}\n\n{quiet_note(prefixes) if prefixes else ''}\n")


# hex ---------------------------------------------------------------------------------------------------------------
t = Table("hex", "hex crate")
for case, label in (("digest32", "32-byte digest"), ("buffer1mib", "1 MiB buffer")):
    for op in ("encode", "decode"):
        key = f"{op}_mb_s"
        t.add(f"{label} {op}, MB/s", med("hex", "new", key, lambda r: r["case"] == case), med("hex", "old", key, lambda r: r["case"] == case), "higher")
q = quiet_share("hex")
section("util::hex vs hex", [t.render()], "hex", "Median of 7 process runs of 11 timed batches each.", t, "hex")

# mem ---------------------------------------------------------------------------------------------------------------
t = Table("mem", "sysinfo (reused System)")
for key, name in (("total_ns", "total memory"), ("available_ns", "available memory"), ("process_rss_ns", "process RSS")):
    t.add(f"{name}, ns per call", med("mem", "new", key), med("mem", "old", key), "lower")
t2 = Table("mem2", "sysinfo (new System per call)")
for key, name in (("total_fresh_ns", "total memory"), ("available_fresh_ns", "available memory"), ("process_rss_fresh_ns", "process RSS")):
    t2.add(f"{name}, ns per call", med("mem", "new", key.replace("_fresh", "")), med("mem", "old", key), "lower")
q = quiet_share("mem")
section("platform::mem vs sysinfo", ["Against one reused `System`:\n\n" + t.render(), "Against a fresh `System` per call (how benchmark.rs and platform.rs used it):\n\n" + t2.render()], "mem",
        "Median of 7 process runs of 11 timed batches each.", t, "mem")

# walk --------------------------------------------------------------------------------------------------------------
t = Table("walk", "jwalk")
for tag, label in (("walk-200k-stat", "200k tree, with stat, warm, files/s"), ("walk-200k-list", "200k tree, listing only, warm, files/s"),
                   ("walk-system-stat", "/System/Library, with stat, warm, files/s"), ("walk-system-list", "/System/Library, listing only, warm, files/s")):
    t.add(label, med(tag, "new", "median_files_s"), med(tag, "old", "median_files_s"), "higher", "{:,.0f}")
t.add("fresh 200k tree, first walk with stat, files/s", med("walk-cold-stat", "new", "first_files_s"), med("walk-cold-stat", "old", "first_files_s"), "higher", "{:,.0f}")
t.add("peak RSS, 200k tree with stat, MiB", (med("walk-200k-stat", "new", "peak_rss_bytes") or 0) / 2**20 or None, (med("walk-200k-stat", "old", "peak_rss_bytes") or 0) / 2**20 or None, "lower")
t.add("peak RSS, fresh tree single walk, MiB", (med("walk-cold-stat", "new", "peak_rss_bytes") or 0) / 2**20 or None, (med("walk-cold-stat", "old", "peak_rss_bytes") or 0) / 2**20 or None, "lower")
n = sum(quiet_share(x)[1] for x in ("walk-200k-stat", "walk-cold-stat", "walk-system-stat"))
section("util::walk vs jwalk", [t.render()], "walk", "Eight walker threads on both sides. Cold-ish means a tree created seconds before its first walk, so its entries are in the kernel cache: purge is not available.", t, "walk")

# log ---------------------------------------------------------------------------------------------------------------
tables = []
log_t = Table("log", "tracing-appender + json")
for mode, label in (("burst", "Unthrottled burst (400,000 events split across the producers)"), ("paced", "Paced at 10,000 events/s per producer for 4 s")):
    tt = Table(label, "tracing-appender + json")
    for threads in (1, 4, 8):
        tag = f"log-{mode}-{threads}"
        tt.add(f"{threads} producers: events/s seen by producers", med(tag, "new", "producer_events_s"), med(tag, "old", "producer_events_s"), "higher", "{:,.0f}")
        tt.add(f"{threads} producers: events/s written to file", med(tag, "new", "end_to_end_events_s"), med(tag, "old", "end_to_end_events_s"), "higher", "{:,.0f}")
        tt.add(f"{threads} producers: latency per event p50, ns", med(tag, "new", "latency_p50_ns"), med(tag, "old", "latency_p50_ns"), "lower", "{:,.0f}")
        tt.add(f"{threads} producers: latency per event p99, ns", med(tag, "new", "latency_p99_ns"), med(tag, "old", "latency_p99_ns"), "lower", "{:,.0f}")
        tt.add(f"{threads} producers: events dropped, %", med(tag, "new", "dropped_pct"), med(tag, "old", "dropped_pct"), "lower", "{:,.2f}")
        tt.add(f"{threads} producers: peak RSS, MiB", (med(tag, "new", "peak_rss_bytes") or 0) / 2**20 or None, (med(tag, "old", "peak_rss_bytes") or 0) / 2**20 or None, "lower", primary=False)
    log_t.verdicts += tt.verdicts
    log_t.memory += tt.memory
    tables.append(f"{label}:\n\n" + tt.render())
section("logging (DailyLog + json_lines) vs tracing-appender + tracing-subscriber json", tables, "log",
        "The in-house queue holds 16,384 lines and drops on full; tracing-appender's non-blocking writer holds 128,000 lines and is lossy by default. A drop rate above zero under an unthrottled burst is the queue-full behaviour; the paced runs show behaviour at a rate the engine can reach.", log_t, "log")

# ann ---------------------------------------------------------------------------------------------------------------
tables, ann_t = [], Table("ann", "instant-distance")
for n_points in (1000, 10000, 100000):
    for dim in (128, 512):
        tag = f"ann-{n_points}-{dim}"
        def pick(side, kind, key, ef=None):
            rec = [r for r in rows if r.get("tag") == tag and r.get("side") == side and r.get("kind") == kind and (ef is None or r.get("ef") == ef)]
            return statistics.median([r[key] for r in rec]) if rec else None
        tt = Table(f"{n_points} x {dim}", "instant-distance")
        tt.add("build, seconds (single thread, as the engine builds)", pick("new", "build", "build_s_median"), pick("old", "build", "build_s_median"), "lower", "{:,.3f}")
        tt.add("build, seconds (instant-distance on all cores)", pick("new", "build", "build_s_median"), pick("old", "build", "parallel_build_s_median"), "lower", "{:,.3f}", primary=False)
        tt.add("index heap memory, MiB", (pick("new", "build", "index_bytes") or 0) / 2**20 or None, (pick("old", "build", "index_bytes") or 0) / 2**20 or None, "lower", "{:,.2f}")
        tt.add("peak heap during build, MiB", (pick("new", "build", "build_peak_bytes") or 0) / 2**20 or None, (pick("old", "build", "build_peak_bytes") or 0) / 2**20 or None, "lower", "{:,.2f}")
        for ef in (32, 100, 200):
            tt.add(f"ef {ef}: recall@10", pick("new", "query", "recall_at_10", ef), pick("old", "query", "recall_at_10", ef), "higher", "{:.4f}", primary=(ef == 100))
            tt.add(f"ef {ef}: query p50, microseconds", pick("new", "query", "p50_us", ef), pick("old", "query", "p50_us", ef), "lower", "{:,.1f}", primary=(ef == 100))
            tt.add(f"ef {ef}: query p99, microseconds", pick("new", "query", "p99_us", ef), pick("old", "query", "p99_us", ef), "lower", "{:,.1f}", primary=(ef == 100))
        tt.add("snapshot size, MiB", (pick("new", "snapshot", "snapshot_bytes") or 0) / 2**20 or None, (pick("old", "snapshot", "snapshot_bytes") or 0) / 2**20 or None, "lower", "{:,.2f}")
        tt.add("snapshot load, milliseconds", (pick("new", "snapshot", "load_s_median") or 0) * 1e3 or None, (pick("old", "snapshot", "load_s_median") or 0) * 1e3 or None, "lower", "{:,.2f}")
        ann_t.verdicts += tt.verdicts
        ann_t.memory += tt.memory
        tables.append(f"{n_points:,} vectors, {dim}-d (clustered unit vectors, 200 queries not in the index, k = 10):\n\n" + tt.render())
section("fileid-ann vs instant-distance", tables, "ann", "Both sides are driven through the engine's own wrappers (util::hnsw_index and catalog_index_snapshot, copied verbatim from each branch), so the numbers are what the engine pays. Build counts: 7 runs up to 10k vectors, 3 at 100k.", ann_t, "ann")

# http --------------------------------------------------------------------------------------------------------------
tables, http_t = [], Table("http", "reqwest")
for mode, label in (("single", "Single stream, 2 GiB"), ("ranged4", "4 ranged streams, 2 GiB")):
    tag = f"http-{mode}-127.0.0.1"
    tt = Table(label, "reqwest")
    tt.add("throughput, MiB/s", med(tag, "new", "mib_s"), med(tag, "old", "mib_s"), "higher", "{:,.0f}")
    tt.add("CPU seconds per GiB", med(tag, "new", "cpu_s_per_gib"), med(tag, "old", "cpu_s_per_gib"), "lower", "{:.3f}")
    tt.add("peak RSS, MiB", (med(tag, "new", "peak_rss_bytes") or 0) / 2**20 or None, (med(tag, "old", "peak_rss_bytes") or 0) / 2**20 or None, "lower", "{:.1f}")
    http_t.verdicts += tt.verdicts
    http_t.memory += tt.memory
    tables.append(f"{label}:\n\n" + tt.render())
for host in ("127.0.0.1", "localhost"):
    tag = f"http-setup-{host}"
    tt = Table(f"setup {host}", "reqwest")
    tt.add("client build, ms", med(tag, "new", "client_build_ms"), med(tag, "old", "client_build_ms"), "lower", "{:.4f}", primary=False)
    tt.add("first request on a new connection (TCP + TLS + head), ms", med(tag, "new", "fresh_connection_request_ms"), med(tag, "old", "fresh_connection_request_ms"), "lower", "{:.3f}")
    tt.add("first request, p99, ms", med(tag, "new", "fresh_connection_request_p99_ms"), med(tag, "old", "fresh_connection_request_p99_ms"), "lower", "{:.3f}", primary=False)
    tt.add("request on a reused connection, ms", med(tag, "new", "reused_connection_request_ms"), med(tag, "old", "reused_connection_request_ms"), "lower", "{:.3f}")
    if host == "127.0.0.1":
        http_t.verdicts += tt.verdicts
        http_t.memory += tt.memory
    http_t.memory += tt.memory
    tables.append(f"Connection setup against `{host}` (median of 31 per process):\n\n" + tt.render())
section("fileid-http vs reqwest", tables, "http", "Local HTTPS/1.1 server (rustls, ring), 2 GiB synthetic body, bytes discarded by the client. The server is the same process for both sides and shares the machine, so absolute rates are bounded by it; the ratios and CPU per GiB are what to read. reqwest is built with the engine's feature set and `http1_only` because the test server speaks HTTP/1.1.", http_t, "http")

# pdf ---------------------------------------------------------------------------------------------------------------
t = Table("pdf", "pdfium-render + libpdfium")
t.add("677 system PDFs, text of every page, seconds per pass", med("pdf-system", "new", "total_s_median"), med("pdf-system", "old", "total_s_median"), "lower", "{:.2f}")
t.add("per-file median, ms", med("pdf-system", "new", "per_file_ms_median"), med("pdf-system", "old", "per_file_ms_median"), "lower", "{:.3f}")
t.add("per-file p95, ms", med("pdf-system", "new", "per_file_ms_p95"), med("pdf-system", "old", "per_file_ms_p95"), "lower", "{:.2f}")
t.add("CPU seconds per pass", med("pdf-system", "new", "cpu_s_per_pass"), med("pdf-system", "old", "cpu_s_per_pass"), "lower", "{:.2f}")
t.add("peak RSS, MiB", (med("pdf-system", "new", "peak_rss_bytes") or 0) / 2**20 or None, (med("pdf-system", "old", "peak_rss_bytes") or 0) / 2**20 or None, "lower", "{:.0f}")
pk = [r for r in rows if r.get("side") == "pdfkit"]
pk_secs = [float(x.split()[3]) for r in pk for x in [r["output"]] if "pdfkit_seconds" in x]
pk_t = Table("pdfkit", "PDFKit (Swift program)")
pk_t.add("677 system PDFs, seconds per pass (PDFKit time inside the program)", med("pdf-system", "new", "total_s_median"), statistics.median(pk_secs) if pk_secs else None, "lower", "{:.2f}")
pdf_new, pdf_old = native.get("bench-pdf-new"), native.get("bench-pdf-old")
size_md = ""
if pdf_new and pdf_old:
    base = sizes["baseline"]["stripped_bytes"]
    lib = 7591600
    size_md = (
        "| Measure | In-house | pdfium-render + libpdfium | In-house / old |\n|---|---|---|---|\n"
        f"| Stripped harness binary (bytes) | {pdf_new['stripped_bytes']:,} | {pdf_old['stripped_bytes']:,} | {pdf_new['stripped_bytes'] / pdf_old['stripped_bytes']:.3f} |\n"
        f"| Plus libpdfium.dylib that the old path loads at run time (bytes, pdfium 8149 from pypdfium2) | 0 | {lib:,} | 0 |\n"
        f"| Total shipped (bytes) | {pdf_new['stripped_bytes']:,} | {pdf_old['stripped_bytes'] + lib:,} | {pdf_new['stripped_bytes'] / (pdf_old['stripped_bytes'] + lib):.3f} |\n"
        f"| Clean compile time, release, seconds (load {pdf_new['load_before']:.0f} / {pdf_old['load_before']:.0f}) | {pdf_new['compile_seconds']} | {pdf_old['compile_seconds']} | {pdf_new['compile_seconds'] / pdf_old['compile_seconds']:.2f} |\n"
    )
speed = t.speed_verdict()
sections.append(f"## fileid-pdf vs pdfium (and PDFKit)\n\n**Verdict: {speed} on speed; size WIN if the in-house total is smaller than the old total below**\n\n{t.render()}\n\n{pk_t.render()}\n\n{size_md}\nfileid-pdf is read-only text, page count and metadata; it does not rasterize. Text agreement with the incumbents is in ~/FileIDDev/briefs/lab/pdf-results.md, not re-measured here.\n\n{quiet_note("pdf-system")}\n")

# video -------------------------------------------------------------------------------------------------------------
files = sorted({r["file"] for r in rows if r.get("tag") == "video"})
lines = ["| File | fileid-video probe ms | AVFoundation probe ms | ffprobe ms | fileid-video key-frame sample ms | fileid-video key-frame decode ms | AVFoundation key frame ms | ffmpeg -ss frame ms |", "|---|---|---|---|---|---|---|---|"]
def vmed(side, name, key):
    v = [r[key] for r in rows if r.get("tag") == "video" and r.get("side") == side and r.get("file") == name and r.get(key) is not None]
    return statistics.median(v) if v else None
fmt = lambda v: "-" if v is None else f"{v:.3f}"
for name in files:
    lines.append(f"| {name} | {fmt(vmed('new', name, 'probe_ms'))} | {fmt(vmed('avfoundation', name, 'probe_ms'))} | {fmt(vmed('ffprobe', name, 'probe_ms'))} | {fmt(vmed('new', name, 'keyframe_sample_ms'))} | {fmt(vmed('new', name, 'keyframe_decode_ms'))} | {fmt(vmed('avfoundation', name, 'keyframe_decode_ms'))} | {fmt(vmed('ffprobe', name, 'keyframe_decode_ms'))} |")
vid = native.get("bench-video-new")
size_md = f"fileid-video harness binary: {vid['stripped_bytes']:,} bytes stripped, compile {vid['compile_seconds']} s (load {vid['load_before']:.0f}).\n" if vid else ""
sections.append("## fileid-video vs AVFoundation and ffprobe\n\n" + "\n".join(lines) + f"\n\n{size_md}\n{quiet_note('video')}\n")

# jpeg --------------------------------------------------------------------------------------------------------------
jpeg_files = sorted({r["file_name"] for r in rows if r.get("tag") == "jpeg"})


def jpeg_ms(side, name, scale):
    return med("jpeg", side, "ms_median", lambda r: r["file_name"] == name and r["scale"] == scale)


def jpeg_rss(side, scale):
    values = [med("jpeg", side, "peak_rss", lambda r, n=name: r["file_name"] == n and r["scale"] == scale) for name in jpeg_files]
    return max(v for v in values if v) / 2**20 if any(values) else None


tables = []
jpeg_t = Table("jpeg", "jpeg-decoder")
for scale, label in ((8, "full size"), (4, "1/2 scale"), (2, "1/4 scale"), (1, "1/8 scale")):
    pairs = [(jpeg_ms("new", n, scale), jpeg_ms("jpeg-decoder", n, scale)) for n in jpeg_files]
    pairs = [(a, b) for a, b in pairs if a and b]
    if not pairs:
        continue
    jpeg_t.add(f"{label}: sum of per-file median decode times, ms ({len(pairs)} files)", sum(a for a, _ in pairs), sum(b for _, b in pairs), "lower")
    wins = sum(1 for a, b in pairs if a < b * (1 - TIE))
    jpeg_t.add(f"{label}: files at least 5% faster (of {len(pairs)})", wins, len(pairs), "higher", "{:,.0f}", primary=False)
    jpeg_t.add(f"{label}: peak RSS of the largest file, MiB", jpeg_rss("new", scale), jpeg_rss("jpeg-decoder", scale), "lower")
tables.append("Against jpeg-decoder 0.3.2 (the engine's DCT-scaled decoder). Output bytes are identical, so every record's checksum matches:\n\n" + jpeg_t.render())
zune_t = Table("zune", "zune-jpeg 0.5 through image 0.25")
pairs = [(jpeg_ms("new", n, 8), jpeg_ms("zune-jpeg", n, 8)) for n in jpeg_files]
pairs = [(a, b) for a, b in pairs if a and b]
if pairs:
    zune_t.add(f"full size: sum of per-file median decode times, ms ({len(pairs)} files)", sum(a for a, _ in pairs), sum(b for _, b in pairs), "lower")
    zune_t.add(f"full size: files at least 5% faster (of {len(pairs)})", sum(1 for a, b in pairs if a < b * (1 - TIE)), len(pairs), "higher", "{:,.0f}", primary=False)
    zune_t.add("full size: peak RSS of the largest file, MiB", jpeg_rss("new", 8), jpeg_rss("zune-jpeg", 8), "lower")
    tables.append("Against zune-jpeg through image 0.25 (the engine's full-size decoder; it has no scaled mode, so only full size is compared). zune-jpeg's output differs from the libjpeg family by up to a few levels, so its pixels are not identical:\n\n" + zune_t.render())
detail = ["| File | 8/8 new | 8/8 jpeg-decoder | 8/8 zune-jpeg | 1/8 new | 1/8 jpeg-decoder |", "|---|---|---|---|---|---|"]
fm = lambda v: "-" if v is None else f"{v:.1f}"
for name in jpeg_files:
    detail.append(f"| {name} | {fm(jpeg_ms('new', name, 8))} | {fm(jpeg_ms('jpeg-decoder', name, 8))} | {fm(jpeg_ms('zune-jpeg', name, 8))} | {fm(jpeg_ms('new', name, 1))} | {fm(jpeg_ms('jpeg-decoder', name, 1))} |")
tables.append("Per file, median milliseconds per decode:\n\n" + "\n".join(detail))
extra = ""
if "jpeg-old-jd" in sizes and "jpeg-old-zune" in sizes:
    extra = (f"Stripped harness binaries: in-house {sizes['jpeg-new']['stripped_bytes']:,}; jpeg-decoder alone {sizes['jpeg-old-jd']['stripped_bytes']:,}; "
             f"zune-jpeg through image alone {sizes['jpeg-old-zune']['stripped_bytes']:,}; both {sizes['jpeg-old']['stripped_bytes']:,}. ")
section("fileid-jpeg vs jpeg-decoder and zune-jpeg", tables, "jpeg", extra + "Medians of 7 process runs of 9 timed decodes each, runs alternating which decoder goes first.", jpeg_t, "jpeg")

# binaries ----------------------------------------------------------------------------------------------------------
lines = ["| Binary | agent/modernize stripped bytes | agent/lean stripped bytes | Difference | Ratio lean / modernize |", "|---|---|---|---|---|"]
for name in ("engine", "cli", "tui"):
    try:
        a = os.path.getsize(os.path.join(bins, f"modernize-{name}.stripped"))
        b = os.path.getsize(os.path.join(bins, f"lean-{name}.stripped"))
        lines.append(f"| {name} | {a:,} | {b:,} | {b - a:+,} | {b / a:.3f} |")
    except FileNotFoundError:
        pass
sections.append("## Whole binaries\n\n" + "\n".join(lines) + "\n")

print("\n".join(sections))
