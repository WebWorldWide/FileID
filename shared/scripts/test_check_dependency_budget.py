import json
from pathlib import Path
import tempfile
import unittest

from check_dependency_budget import render


class DependencyBudgetTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def report(self, name, text):
        (self.root / name).write_text(text, encoding="utf-8")
        return render(self.root, [name])

    def test_cargo_replacement_and_source_change_at_same_count(self):
        cargo = '[[package]]\nname="local"\nversion="1"\n[[package]]\nname="remote"\nversion="2"\nsource="registry+a"'
        initial = self.report("Cargo.lock", cargo)
        self.assertIn("Cargo.lock\t1\t", initial)
        for before, after in [("remote", "other"), ("registry+a", "registry+b"), ('"2"', '"3"')]:
            self.assertNotEqual(initial, self.report("Cargo.lock", cargo.replace(before, after)))

    def test_nuget_tracks_transitive_resolution_per_target(self):
        dep = {"type": "Transitive", "resolved": "1.0", "contentHash": "abc"}
        data = {"dependencies": {"x64": {"A": dep, "local": {"type": "Project"}}, "arm64": {"A": dep}}}
        initial = self.report("packages.lock.json", json.dumps(data))
        self.assertIn("packages.lock.json\t1\t", initial)
        self.assertEqual(initial, self.report("packages.lock.json", json.dumps(data, sort_keys=True)))
        del data["dependencies"]["arm64"]
        self.assertNotEqual(initial, self.report("packages.lock.json", json.dumps(data)))

    def test_swift_revision_and_lock_removal(self):
        data = {"pins": [{"identity": "kit", "location": "repo", "state": {"revision": "abc"}}]}
        initial = self.report("Package.resolved", json.dumps(data))
        data["pins"][0]["state"]["revision"] = "def"
        self.assertNotEqual(initial, self.report("Package.resolved", json.dumps(data)))
        with self.assertRaises(ValueError):
            render(self.root, [])


if __name__ == "__main__":
    unittest.main()
