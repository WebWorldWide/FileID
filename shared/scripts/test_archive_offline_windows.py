import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
import zipfile

from archive_offline_windows import APP_ICON, archive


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

        self.icon = APP_ICON.read_bytes()
        (self.stage / "Assets/FileID.ico").write_bytes(self.icon)
        (self.stage / "FileID.exe").write_bytes(b"host" + self.icon)

    def test_embedded_only_stage(self):
        with self.assertRaisesRegex(ValueError, "embedded-llm-only"):
            archive(self.stage, self.output, embedded_only=True)
        (self.stage / "FileIDEngine.exe").write_bytes(b"embedded_model_unavailable")
        with self.assertRaisesRegex(ValueError, "Missing embedded starter"):
            archive(self.stage, self.output, embedded_only=True)
        for name in ("Models/OFFLINE-MODELS.json", "Models/vlm/qwen3-vl-4b/model.gguf",
                     "Models/vlm/qwen3-vl-4b/mmproj.gguf"):
            item = self.stage / name
            item.parent.mkdir(parents=True, exist_ok=True)
            item.write_bytes(b"fixture")
        for name in ("RuntimeBundles/extra.dat", "bin/LLAMA-server.exe", "GGML.dll", "tools/mtmd.dll"):
            item = self.stage / name
            item.parent.mkdir(parents=True, exist_ok=True)
            item.write_bytes(b"fixture")
            with self.assertRaisesRegex(ValueError, "External inference"):
                archive(self.stage, self.output, embedded_only=True)
            item.unlink()
        archive(self.stage, self.output, embedded_only=True)
        self.assertTrue(self.output.is_file())

    def test_refuses_stale_or_missing_icon_frames(self):
        length, offset = struct.unpack_from("<II", self.icon, 14)
        host = self.icon[:offset] + self.icon[offset+length:]
        (self.stage / "FileID.exe").write_bytes(host)
        with self.assertRaisesRegex(ValueError, "missing the"):
            archive(self.stage, self.output)
        (self.stage / "Assets/FileID.ico").write_bytes(b"stale")
        with self.assertRaisesRegex(ValueError, "differs"):
            archive(self.stage, self.output)
        self.assertFalse(self.output.exists())

    def test_archive_contains_app_and_checksum_matches(self):
        digest = archive(self.stage, self.output)
        self.assertEqual(digest, hashlib.sha256(self.output.read_bytes()).hexdigest())
        self.assertEqual(self.output.with_suffix(".zip.sha256").read_text(), f"{digest}  offline.zip\n")
        with zipfile.ZipFile(self.output) as z:
            self.assertEqual(z.read("FileID/Assets/FileID.ico"), self.icon)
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
