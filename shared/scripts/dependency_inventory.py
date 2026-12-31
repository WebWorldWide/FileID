#!/usr/bin/env python3
"""Generate an offline inventory of FileID's locked and release dependency graphs."""

from __future__ import annotations

import argparse
from collections import defaultdict
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[2]
REPORT = ROOT / "shared/docs/DEPENDENCY-INVENTORY.md"
TREE_LINE = re.compile(r"^(?P<name>[A-Za-z0-9_.+-]+) v(?P<version>[^\s|]+)(?: \([^|]*\))?\|(?P<features>.*)$")
LOCAL_CRATES = ROOT / "shared/crates"

TARGETS = (
    ("Windows x64", "x86_64-pc-windows-msvc"),
    ("Windows ARM64", "aarch64-pc-windows-msvc"),
    ("Linux x64", "x86_64-unknown-linux-gnu"),
    ("Linux ARM64", "aarch64-unknown-linux-gnu"),
    ("macOS x64", "x86_64-apple-darwin"),
    ("macOS ARM64", "aarch64-apple-darwin"),
)

RUST_ROOTS = (
    ("Engine", ROOT / "platforms/windows/src/engine/Cargo.toml", "all", "engine"),
    ("Portable database", ROOT / "shared/crates/fileid-store/Cargo.toml", "all", "store"),
    ("CLI", ROOT / "platforms/cli/Cargo.toml", "all", "cli"),
    ("TUI", ROOT / "platforms/tui/Cargo.toml", "all", "tui"),
    ("GTK app", ROOT / "platforms/linux/src/app/Cargo.toml", "linux", "linux"),
)

CARGO_LOCKS = (
    ("Engine / Windows and Apple engine", ROOT / "platforms/windows/src/engine/Cargo.lock"),
    ("Portable database", ROOT / "shared/crates/fileid-store/Cargo.lock"),
    ("CLI", ROOT / "platforms/cli/Cargo.lock"),
    ("TUI", ROOT / "platforms/tui/Cargo.lock"),
    ("GTK app", ROOT / "platforms/linux/Cargo.lock"),
)

PLATFORM_NOTES = (
    ("macOS", "SwiftUI, Foundation, ImageIO, Vision, PDFKit, AVFoundation, VideoToolbox, Metal/MLX and system SQLite3 are OS/framework services; the app bundle includes the shared Rust engine and FileIDAppleKit adapter."),
    ("Windows", "WinUI 3 / Windows App SDK is a package/runtime; Windows.Media.Ocr, Windows.Data.Pdf, Media Foundation, WIC and shell APIs are OS services. The app links the in-house SQLite DLL built from the engine's vendored amalgamation. Windows SDK BuildTools and WiX are build/package tools."),
    ("Linux", "GTK4/libadwaita/GLib/GIO are dynamically linked system libraries or platform-runtime contents. Flatpak uses the GNOME runtime; AppImage carries replaceable shared libraries. GStreamer is loaded dynamically when present, and is not a Rust package dependency."),
)


def cargo_tree(manifest: Path, target: str, edges: str, extra: tuple[str, ...] = (), all_targets: bool = False) -> dict:
    command = ["cargo", "tree", "--locked", "--offline", "--manifest-path", str(manifest)]
    command.extend(("--all-targets",) if all_targets else ("--target", target))
    command.extend(("--edges", edges, "--format", "{p}|{f}", "--prefix", "none", *extra))
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
    if result.returncode:
        detail = (result.stderr or result.stdout).strip()
        raise RuntimeError(f"Offline dependency query failed for {manifest.name} / {target}: {detail}")
    return parse_tree_output(result.stdout)


def parse_tree_output(text: str) -> dict:
    packages: dict[str, dict] = {}
    for line in text.splitlines():
        match = TREE_LINE.match(line.strip())
        if not match:
            continue
        key = f"{match['name']}@{match['version']}"
        features = sorted({part.strip().removesuffix(" (*)") for part in match["features"].split(",") if part.strip() and part.strip() != "(*)"})
        row = packages.setdefault(key, {"name": match["name"], "version": match["version"], "features": set()})
        row["features"].update(features)
    if not packages:
        raise RuntimeError("No Cargo packages parsed from cargo tree output")
    for row in packages.values():
        row["features"] = sorted(row["features"])
    return packages


def lock_inventory(path: Path) -> dict:
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    packages = data.get("package", [])
    keys = {f"{p['name']}@{p['version']}" for p in packages}
    return {"entries": len(packages), "versions": keys}


def owned_crates() -> dict[str, dict]:
    rows = {}
    for manifest in sorted(LOCAL_CRATES.glob("*/Cargo.toml")):
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        package = data["package"]
        rows[package["name"]] = {
            "version": package.get("version", "?"),
            "license": package.get("license", "NOASSERTION"),
            "dependencies": len(data.get("dependencies", {})),
            "manifest": manifest.relative_to(ROOT).as_posix(),
        }
    return rows


def package_lock_summary(path: Path) -> list[dict]:
    data = json.loads(path.read_text(encoding="utf-8"))
    rows = []
    for target, packages in data.get("dependencies", {}).items():
        kinds: dict[str, int] = defaultdict(int)
        names: dict[str, list[str]] = defaultdict(list)
        for name, item in packages.items():
            kind = item.get("type", "Unknown")
            kinds[kind] += 1
            names[kind].append(f"{name}@{item.get('resolved', 'project')}")
        rows.append({"target": target, "counts": dict(kinds), "names": {k: sorted(v) for k, v in names.items()}})
    return rows


def support_only_packages(all_edges: dict, normal_graphs: list[dict]) -> dict:
    normal_union = set().union(*(set(graph) for graph in normal_graphs))
    return {key: package for key, package in all_edges.items() if key not in normal_union}


def swift_summary() -> dict:
    data = json.loads((ROOT / "platforms/apple/Package.resolved").read_text(encoding="utf-8"))
    pins = data.get("pins", [])
    package_swift = (ROOT / "platforms/apple/Package.swift").read_text(encoding="utf-8")
    direct = re.findall(r'\.package\(url:\s*"([^"]+)"\s*,\s*exact:\s*"([^"]+)"\)', package_swift)
    return {"pins": pins, "direct": direct, "transitive": max(0, len(pins) - len(direct))}


def license_components() -> list[dict]:
    data = json.loads((ROOT / "shared/licenses/components.json").read_text(encoding="utf-8"))
    props = ET.parse(ROOT / "platforms/windows/Directory.Packages.props").getroot()
    properties = {node.tag.rsplit("}", 1)[-1]: (node.text or "").strip() for node in props.iter() if len(node) == 0 and node.text}
    versions = {
        package.attrib.get("Include"): package.attrib.get("Version", "")
        for package in props.iter()
        if package.tag.rsplit("}", 1)[-1] == "PackageVersion"
    }
    rows = []
    for category in ("swift", "nuget", "native"):
        for component in data.get(category, []):
            row = dict(component)
            row["registry_category"] = category
            package_version = versions.get(row.get("id"))
            if package_version:
                row["version"] = package_version
            variable = re.fullmatch(r"\$\(([^)]+)\)", row.get("version", ""))
            if variable:
                row["version"] = properties.get(variable.group(1), row["version"])
            if "platforms" not in row:
                row["platforms"] = {"swift": ["macos"], "nuget": ["windows"], "native": ["platform-specific"]}[category]
            rows.append(row)
    return rows


def license_distribution(component: dict) -> str:
    parts = [component.get("distribution", "")]
    bundled = component.get("bundled", [])
    if bundled:
        parts.append("bundles: " + "; ".join(bundled))
    notices = component.get("noticeFiles", [])
    texts = component.get("texts", [])
    if notices:
        parts.append("notices: " + ", ".join(notices))
    if texts:
        parts.append("license texts: " + ", ".join(texts))
    if component.get("dynamicLink"):
        parts.append("dynamic link")
    return " · ".join(part for part in parts if part)


def rust_inventory() -> tuple[list[dict], dict, list[dict]]:
    owned = owned_crates()
    rows = []
    support_rows = []
    for title, manifest, target_group, kind in RUST_ROOTS:
        selected = [t for t in TARGETS if target_group == "all" or t[1].startswith("x86_64-unknown-linux") or t[1].startswith("aarch64-unknown-linux")]
        extra: tuple[str, ...] = ("--features", "apple-adapters") if kind == "engine" and target_group == "all" else ()
        normal_by_target = {}
        for host, target in selected:
            per_target_extra: tuple[str, ...] = ("--features", "apple-adapters") if kind == "engine" and target.endswith("apple-darwin") else ()
            normal_by_target[host] = cargo_tree(manifest, target, "normal", per_target_extra)
        all_edges = cargo_tree(manifest, "all", "all", extra, all_targets=True)
        support_only = support_only_packages(all_edges, list(normal_by_target.values()))
        support_local = [p for p in support_only.values() if p["name"] in owned or p["name"] in {"fileid-engine", "fileid-cli", "fileid-tui", "fileid-linux"}]
        support_rows.append({
            "root": title,
            "packages": sorted(f"{p['name']}@{p['version']}" for p in support_only.values()),
            "owned": len(support_local),
            "third_party": len(support_only) - len(support_local),
        })
        for host, target in selected:
            per_target_extra: tuple[str, ...] = ("--features", "apple-adapters") if kind == "engine" and target.endswith("apple-darwin") else ()
            normal = normal_by_target[host]
            linked = cargo_tree(manifest, target, "normal,no-proc-macro", per_target_extra)
            local = [p for p in linked.values() if p["name"] in owned or p["name"] in {"fileid-engine", "fileid-cli", "fileid-tui", "fileid-linux"}]
            third_party = [p for p in linked.values() if p not in local]
            root_name = next(iter(normal.values()))["name"]
            root_features = next(iter(normal.values()))["features"]
            rows.append({
                "root": title,
                "target": host,
                "triple": target,
                "root_name": root_name,
                "features": root_features,
                "normal_count": len(normal),
                "linked_count": len(linked),
                "owned_linked": len(local),
                "third_party_linked": len(third_party),
                "third_party": sorted(p["name"] for p in third_party),
                "graph": normal,
            })
    return rows, owned, support_rows


def md_cell(text: str) -> str:
    return str(text).replace("|", "\\|").replace("\n", " ")


def render_report() -> str:
    root_rows, owned, support_rows = rust_inventory()
    locks = [(name, lock_inventory(path)) for name, path in CARGO_LOCKS]
    lock_union = set().union(*(item["versions"] for _, item in locks))
    win_app_lock = package_lock_summary(ROOT / "platforms/windows/src/FileID.App/packages.lock.json")
    # Path ordering depends on the host. Keep the same inventory on NTFS and Linux.
    win_lock_paths = sorted(
        (ROOT / "platforms/windows").rglob("packages.lock.json"),
        key=lambda p: (p.as_posix().casefold(), p.as_posix()),
    )
    other_windows_locks = [(p.relative_to(ROOT).as_posix(), package_lock_summary(p)) for p in win_lock_paths if p.name == "packages.lock.json" and p != ROOT / "platforms/windows/src/FileID.App/packages.lock.json"]
    swift = swift_summary()
    components = license_components()

    out = [
        "# Dependency inventory (generated)",
        "",
        "Generated by [`shared/scripts/dependency_inventory.py`](../scripts/dependency_inventory.py) using only checked-in manifests/locks and offline `cargo tree --locked` queries. This records resolved release dependency closures and manifest-level platform exceptions; it does not claim that a crate's code survives linker dead stripping or that a package file is present in a built installer.",
        "",
        "## Scope and method",
        "",
        "- Cargo lock totals include optional, build and test dependencies. Release closures use `cargo tree --edges normal --locked --offline`; the linked-column estimate uses `normal,no-proc-macro` and excludes procedural macro crates. A support-only count subtracts the normal graph from `cargo tree --edges all`, showing packages reachable only through build/dev/test edges. These are resolution graphs, not binary symbol/link-map proof.",
        "- A `Cargo.lock` version is counted as `name@version`; source-distinct copies of the same name/version are not separately displayed in the union. Each root is queried with Cargo's default feature behavior. The macOS engine query additionally enables `apple-adapters` as `assemble_app.sh` does. GTK and engine are separate release binaries.",
        "- macOS release assembly does not pass `--target`; its shipped architecture follows the build host. The x64/ARM64 rows here are target-filter comparisons, not a claim that the app is universal or that both are release builds from one host.",
        "- Windows .NET rows come from the checked-in NuGet lockfiles. The App project's XAML target explicitly removes WebView2 assets from output/publish, so its NuGet lock entry is reported as resolved-but-excluded. BuildTools, WiX and test packages are not runtime payloads.",
        "- macOS Swift rows come from `Package.swift` and `Package.resolved`. System frameworks and OS services are listed separately because they are not SwiftPM packages.",
        "",
        "## Rust lockfiles and release closures",
        "",
        "### Lockfile totals",
        "",
        "| Product lockfile | Locked package entries | Unique name/version pairs |",
        "|---|---:|---:|",
    ]
    for name, item in locks:
        out.append(f"| {md_cell(name)} | {item['entries']} | {len(item['versions'])} |")
    out.extend([
        f"| **Union of product lockfiles** | — | **{len(lock_union)}** |",
        "",
        "The standalone lockfiles under `shared/crates/` and `shared/bench/` are excluded; they belong to isolated crate/benchmark workspaces, not the application release roots.",
        "",
        "### Target graph counts",
        "",
        "| Release root | Target | Active root features | Normal graph packages | Non-proc-macro packages | FileID-owned in linked graph | Third-party in linked graph |",
        "|---|---|---|---:|---:|---:|---:|",
    ])
    for row in root_rows:
        features = ", ".join(row["features"]) or "(none)"
        out.append(f"| {row['root']} | {row['target']} | `{md_cell(features)}` | {row['normal_count']} | {row['linked_count']} | {row['owned_linked']} | {row['third_party_linked']} |")
    out.extend([
        "",
        "### Rust build/dev/test-only packages",
        "",
        "These package IDs appear in Cargo's `--all-targets --edges all` graph but not in the union of normal release graphs for that root. This includes test-only dependencies and native build helpers across its declared target set; shared package versions that also occur in a normal graph are intentionally not repeated as support-only.",
        "",
        "| Release root / target | Support-only package IDs |",
        "|---|---|",
    ])
    for row in support_rows:
        names = ", ".join(f"`{name}`" for name in row["packages"]) or "—"
        out.append(f"| {row['root']} ({row['owned']} owned / {row['third_party']} third-party) | {names} |")

    out.extend([
        "",
        "### Active feature differences",
        "",
        "- The engine's default release set is `audio`, `http`, `ml`, `model-catalog`, `own-pdf`, and `own-video`; `apple-adapters` is additionally requested for the macOS app-hosted engine.",
        "- CLI and TUI build the engine library with default features disabled and only `http` enabled. Their `scan --models` route spawns the separate full-feature engine binary.",
        "- GTK builds the app's engine library with `model-catalog` only; `platforms/linux/build/build.sh` builds the separate engine binary with its defaults.",
        "- `own-llm` is optional and absent from the default graph. `fileid-llm` is an in-house crate, but the current release default still uses the separately packaged llama.cpp runtime for the covered generation routes.",
        "- `windows` crate features and `libc` vary by target: the Windows closure includes Win32/WinRT APIs, Unix targets include `libc`; the TUI adds terminal console/security calls on Windows.",
        "",
        "### Rust package names and enabled features",
        "",
        "The following section records the union of packages in normal release graphs. Package feature lists are the union Cargo reports across the listed roots/targets; lockfiles pin package versions but do not record this active feature set.",
        "",
    ])
    feature_union: dict[tuple[str, str], set[str]] = defaultdict(set)
    for row in root_rows:
        for package in row["graph"].values():
            key = (package["name"], package["version"])
            feature_union[key].update(package["features"])
    for (name, version), active in sorted(feature_union.items()):
        features = ", ".join(sorted(active)) or "—"
        out.append(f"- `{name} {version}` — {md_cell(features)}")

    out.extend([
        "",
        "## FileID-owned crates",
        "",
        f"The `shared/crates/` source tree contains **{len(owned)}** owned crates. They are first-party FileID code and must not be counted as third-party dependencies.",
        "",
        "| Crate | Version | Declared license | Manifest dependency entries |",
        "|---|---|---|---:|",
    ])
    for name, item in sorted(owned.items()):
        out.append(f"| `{name}` | {item['version']} | {item['license']} | {item['dependencies']} |")

    out.extend([
        "",
        "## Windows managed packages",
        "",
        "### FileID.App lock by target",
        "",
        "| TFM / RID lock group | Direct | Transitive | Project | Resolved packages |",
        "|---|---:|---:|---:|---|",
    ])
    for row in win_app_lock:
        counts = row["counts"]
        packages = sorted(row["names"].get("Direct", []) + row["names"].get("Transitive", []))
        out.append(f"| `{row['target']}` | {counts.get('Direct', 0)} | {counts.get('Transitive', 0)} | {counts.get('Project', 0)} | {', '.join(f'`{p}`' for p in packages) or '—'} |")
    out.extend([
        "",
        "`Microsoft.WindowsAppSDK` is the managed/native WinUI runtime dependency. `Microsoft.Windows.SDK.BuildTools` is a build tool. `Microsoft.Web.WebView2` remains transitive in the lock graph, but `FileID.App.csproj` removes its assemblies/loaders from output and publish and packaging verifies they are absent. The App lock expresses one TFM with x64 and ARM64 RID groups; architecture-specific native files are additionally built/staged by the SQLite and engine projects.",
        "",
        "### Other NuGet locks",
        "",
        "These are nested project subgraphs or build/test/installer tooling. `FileID.Theme` is an app library subgraph already represented in the app lock above, not a separate shipped application:",
    ])
    for path, groups in other_windows_locks:
        descriptions = []
        for group in groups:
            counts = group["counts"]
            descriptions.append(f"{group['target']}: {sum(counts.values())} entries ({counts.get('Direct', 0)} direct, {counts.get('Transitive', 0)} transitive, {counts.get('Project', 0)} project)")
        out.append(f"- `{path}` — " + "; ".join(descriptions or ["no resolved packages"]))

    out.extend([
        "",
        "## Apple Swift packages",
        "",
        f"`Package.swift` declares {len(swift['direct'])} direct remote packages; `Package.resolved` pins {len(swift['pins'])} packages ({swift['transitive']} transitive pins).",
        "",
        "| Pin | Version | Revision |",
        "|---|---|---|",
    ])
    for pin in sorted(swift["pins"], key=lambda p: p["identity"]):
        state = pin.get("state", {})
        out.append(f"| `{pin['identity']}` | {state.get('version', '—')} | `{state.get('revision', '—')}` |")
    out.extend([
        "",
        "The app's Apple framework dependencies include SwiftUI, Foundation, ImageIO, Vision, PDFKit, AVFoundation/VideoToolbox, Metal and CryptoKit; engine-side Apple adapters use the FileIDAppleKit dynamic library. These are OS/platform APIs rather than third-party packages. The app reads SQLite through system `SQLite3`; the Rust engine uses the in-house `fileid-sqlite` amalgamation.",
        "",
        "## OS services and platform bindings",
        "",
    ])
    for platform, detail in PLATFORM_NOTES:
        out.append(f"- **{platform}:** {detail}")

    out.extend([
        "",
        "## Licensing and distribution exceptions",
        "",
        f"The component registry is [`shared/licenses/components.json`](../licenses/components.json); it contains {len(components)} Swift, NuGet and native component records and is broader than Cargo/package graphs because it includes bundled assets, generated tables, runtimes and platform libraries. Model weights and model terms are separately inventoried in [`MODELS.md`](MODELS.md) and are downloaded artifacts, not linked software packages.",
        "",
        "| Registry class | Component | Version | License | Platforms | Distribution exception / reason |",
        "|---|---|---|---|---|---|",
    ])
    for component in components:
        distribution = license_distribution(component)
        out.append(f"| {component.get('registry_category', 'unknown')} | `{component.get('id', 'unknown')}` | {md_cell(component.get('version', '—'))} | {md_cell(component.get('license', 'NOASSERTION'))} | {', '.join(component.get('platforms', []))} | {md_cell(distribution)} |")
    out.extend([
        "",
        "### Reviewed exceptions to a single-license/fully-static assumption",
        "",
        "- SQLite is public-domain upstream code; FileID compiles the same vendored 3.54.1 amalgamation into Rust and the Windows app's `e_sqlite3.dll`.",
        "- GTK4/libadwaita and their native dependencies are LGPL libraries provided by the Linux runtime/distro or replaceable AppImage shared objects. FileID's Rust bindings are separate MIT-licensed crates.",
        "- llama.cpp is MIT-licensed, pinned b12774, and packaged for Windows/Linux. Its included third-party headers/components and license notices are staged separately; the Linux build patches outbound HTTP out.",
        "- FFmpeg/OpenH264 is a development-only optional runtime under LGPL/BSD notices and is explicitly not part of release artifacts pending codec/patent clearance; packaging scripts fail closed for release mode.",
        "- Fonts use OFL-1.1 and ship with their license text. Embedded Adobe glyph/CMap data and Unicode tables retain their respective BSD/Unicode notices even though they are compiled into FileID-owned PDF code.",
        "- Apple MLX and its transitive Swift packages remain third-party runtime code. Apple OS frameworks, Windows APIs, C/C++ toolchains, WiX, test SDKs, and test-only dependencies are not app runtime payloads.",
        "- Default model weights are separate artifacts with model-specific licenses; Gemma remains opt-in behind its terms. Model license status does not change the code dependency counts above.",
        "",
        "## Dependency review and CI",
        "",
        "The [budget](../licenses/dependency-budget.tsv) fixes the number of distinct external name/version pairs for each tracked Cargo, NuGet and Swift lockfile. The resolution digest also covers package substitutions, registry or repository changes, recorded checksums and NuGet target groups. Test and tool locks have separate rows. A change in either direction requires a reviewable budget diff. Local path dependencies and framework services remain outside this count.",
        "",
        "Keep rustls, its TLS provider and trust adapters maintained upstream. Review the vendored SQLite amalgamation separately from Cargo updates. Retain the OS services and build toolchains listed above as explicit exceptions. Review runtime payloads and model licenses separately. The regular llama.cpp option and the offline in-process engine have different payloads.",
        "",
        "Run `python -B shared/scripts/check_dependency_budget.py` in a Git checkout. For an intentional change, inspect each lock diff, document the reason and size impact, refresh the inventory and notices, then use `--write` and commit the updated budget. Repository policy checks the budget and generated notices. Packaging CI checks the Flatpak source list. [Local artifact measurements](WINDOWS_BASELINE.md) apply only to the indicated builds.",
        "",
        "## Reproduction",
        "",
        "From the repository root, with Cargo and Python 3 available. Cargo is forced offline and `--locked`; this performs dependency graph resolution only and does not compile or download packages.",
        "",
        "```powershell",
        "python -B shared/scripts/dependency_inventory.py --output shared/docs/DEPENDENCY-INVENTORY.md",
        "python -B shared/scripts/dependency_inventory.py --check --output shared/docs/DEPENDENCY-INVENTORY.md",
        "python -B shared/scripts/test_dependency_inventory.py",
        "```",
        "",
        "The Rust target rows are source-derived resolution queries, not proof of native builds or package contents. The Windows and Linux hosted workflows and native Apple build remain authoritative for compile/package validation. No model weights, runtime archives, system libraries or private libraries are downloaded by this inventory.",
        "",
    ])
    return "\n".join(out)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=REPORT, help="report path (default: shared/docs/DEPENDENCY-INVENTORY.md)")
    parser.add_argument("--check", action="store_true", help="fail unless the existing report matches the generated output")
    args = parser.parse_args(argv)
    report = render_report()
    output = args.output if args.output.is_absolute() else ROOT / args.output
    if args.check:
        existing = output.read_text(encoding="utf-8") if output.exists() else ""
        if existing != report:
            print(f"Dependency inventory is stale: {output.relative_to(ROOT)}", file=sys.stderr)
            return 1
        print(f"Dependency inventory matches {output.relative_to(ROOT)}")
        return 0
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(report, encoding="utf-8", newline="\n")
    print(f"Wrote {output.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, tomllib.TOMLDecodeError, json.JSONDecodeError) as error:
        print(error, file=sys.stderr)
        raise SystemExit(1)
