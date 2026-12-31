"""Check that offline staging copies only the reviewed model set."""
import hashlib
from pathlib import Path
import tempfile
import unittest

import stage_offline_models as offline


class OfflineStarter(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.source = Path(folder.name)/"source"
        self.target = Path(folder.name)/"app"/"Models"
        self.manifest = {"artifacts": []}
        for key, relative in offline.STARTER.items():
            src = self.source/relative
            src.parent.mkdir(parents=True, exist_ok=True)
            src.write_bytes(key.encode())
            self.manifest["artifacts"].append(dict(id=key, repo="local", revision="test",
                path=relative, license="MIT", sha256=hashlib.sha256(key.encode()).hexdigest()))

    def test_allowlist_only(self):
        (self.source/"unrelated.bin").write_bytes(b"private")
        receipt = offline.stage(self.source, self.target, self.manifest)
        expected = set(offline.STARTER.values())
        self.assertEqual({entry["file"] for entry in receipt}, expected)
        self.assertEqual({p.relative_to(self.target).as_posix() for p in self.target.rglob("*") if p.is_file()},
                         expected | {"OFFLINE-MODELS.json"})
        with self.assertRaises(ValueError):
            offline.stage(self.source, self.target, self.manifest)

    def test_corrupt_file_never_publishes_partial_bundle(self):
        (self.source/next(iter(offline.STARTER.values()))).write_bytes(b"bad")
        with self.assertRaisesRegex(ValueError, "Hash mismatch"):
            offline.stage(self.source, self.target, self.manifest)
        self.assertFalse(self.target.exists())

    def test_terms_and_unreviewed_license(self):
        for update in (dict(termsRequired=True), dict(license="restricted")):
            row = self.manifest["artifacts"][0]
            self.manifest["artifacts"][0] = dict(row, **update)
            with self.assertRaisesRegex(ValueError, "license"):
                offline.stage(self.source, self.target, self.manifest)
            self.assertFalse(self.target.exists())
            self.manifest["artifacts"][0] = row


if __name__ == "__main__":
    unittest.main()
