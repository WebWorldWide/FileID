#!/usr/bin/env python3
"""Compares the `dump` output of an in-house and an old benchmark binary, file by file.

usage: compare-dumps.py meta  <new.dump> <old.dump> [examples]
       compare-dumps.py audio <new.dump> <old.dump> [examples]

meta: each file is a "=== path<TAB>ok|refused<TAB>engine fields" line followed by every field. Reports files whose
acceptance, engine fields or full field list differ, by extension.
audio: each file is a "=== path<TAB>count" line followed by "field<TAB>value" lines. Values are compared after the
engine's own trimming (NUL padding and whitespace) with empty values dropped, which is what reached the catalogue.
"""
import collections, re, sys

kind, new_path, old_path = sys.argv[1], sys.argv[2], sys.argv[3]
examples = int(sys.argv[4]) if len(sys.argv) > 4 else 5


def blocks(path):
    out, key, body = {}, None, []
    for line in open(path, encoding="utf-8", errors="surrogateescape"):
        line = line.rstrip("\n")
        if line.startswith("=== "):
            if key is not None:
                out[key] = body
            head = line[4:].split("\t")
            key, body = head[0], [head[1:]]
        else:
            body.append(line)
    if key is not None:
        out[key] = body
    return out


def unescape(text):
    text = text[1:-1]
    return re.sub(r"\\u\{([0-9a-f]+)\}|\\(.)", lambda m: chr(int(m.group(1), 16)) if m.group(1) else
                  {"n": "\n", "t": "\t", "r": "\r", "0": "\0"}.get(m.group(2), m.group(2)), text)


def ext(path):
    return path.rsplit(".", 1)[-1].lower()


new, old = blocks(new_path), blocks(old_path)
assert new.keys() == old.keys(), "the two dumps list different files"
by_ext = collections.Counter(ext(p) for p in new)
diff = collections.defaultdict(list)
for path in sorted(new):
    n, o = new[path], old[path]
    if kind == "meta":
        if n[0][0] != o[0][0]:
            diff["acceptance"].append((path, o[0][0], n[0][0]))
        elif n[0][1] != o[0][1]:
            diff["engine fields"].append((path, o[0][1], n[0][1]))
        elif n[1:] != o[1:]:
            first = next((i for i, (a, b) in enumerate(zip(n[1:], o[1:])) if a != b), min(len(n), len(o)) - 1)
            diff["other fields"].append((path, f"{len(o) - 1} fields; {o[1:][first:first + 1]}",
                                         f"{len(n) - 1} fields; {n[1:][first:first + 1]}"))
    else:
        def tags(body):
            out = []
            for line in body[1:]:
                field, value = line.split("\t", 1)
                value = unescape(value).strip("\0 \t\r\n\x0b\x0c")
                if value:
                    out.append((field, value))
            return out
        a, b = tags(o), tags(n)
        if a != b:
            label = "new adds tags" if a == b[:len(a)] or set(a) < set(b) else "different tags"
            diff[label].append((path, a, b))

print(f"files: {len(new)} ({', '.join(f'{e} {c}' for e, c in by_ext.most_common())})")
print(f"identical: {len(new) - sum(len(v) for v in diff.values())}")
for label, items in diff.items():
    counts = collections.Counter(ext(p) for p, _, _ in items)
    print(f"{label}: {len(items)} ({', '.join(f'{e} {c}' for e, c in counts.most_common())})")
    for path, before, after in items[:examples]:
        print(f"  {path}\n    old: {before}\n    new: {after}")
