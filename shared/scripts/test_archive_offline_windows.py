import hashlib
from pathlib import Path
import tempfile
import unittest
import zipfile

from archive_offline_windows import archive


class OfflineZipTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.stage = Path(temp.name) / "FileID"
        self.output = Path(temp.name) / "offline.zip"
        (self.stage / "Assets").mkdir(parents=True)
        for name in ("FileID.exe", "FileIDEngine.exe", "LICENSE.txt", "THIRD_PARTY_NOTICES.txt",
                     "coreclr.dll", "Microsoft.ui.xaml.dll", "Assets/FileID.ico"):
            (self.stage / name).write_bytes(b"fixture")

    def test_archive_contains_app_and_checksum_matches(self):
        digest = archive(self.stage, self.output)
        self.assertEqual(digest, hashlib.sha256(self.output.read_bytes()).hexdigest())
        self.assertEqual(self.output.with_suffix(".zip.sha256").read_text(), f"{digest}  offline.zip\n")
        with zipfile.ZipFile(self.output) as z:
            self.assertEqual(z.read("FileID/Assets/FileID.ico"), b"fixture")
            self.assertIsNone(z.testzip())
        with self.assertRaises(FileExistsError):
            archive(self.stage, self.output)

    def test_refuses_catalog_or_incomplete_stage(self):
        db = self.stage / "FileID.sqlite"
        db.touch()
        with self.assertRaises(ValueError):
            archive(self.stage, self.output)
        db.unlink()
        (self.stage / "FileIDEngine.exe").unlink()
        with self.assertRaises(ValueError):
            archive(self.stage, self.output)
        self.assertFalse(self.output.exists())

    def test_refuses_output_inside_stage_or_existing_checksum(self):
        with self.assertRaises(ValueError):
            archive(self.stage, self.stage / "recursive.zip")
        self.output.with_suffix(".zip.sha256").touch()
        with self.assertRaises(FileExistsError):
            archive(self.stage, self.output)
        self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
