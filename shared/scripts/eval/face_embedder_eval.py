#!/usr/bin/env python3
"""Compares face embedders on the labelled people set.

The labelled set and a scanned catalog snapshot come from `people_eval.py` (see README.md). This script scores:

  * `sface`   the 128-d vectors the engine stored in the snapshot;
  * `vision`  Apple Vision feature prints of the same crops (`vision_face_prints.swift` writes their distances);
  * `hybrid`  the two scores standardised on the tune half and added.

For each embedder it reports, on the tune half, the held-out half and all faces: pairwise precision and recall at the
engine's grouping cosines (SFace only) and at thresholds taken from the tune half (best F1; the SFace precision;
the SFace recall), B-cubed F1 of the connected components at the same thresholds, and the false-merge rate on
sibling pairs when `--siblings` names which identities share a family.

Steps:
  face_embedder_eval.py --export-ids ids.txt            # matched labelled faces, one catalog face id per line
  swift vision_face_prints.swift --crops <state>/face_crops --ids ids.txt --out distances.bin
  face_embedder_eval.py --distances distances.bin --ids ids.txt [--siblings siblings.json]
  face_embedder_eval.py --write-labelled-catalog labelled.sqlite   # for the personal adapter evaluation

Only the standard library is used. The labels, photos and crops stay outside the repository.
"""
from __future__ import annotations

import argparse
from collections import defaultdict
import json
import math
from pathlib import Path
import shutil
import sqlite3
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from eval_common import EVAL_ROOT  # noqa: E402
from people_eval import load_detections, match  # noqa: E402

ENGINE_COSINES = (0.54, 0.66)


def load_matched(args):
    document = json.loads(Path(args.labels).read_text())
    labels = [face for face in document["faces"] if face["identity"].startswith("P")]
    split = document.get("split", {})
    detections = load_detections(Path(args.snapshot), Path(args.images), {})
    assigned = match(labels, detections)
    faces = [face for face in labels if face["id"] in assigned]
    for face in faces:
        face["faceId"] = assigned[face["id"]]["id"]
        face["half"] = "tune" if face["event"] in set(split.get("tune", [])) else "heldout"
    faces.sort(key=lambda face: face["faceId"])
    return labels, faces


def read_sface(snapshot, faces):
    connection = sqlite3.connect(snapshot)
    vectors = {}
    for face in faces:
        row = connection.execute("SELECT arcface_embedding FROM face_prints WHERE id=?", (face["faceId"],)).fetchone()
        if row and row[0] and len(row[0]) % 4 == 0:
            values = struct.unpack(f"<{len(row[0]) // 4}f", row[0])
            norm = math.sqrt(sum(v * v for v in values)) or 1.0
            vectors[face["faceId"]] = [v / norm for v in values]
    connection.close()
    return vectors


def read_distances(path, ids):
    data = Path(path).read_bytes()
    count = len(ids)
    values = struct.unpack(f"<{count * count}f", data)
    index = {face_id: i for i, face_id in enumerate(ids)}
    return index, values, count


def pairs_of(faces, sface, vision):
    """Yield (face a, face b, same identity, sface cosine, vision similarity) for every comparable pair."""
    index, distances, count = vision
    for i, a in enumerate(faces):
        va = sface.get(a["faceId"])
        ia = index.get(a["faceId"])
        for b in faces[i + 1:]:
            vb = sface.get(b["faceId"])
            ib = index.get(b["faceId"])
            if va is None or vb is None or ia is None or ib is None:
                continue
            distance = distances[ia * count + ib]
            if math.isnan(distance):
                continue
            yield a, b, a["identity"] == b["identity"], sum(x * y for x, y in zip(va, vb)), -distance


def standardise(values):
    mean = sum(values) / len(values)
    spread = math.sqrt(sum((v - mean) ** 2 for v in values) / len(values)) or 1.0
    return mean, spread


def precision_recall(rows, score, threshold):
    accepted = same_total = both = 0
    for row in rows:
        same = row[2]
        near = score(row) >= threshold
        same_total += same
        accepted += near
        both += same and near
    precision = both / accepted if accepted else 1.0
    recall = both / same_total if same_total else 1.0
    return precision, recall


def best_f1_threshold(rows, score):
    ordered = sorted(rows, key=score, reverse=True)
    total_same = sum(row[2] for row in rows)
    best, best_threshold, both = -1.0, 0.0, 0
    for taken, row in enumerate(ordered, start=1):
        both += row[2]
        precision, recall = both / taken, both / total_same if total_same else 0.0
        f1 = 2 * precision * recall / (precision + recall) if precision + recall else 0.0
        if f1 > best:
            best, best_threshold = f1, score(row)
    return best_threshold


def threshold_for_precision(rows, score, target):
    ordered = sorted(rows, key=score, reverse=True)
    both, chosen = 0, score(ordered[0])
    for taken, row in enumerate(ordered, start=1):
        both += row[2]
        if both / taken >= target:
            chosen = score(row)
    return chosen


def threshold_for_recall(rows, score, target):
    ordered = sorted(rows, key=score, reverse=True)
    total_same = sum(row[2] for row in rows)
    both = 0
    for row in ordered:
        both += row[2]
        if total_same and both / total_same >= target:
            return score(row)
    return score(ordered[-1])


def components(faces, rows, score, threshold):
    parent = {face["faceId"]: face["faceId"] for face in faces}

    def find(x):
        while parent[x] != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for row in rows:
        if score(row) >= threshold:
            parent[find(row[0]["faceId"])] = find(row[1]["faceId"])
    return {face["faceId"]: find(face["faceId"]) for face in faces}


def bcubed(faces, cluster_of):
    by_cluster, by_identity = defaultdict(list), defaultdict(list)
    for face in faces:
        by_cluster[cluster_of[face["faceId"]]].append(face["identity"])
        by_identity[face["identity"]].append(cluster_of[face["faceId"]])
    precision = recall = 0.0
    for face in faces:
        cluster = by_cluster[cluster_of[face["faceId"]]]
        precision += cluster.count(face["identity"]) / len(cluster)
        identity = by_identity[face["identity"]]
        recall += identity.count(cluster_of[face["faceId"]]) / len(identity)
    precision, recall = precision / len(faces), recall / len(faces)
    return 2 * precision * recall / (precision + recall) if precision + recall else 0.0


def report(faces, rows_by_half, scores, families):
    out = {}
    tune_rows = rows_by_half["tune"]
    for name, score in scores.items():
        thresholds = {"bestF1": best_f1_threshold(tune_rows, score)}
        if name == "sface":
            thresholds.update({f"engine{cosine}": cosine for cosine in ENGINE_COSINES})
        else:
            sface_score = scores["sface"]
            for cosine in ENGINE_COSINES:
                precision, recall = precision_recall(tune_rows, sface_score, cosine)
                thresholds[f"samePrecisionAs{cosine}"] = threshold_for_precision(tune_rows, score, precision)
                thresholds[f"sameRecallAs{cosine}"] = threshold_for_recall(tune_rows, score, recall)
        block = {}
        for label, threshold in thresholds.items():
            per_half = {}
            for half in ("tune", "heldout", "all"):
                rows = rows_by_half[half]
                half_faces = [f for f in faces if half == "all" or f["half"] == half]
                precision, recall = precision_recall(rows, score, threshold)
                clusters = components(half_faces, rows, score, threshold)
                siblings = [row for row in rows if not row[2] and families.get(row[0]["identity"]) is not None
                            and families.get(row[0]["identity"]) == families.get(row[1]["identity"])]
                false_merge = (sum(score(row) >= threshold for row in siblings) / len(siblings)) if siblings else None
                per_half[half] = {"pairPrecision": round(precision, 4), "pairRecall": round(recall, 4),
                                  "bcubedF1": round(bcubed(half_faces, clusters), 4),
                                  "siblingFalseMergeRate": None if false_merge is None else round(false_merge, 4)}
            block[label] = {"threshold": round(threshold, 4), **per_half}
        out[name] = block
    return out


def write_labelled_catalog(args, faces):
    shutil.copyfile(args.snapshot, args.write_labelled_catalog)
    connection = sqlite3.connect(args.write_labelled_catalog)
    connection.execute("UPDATE face_prints SET person_id=NULL")
    connection.execute("DELETE FROM persons")
    people = {}
    for face in faces:
        if face["identity"] not in people:
            cursor = connection.execute("INSERT INTO persons(name,is_unknown,created_at,file_count) VALUES(?,0,0,0)", (face["identity"],))
            people[face["identity"]] = cursor.lastrowid
        connection.execute("UPDATE face_prints SET person_id=? WHERE id=?", (people[face["identity"]], face["faceId"]))
    connection.commit()
    connection.close()
    print(f"wrote {len(faces)} labelled faces for {len(people)} people to {args.write_labelled_catalog}")


def main():
    people = EVAL_ROOT / "people"
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--labels", default=str(people / "labels.json"))
    parser.add_argument("--images", default=str(people))
    parser.add_argument("--snapshot", default=str(people / "runs" / "main" / "swift-scan-default" / "snapshot.sqlite"))
    parser.add_argument("--export-ids")
    parser.add_argument("--distances")
    parser.add_argument("--ids")
    parser.add_argument("--siblings", help="JSON list of lists of identities that belong to one family")
    parser.add_argument("--write-labelled-catalog")
    args = parser.parse_args()

    labels, faces = load_matched(args)
    if args.export_ids:
        Path(args.export_ids).write_text("".join(f"{face['faceId']}\n" for face in faces))
        print(f"{len(faces)} of {len(labels)} labelled identity faces matched to catalog faces")
        return
    if args.write_labelled_catalog:
        write_labelled_catalog(args, faces)
        return
    if not (args.distances and args.ids):
        raise SystemExit("give --distances and --ids, or --export-ids / --write-labelled-catalog")

    ids = [int(line) for line in Path(args.ids).read_text().split()]
    vision = read_distances(args.distances, ids)
    sface = read_sface(args.snapshot, faces)
    rows = list(pairs_of(faces, sface, vision))
    rows_by_half = {"all": rows,
                    "tune": [r for r in rows if r[0]["half"] == "tune" and r[1]["half"] == "tune"],
                    "heldout": [r for r in rows if r[0]["half"] == "heldout" and r[1]["half"] == "heldout"]}
    cos_mean, cos_spread = standardise([r[3] for r in rows_by_half["tune"]])
    vis_mean, vis_spread = standardise([r[4] for r in rows_by_half["tune"]])
    scores = {"sface": lambda r: r[3], "vision": lambda r: r[4],
              "hybrid": lambda r: (r[3] - cos_mean) / cos_spread + (r[4] - vis_mean) / vis_spread}
    families = {}
    if args.siblings:
        for number, group in enumerate(json.loads(Path(args.siblings).read_text())):
            for identity in group:
                families[identity] = number
    result = {"faces": len(faces), "pairs": {half: len(r) for half, r in rows_by_half.items()},
              "embedders": report(faces, rows_by_half, scores, families)}
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
