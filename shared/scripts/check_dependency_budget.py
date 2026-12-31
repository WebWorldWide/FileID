"""Compare all tracked Cargo, NuGet and Swift package resolutions with the reviewed budget."""
import argparse
import difflib
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
BUDGET = ROOT / "shared/licenses/dependency-budget.tsv"


def packages(path):
    text = path.read_text(encoding="utf-8-sig")
    if path.name == "Cargo.lock":
        for p in tomllib.loads(text)["package"]:
            if "source" in p:
                yield (p["name"], p["version"], p["source"], p.get("checksum", ""))
    elif path.name == "packages.lock.json":
        for target, resolved in json.loads(text)["dependencies"].items():
            for name, p in resolved.items():
                if p["type"] != "Project":
                    yield (name, p["resolved"], target, p["type"], p.get("contentHash", ""))
    elif path.name == "Package.resolved":
        for pin in json.loads(text)["pins"]:
            state = pin["state"]
            yield (pin["identity"], state.get("version", ""), pin["location"], state["revision"])
    else:
        raise ValueError(f"Unexpected lockfile {path.name}")


def render(root, files):
    lines = ["lockfile\texternal name/version pairs\tresolution SHA-256"]
    for name in sorted(files):
        entries = sorted(packages(root / name))
        count = len({row[:2] for row in entries})
        payload = json.dumps(entries, separators=(",", ":")).encode("utf-8")
        lines.append(f"{name}\t{count}\t{hashlib.sha256(payload).hexdigest()}")
    if len(lines) == 1:
        raise ValueError("No tracked lockfiles found")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="Update the budget after reviewing the lockfile diff")
    args = parser.parse_args()
    result = subprocess.run(
        ["git", "ls-files", "-z", "--", "Cargo.lock", "*/Cargo.lock", "packages.lock.json",
         "*/packages.lock.json", "Package.resolved", "*/Package.resolved"],
        cwd=ROOT, stdout=subprocess.PIPE, check=True,
    )
    files = result.stdout.decode("utf-8").rstrip("\0").split("\0") if result.stdout else []
    actual = render(ROOT, files)
    if args.write:
        BUDGET.write_text(actual, encoding="utf-8", newline="\n")
        return 0
    expected = BUDGET.read_text(encoding="utf-8")
    if actual != expected:
        sys.stderr.writelines(difflib.unified_diff(expected.splitlines(True), actual.splitlines(True),
                                                  "reviewed budget", "current locks", n=0))
        print("Review package and source changes before updating the budget. See DEPENDENCY-INVENTORY.md.",
              file=sys.stderr)
        return 1
    print(f"Dependency budget matches {len(files)} tracked lockfiles.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
