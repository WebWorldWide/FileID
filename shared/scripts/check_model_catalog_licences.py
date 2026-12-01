#!/usr/bin/env python3
"""Check the licence recorded for every model in the shared and Mac catalogs.

Offline (the default) reads only the recorded licence fields and pinned
revisions. A licence must be on the allowlist; a licence under separate terms
(Gemma, NVIDIA) is accepted only on an entry that sets termsRequired, which is
what makes the apps show the terms and ask before installing. With --online
each repository is also fetched at its pinned revision from huggingface.co and
the licence on its card must match the recorded one.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parents[2]
SHARED_CATALOG = ROOT / "shared/models/catalog.json"
MANIFEST = ROOT / "shared/models/manifest.json"
MAC_CATALOG = ROOT / "platforms/apple/shared/Sources/FileIDModelInfo/Resources/model-catalog.json"

ALLOWED = re.compile(r"apache-2\.0|mit|bsd-[0-9a-z.-]+")
DATA_ONLY_ALLOWED = re.compile(r"cc-by-4\.0")
DATA_ONLY_ROLES = {"data", "dataset"}
TERMS_LICENCES = {"gemma", "nvidia-cuda", "nvidia-cudnn"}

# Cards whose own licence field is missing or wrong although the recorded licence is right; --online
# accepts these repositories without a match. The reason names where the recorded licence comes from.
REVIEWED_CARD_GAPS = {
    "mlx-community/gemma-3-4b-it-qat-4bit": "card says other/qwen by copy error; base google/gemma-3-4b-it is under the Gemma Terms",
    "mlx-community/gemma-3-12b-it-qat-4bit": "card says other/qwen by copy error; base google/gemma-3-12b-it is under the Gemma Terms",
    "Xenova/bge-small-en-v1.5": "card has no licence field; base BAAI/bge-small-en-v1.5 is MIT",
    "openai/clip-vit-base-patch32": "card has no licence field; OpenAI publishes CLIP under MIT",
    "opencv/face_detection_yunet": "card has no licence field; OpenCV Zoo publishes YuNet weights under MIT",
    "opencv/face_recognition_sface": "card has no licence field; OpenCV Zoo publishes SFace weights under Apache-2.0",
}

REVISION = re.compile(r"[0-9a-f]{40}")
API = "https://huggingface.co/api/models"


def normalize(licence: object) -> str:
    return licence.strip().lower() if isinstance(licence, str) else ""


def licence_problem(licence: object, role: str, terms_required: bool | None) -> str | None:
    """Why a recorded licence may not ship, or None when it may."""
    name = normalize(licence)
    if not name:
        return "no licence recorded"
    if ALLOWED.fullmatch(name):
        return None
    if DATA_ONLY_ALLOWED.fullmatch(name):
        return None if role in DATA_ONLY_ROLES else f"{name} is allowed for data-only entries, not role {role!r}"
    if name in TERMS_LICENCES:
        return None if terms_required is True else f"{name} terms need termsRequired so the install shows them"
    return f"licence {licence!r} is not on the allowlist"


def shared_catalog_errors(document: dict) -> list[str]:
    errors = []
    seen: set[str] = set()
    for entry in document.get("entries", []):
        label = f"shared catalog {entry.get('id', '?')}"
        if entry.get("id") in seen:
            errors.append(f"{label}: duplicate id")
        seen.add(entry.get("id"))
        problem = licence_problem(entry.get("license"), entry.get("role", ""), entry.get("termsRequired"))
        if problem:
            errors.append(f"{label}: {problem}")
        if normalize(entry.get("license")) not in TERMS_LICENCES and entry.get("termsRequired") is True:
            errors.append(f"{label}: termsRequired is set on a licence that has no separate terms")
        if not REVISION.fullmatch(entry.get("revision", "")):
            errors.append(f"{label}: revision is not a pinned 40-character commit")
        for file in entry.get("files", []):
            if entry.get("revision", "?") not in file.get("url", ""):
                errors.append(f"{label}: {file.get('path')} is not downloaded from the pinned revision")
    return errors


def mac_catalog_errors(document: dict) -> list[str]:
    """Mac MLX conversions never carry separate terms; every hop of the lineage must be permissive."""
    errors = []
    seen: set[str] = set()
    for entry in document.get("entries", []):
        label = f"Mac catalog {entry.get('repo', '?')}"
        if entry.get("repo") in seen:
            errors.append(f"{label}: duplicate repo")
        seen.add(entry.get("repo"))
        hops = [("conversion", entry), *((f"base {base.get('repo')}", base) for base in entry.get("bases", []))]
        if len(hops) < 2:
            errors.append(f"{label}: no declared base")
        for hop, record in hops:
            problem = licence_problem(record.get("license"), entry.get("role", ""), None)
            if problem:
                errors.append(f"{label}: {hop}: {problem}")
            if not REVISION.fullmatch(record.get("revision", "")):
                errors.append(f"{label}: {hop}: revision is not a pinned 40-character commit")
    return errors


def manifest_errors(document: dict) -> list[str]:
    errors = []
    policies = document.get("licensePolicies", {})
    for entry in [*document.get("artifacts", []), *document.get("vlmRepos", [])]:
        label = f"manifest {entry.get('id') or entry.get('repo')}"
        key = entry.get("license")
        policy = policies.get(key)
        if policy is None:
            errors.append(f"{label}: licence {key!r} has no entry in licensePolicies")
            continue
        problem = licence_problem(key, entry.get("role", ""), policy.get("termsRequired"))
        if problem:
            errors.append(f"{label}: {problem}")
        if not REVISION.fullmatch(entry.get("revision", "")):
            errors.append(f"{label}: revision is not a pinned 40-character commit")
    return errors


def pinned_repositories(shared: dict, mac: dict, manifest: dict) -> dict[tuple[str, str], tuple[str, str | None]]:
    """Every (repository, revision) with its recorded licence and the upstream that conversion derives from."""
    pinned: dict[tuple[str, str], tuple[str, str | None]] = {}

    def add(repo: object, revision: object, licence: object, upstream: object = None) -> None:
        if isinstance(repo, str) and isinstance(revision, str) and REVISION.fullmatch(revision):
            pinned.setdefault((repo, revision), (normalize(licence), upstream if isinstance(upstream, str) and upstream != repo else None))

    for entry in shared.get("entries", []):
        add(entry.get("repo"), entry.get("revision"), entry.get("license"), entry.get("upstream"))
    for entry in mac.get("entries", []):
        bases = entry.get("bases", [])
        add(entry.get("repo"), entry.get("revision"), entry.get("license"), bases[0].get("repo") if bases else None)
        for base in bases:
            add(base.get("repo"), base.get("revision"), base.get("license"))
    for entry in [*manifest.get("artifacts", []), *manifest.get("vlmRepos", [])]:
        add(entry.get("repo"), entry.get("revision"), entry.get("license"))
    return pinned


def fetch_card_licence(repo: str, revision: str | None) -> str | None:
    """The licence on a repository's card at one revision (the latest when None), or None when the card has none."""
    url = f"{API}/{repo}" if revision is None else f"{API}/{repo}/revision/{revision}"
    for attempt in range(5):
        try:
            with urllib.request.urlopen(url, timeout=60) as response:
                data = json.load(response)
            break
        except urllib.error.HTTPError as error:
            if error.code != 429 or attempt == 4:
                raise
            time.sleep(60)
    if revision is not None and data.get("sha") != revision:
        raise ValueError(f"answered with revision {data.get('sha')}")
    card = data.get("cardData") or {}
    if isinstance(card.get("license"), str):
        return normalize(card["license"])
    return next((tag.split(":", 1)[1].lower() for tag in data.get("tags", []) if tag.startswith("license:")), None)


def online_errors(
    pinned: dict[tuple[str, str], tuple[str, str | None]],
    fetch: Callable[[str, str | None], str | None] = fetch_card_licence,
) -> list[str]:
    """Mismatches between recorded licences and the cards. A conversion whose card has no licence field is
    judged by its upstream's latest card instead; a card with none at all is reported."""
    errors = []
    for (repo, revision), (recorded, upstream) in sorted(pinned.items()):
        label = f"{repo}@{revision[:8]}"
        try:
            card = fetch(repo, revision)
            source = "card"
            if card is None and upstream:
                card, source = fetch(upstream, None), f"upstream {upstream}"
        except (urllib.error.URLError, OSError, ValueError) as error:
            errors.append(f"{label}: could not read the card ({error})")
            continue
        if repo in REVIEWED_CARD_GAPS:
            continue
        if card is None:
            errors.append(f"{label}: the card has no licence field (recorded {recorded})")
        elif card != recorded:
            errors.append(f"{label}: {source} says {card}, catalog records {recorded}")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--shared-catalog", type=Path, default=SHARED_CATALOG)
    parser.add_argument("--mac-catalog", type=Path, default=MAC_CATALOG)
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--online", action="store_true", help="also confirm each card's licence on huggingface.co")
    args = parser.parse_args()
    try:
        shared, mac, manifest = (json.loads(path.read_text(encoding="utf-8")) for path in (args.shared_catalog, args.mac_catalog, args.manifest))
    except (OSError, ValueError) as error:
        print(f"ERROR: unreadable catalog: {error}")
        return 1
    errors = [*shared_catalog_errors(shared), *mac_catalog_errors(mac), *manifest_errors(manifest)]
    pinned = pinned_repositories(shared, mac, manifest)
    if args.online:
        errors.extend(online_errors(pinned))
    for error in errors:
        print(f"ERROR: {error}")
    if errors:
        return 1
    total = len(shared.get("entries", [])) + len(mac.get("entries", [])) + len(manifest.get("artifacts", [])) + len(manifest.get("vlmRepos", []))
    mode = f"cards confirmed for {len(pinned)} repositories" if args.online else "recorded licences only"
    print(f"Model catalog licences OK: {total} entries ({mode}).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
