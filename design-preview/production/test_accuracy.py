import hashlib
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import zlib

import accuracy
import text_bench


class AccuracyTests(unittest.TestCase):
    def test_extended_protocol_cannot_replace_short_results(self):
        short, normal = accuracy.protocol(False)
        long, extended = accuracy.protocol(True)
        self.assertEqual(short, "fileid-vision-v3")
        self.assertEqual(long, "fileid-vision-v3-512")
        self.assertEqual(normal, {"max_tokens":64, "chat_template_kwargs":{"enable_thinking":False}})
        self.assertEqual(extended["max_tokens"], 512)
        self.assertEqual(extended["chat_template_kwargs"]["reasoning_effort"], "none")

    def test_exact_answers(self):
        self.assertTrue(accuracy.score("  Blue\n", "blue"))
        self.assertFalse(accuracy.score("It is blue", "blue"))
        self.assertFalse(accuracy.score("456", "0456"))
        self.assertFalse(accuracy.score(None, "none"))
        self.assertTrue(accuracy.score(' { "count": 1 } ', 1))
        for value in ('1', '{"count": 2}', '{"count": true}', '{"count": 1.0}', '{"count": "1"}',
                      '{"count": 1, "extra": 2}', '{"count": 1, "count": 1}', '[["count",1]]',
                      'Answer: {"count": 1}', 'bad JSON'):
            with self.subTest(value=value):
                self.assertFalse(accuracy.score(value, 1))

    def test_format_is_separate_from_answer_accuracy(self):
        for answer, expected in (("Yes.", "yes"), ('```json\n{"count":4}\n```', 4)):
            self.assertTrue(accuracy.answer_correct(answer, expected))
            self.assertFalse(accuracy.score(answer, expected))
        self.assertFalse(accuracy.answer_correct("yes or no.", "yes"))
        self.assertFalse(accuracy.answer_correct("42.", "42"))
        self.assertFalse(accuracy.answer_correct('```json\n{"count":3}\n```', 4))

    def test_grid_answers_match_pixels(self):
        probes = list(accuracy.cases())
        self.assertEqual(len(probes), 24)
        self.assertEqual(probes, list(accuracy.cases()))
        for group, image, question, expected in probes:
            self.assertTrue(image.startswith(b"\x89PNG\r\n\x1a\n"))
            size = struct.unpack(">I", image[33:37])[0]
            pixels = zlib.decompress(image[41:41+size])
            self.assertEqual(len(pixels), 448 * (448 * 3 + 1))
            if group == "ocr":
                self.assertRegex(expected, "^[0-9]{4}$")
                continue
            names = {rgb: name for name, rgb in accuracy.COLORS.values()}
            grid = []
            for row in range(4):
                for column in range(4):
                    pos = (68 + 104 * row) * 1345 + 1 + (68 + 104 * column) * 3
                    grid.append(names.get(pixels[pos:pos+3]))
            if group == "presence":
                self.assertEqual(expected, "yes" if "red" in grid else "no")
            elif group == "position":
                row = int(question.split("in row ")[1][0])
                col = int(question.split("column ")[1][0])
                self.assertEqual(expected, grid[4*(row-1)+col-1])
            else:
                color = next(name for name in names.values() if name + " squares" in question)
                self.assertEqual(str(expected), str(grid.count(color)))

    def test_guards_both_vision_artifacts(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            directory = root / "catalog-example"
            directory.mkdir()
            pin = dict(bytes=4, sha256=hashlib.sha256(b"data").hexdigest())
            item = dict(id="example", role="vision", format="gguf", termsRequired=False,
                        files=[dict(pin, role="model"), dict(pin, role="projector")])
            for name in ("model.gguf", "mmproj.gguf"):
                (directory / name).write_bytes(b"data")
            self.assertEqual(set(accuracy.files(root, item)), {"model", "projector"})
            (directory / "mmproj.gguf").write_bytes(b"oops")
            with self.assertRaisesRegex(ValueError, "checksum"):
                accuracy.files(root, item)
            item["termsRequired"] = True
            with self.assertRaisesRegex(ValueError, "ungated"):
                accuracy.files(root, item)

    def test_text_artifact_and_output(self):
        self.assertEqual(text_bench.completion("\nsky.jpg [end of text]\n"), "sky.jpg")
        self.assertNotEqual(text_bench.completion("sky.jpg and sun.jpg"), "sky.jpg")
        pin = dict(role="model", bytes=4, sha256=hashlib.sha256(b"data").hexdigest())
        item = dict(role="text", format="gguf", termsRequired=False, license="Apache-2.0",
                    upstream="Qwen/Qwen3-0.6B", files=[pin])
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "model.gguf"
            path.write_bytes(b"data")
            text_bench.check_model(path, item)
            with self.assertRaises(ValueError):
                text_bench.check_model(path, dict(item, files=[pin, pin]))
            path.write_bytes(b"bad")
            with patch("text_bench.subprocess.run") as run:
                with self.assertRaisesRegex(ValueError, "size"):
                    text_bench.measure("runner", path, item)
                run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
