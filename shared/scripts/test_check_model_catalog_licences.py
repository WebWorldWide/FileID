#!/usr/bin/env python3
import copy
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_model_catalog_licences as checker  # noqa: E402

REVISION = "a" * 40
OTHER_REVISION = "b" * 40

SHARED_ENTRY = {
    "id": "model_q4",
    "role": "vision",
    "license": "Apache-2.0",
    "termsRequired": False,
    "repo": "Qwen/Model-GGUF",
    "upstream": "Qwen/Model",
    "revision": REVISION,
    "files": [{"path": "m.gguf", "url": f"https://huggingface.co/Qwen/Model-GGUF/resolve/{REVISION}/m.gguf"}],
}
MAC_ENTRY = {
    "repo": "mlx-community/Model-4bit",
    "revision": REVISION,
    "license": "apache-2.0",
    "role": "text",
    "bases": [{"repo": "Org/Model", "revision": OTHER_REVISION, "license": "apache-2.0"}],
}
MANIFEST = {
    "licensePolicies": {"MIT": {"termsRequired": False}, "Gemma": {"termsRequired": True}},
    "artifacts": [{"id": "face", "repo": "Org/Face", "revision": REVISION, "license": "MIT"}],
    "vlmRepos": [],
}


def shared_with(**changes) -> dict:
    return {"entries": [{**copy.deepcopy(SHARED_ENTRY), **changes}]}


class LicenceProblemTests(unittest.TestCase):
    def test_permissive_licences_pass_in_any_letter_case(self):
        for name in ("Apache-2.0", "apache-2.0", "MIT", "BSD-3-Clause", "bsd-2-clause"):
            self.assertIsNone(checker.licence_problem(name, "text", False), name)

    def test_missing_and_unlisted_licences_fail(self):
        for name in (None, "", "cc-by-nc-4.0", "llama3.1", "other", "gpl-3.0"):
            self.assertIsNotNone(checker.licence_problem(name, "text", False), name)

    def test_cc_by_is_allowed_for_data_only_entries(self):
        self.assertIsNone(checker.licence_problem("cc-by-4.0", "dataset", False))
        self.assertIsNotNone(checker.licence_problem("cc-by-4.0", "text", False))

    def test_gemma_passes_only_when_its_terms_are_required(self):
        self.assertIsNone(checker.licence_problem("Gemma", "vision", True))
        self.assertIsNotNone(checker.licence_problem("Gemma", "vision", False))
        self.assertIsNotNone(checker.licence_problem("Gemma", "vision", None))


class CatalogErrorTests(unittest.TestCase):
    def test_a_clean_shared_catalog_has_no_errors(self):
        self.assertEqual(checker.shared_catalog_errors(shared_with()), [])

    def test_gemma_without_terms_required_is_rejected(self):
        errors = checker.shared_catalog_errors(shared_with(license="Gemma", termsRequired=False))
        self.assertTrue(any("termsRequired" in error for error in errors), errors)

    def test_gemma_with_terms_required_is_accepted(self):
        self.assertEqual(checker.shared_catalog_errors(shared_with(license="Gemma", termsRequired=True)), [])

    def test_terms_required_on_a_permissive_licence_is_rejected(self):
        errors = checker.shared_catalog_errors(shared_with(termsRequired=True))
        self.assertTrue(any("no separate terms" in error for error in errors), errors)

    def test_an_unpinned_revision_is_rejected(self):
        errors = checker.shared_catalog_errors(shared_with(revision="main"))
        self.assertTrue(any("pinned" in error for error in errors), errors)

    def test_a_file_from_another_revision_is_rejected(self):
        entry = copy.deepcopy(SHARED_ENTRY)
        entry["files"][0]["url"] = entry["files"][0]["url"].replace(REVISION, OTHER_REVISION)
        errors = checker.shared_catalog_errors({"entries": [entry]})
        self.assertTrue(any("pinned revision" in error for error in errors), errors)

    def test_duplicate_shared_ids_are_rejected(self):
        document = {"entries": [SHARED_ENTRY, SHARED_ENTRY]}
        self.assertTrue(any("duplicate" in error for error in checker.shared_catalog_errors(document)))

    def test_a_clean_mac_catalog_has_no_errors(self):
        self.assertEqual(checker.mac_catalog_errors({"entries": [MAC_ENTRY]}), [])

    def test_a_non_permissive_base_licence_is_rejected(self):
        entry = copy.deepcopy(MAC_ENTRY)
        entry["bases"][0]["license"] = "other"
        errors = checker.mac_catalog_errors({"entries": [entry]})
        self.assertTrue(any("base Org/Model" in error for error in errors), errors)

    def test_a_gemma_terms_conversion_is_rejected_on_the_mac(self):
        entry = copy.deepcopy(MAC_ENTRY)
        entry["license"] = "gemma"
        self.assertTrue(checker.mac_catalog_errors({"entries": [entry]}))

    def test_a_mac_entry_without_a_declared_base_is_rejected(self):
        entry = {**MAC_ENTRY, "bases": []}
        self.assertTrue(any("no declared base" in error for error in checker.mac_catalog_errors({"entries": [entry]})))

    def test_manifest_licence_without_a_policy_is_rejected(self):
        manifest = copy.deepcopy(MANIFEST)
        manifest["artifacts"][0]["license"] = "Apache-2.0"
        self.assertTrue(any("licensePolicies" in error for error in checker.manifest_errors(manifest)))

    def test_a_clean_manifest_has_no_errors(self):
        self.assertEqual(checker.manifest_errors(MANIFEST), [])


class OnlineTests(unittest.TestCase):
    def pinned(self):
        return checker.pinned_repositories(shared_with(), {"entries": [MAC_ENTRY]}, MANIFEST)

    def test_every_pinned_repository_is_listed_once_with_its_recorded_licence(self):
        self.assertEqual(
            self.pinned(),
            {
                ("Qwen/Model-GGUF", REVISION): ("apache-2.0", "Qwen/Model"),
                ("mlx-community/Model-4bit", REVISION): ("apache-2.0", "Org/Model"),
                ("Org/Model", OTHER_REVISION): ("apache-2.0", None),
                ("Org/Face", REVISION): ("mit", None),
            },
        )

    def test_matching_cards_pass(self):
        licences = {key: value[0] for key, value in self.pinned().items()}
        self.assertEqual(checker.online_errors(self.pinned(), lambda repo, rev: licences[(repo, rev)]), [])

    def test_a_card_licence_that_differs_is_reported(self):
        errors = checker.online_errors(self.pinned(), lambda repo, rev: "cc-by-nc-4.0")
        self.assertEqual(len(errors), 4)
        self.assertTrue(all("says cc-by-nc-4.0" in error for error in errors))

    def test_a_conversion_card_without_a_licence_is_judged_by_its_upstream(self):
        cards = {("Qwen/Model-GGUF", REVISION): None, ("Qwen/Model", None): "apache-2.0"}
        pinned = {("Qwen/Model-GGUF", REVISION): ("apache-2.0", "Qwen/Model")}
        self.assertEqual(checker.online_errors(pinned, lambda repo, rev: cards[(repo, rev)]), [])
        cards[("Qwen/Model", None)] = "cc-by-nc-4.0"
        self.assertEqual(len(checker.online_errors(pinned, lambda repo, rev: cards[(repo, rev)])), 1)

    def test_a_card_without_a_licence_is_reported(self):
        errors = checker.online_errors(self.pinned(), lambda repo, rev: None)
        self.assertTrue(all("no licence field" in error for error in errors))

    def test_a_reviewed_card_gap_is_not_reported(self):
        pinned = {("openai/clip-vit-base-patch32", REVISION): ("mit", None)}
        self.assertEqual(checker.online_errors(pinned, lambda repo, rev: None), [])

    def test_a_failed_fetch_is_reported_not_raised(self):
        def fetch(repo, rev):
            raise OSError("offline")

        errors = checker.online_errors(self.pinned(), fetch)
        self.assertTrue(all("could not read the card" in error for error in errors))


class RepositoryCatalogTests(unittest.TestCase):
    def test_the_committed_catalogs_pass_offline(self):
        result = subprocess.run(
            [sys.executable, str(Path(__file__).with_name("check_model_catalog_licences.py"))],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_the_checker_fails_a_catalog_with_a_non_commercial_licence(self):
        root = Path(__file__).resolve().parents[2]
        shared = json.loads((root / "shared/models/catalog.json").read_text(encoding="utf-8"))
        shared["entries"][0]["license"] = "cc-by-nc-4.0"
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "catalog.json"
            path.write_text(json.dumps(shared), encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(Path(__file__).with_name("check_model_catalog_licences.py")), "--shared-catalog", str(path)],
                capture_output=True, text=True, check=False,
            )
        self.assertEqual(result.returncode, 1)
        self.assertIn("cc-by-nc-4.0", result.stdout)


if __name__ == "__main__":
    unittest.main()
