#!/usr/bin/env python3
"""Small offline parser tests for dependency_inventory.py."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import dependency_inventory as inventory


class DependencyInventoryTests(unittest.TestCase):
    def test_empty_cargo_output_reports_parser_failure(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "No Cargo packages"):
            inventory.parse_tree_output("unexpected output")

    def test_cargo_tree_deduplicates_packages_and_unions_features(self) -> None:
        rows = inventory.parse_tree_output(
            "fileid-engine v0.1.2 (C:\\repo\\engine)|default,ml\n"
            "ring v0.17.14|alloc,default\n"
            "ring v0.17.14|alloc,default,dev_urandom_fallback (*)\n"
            "fileid-rt-macros v0.1.0 (proc-macro) (C:\\repo\\macros)|\n"
        )
        self.assertEqual(set(rows), {"fileid-engine@0.1.2", "ring@0.17.14", "fileid-rt-macros@0.1.0"})
        self.assertEqual(rows["ring@0.17.14"]["features"], ["alloc", "default", "dev_urandom_fallback"])
        self.assertEqual(rows["fileid-rt-macros@0.1.0"]["features"], [])

    def test_cargo_lock_count_distinguishes_source_duplicate_rows(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "Cargo.lock"
            path.write_text(
                'version = 4\n[[package]]\nname="sample"\nversion="1.0.0"\n'
                'source="registry+https://github.com/rust-lang/crates.io-index"\n'
                '[[package]]\nname="sample"\nversion="1.0.0"\nsource="git+https://example.invalid/sample"\n',
                encoding="utf-8",
            )
            result = inventory.lock_inventory(path)
        self.assertEqual(result["entries"], 2)
        self.assertEqual(result["versions"], {"sample@1.0.0"})

    def test_nuget_lock_summary_separates_projects_and_packages(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "packages.lock.json"
            path.write_text(json.dumps({"dependencies": {"net10/win-x64": {
                "Runtime": {"type": "Direct", "resolved": "1.2"},
                "BuildTool": {"type": "Transitive", "resolved": "2.3"},
                "FileID.Project": {"type": "Project"},
            }}}), encoding="utf-8")
            result = inventory.package_lock_summary(path)
        self.assertEqual(result[0]["counts"], {"Direct": 1, "Transitive": 1, "Project": 1})
        self.assertEqual(result[0]["names"]["Direct"], ["Runtime@1.2"])

    def test_support_only_subtracts_the_union_of_target_release_graphs(self) -> None:
        all_edges = {name: {"name": name} for name in ("shared", "win", "linux", "test")}
        result = inventory.support_only_packages(
            all_edges,
            [{"shared": {}, "win": {}}, {"shared": {}, "linux": {}}],
        )
        self.assertEqual(set(result), {"test"})

    def test_product_roots_and_owned_crate_source_are_present(self) -> None:
        self.assertEqual(len(inventory.owned_crates()), 18)
        self.assertEqual({kind for _, _, _, kind in inventory.RUST_ROOTS}, {"engine", "cli", "tui", "linux", "store"})
        self.assertIn(("Windows ARM64", "aarch64-pc-windows-msvc"), inventory.TARGETS)

    def test_license_registry_keeps_bundled_notice_details(self) -> None:
        rows = inventory.license_components()
        self.assertTrue(any(row["id"] == "llama.cpp" for row in rows))
        coverage = next(row for row in rows if row["id"] == "Microsoft.CodeCoverage")
        self.assertEqual(coverage["version"], "17.14.2")
        mlx = next(row for row in rows if row["id"] == "mlx-swift")
        details = inventory.license_distribution(mlx)
        self.assertIn("mlx (MIT", details)
        self.assertIn("MIT.txt", details)


if __name__ == "__main__":
    unittest.main(verbosity=2)
