"""No checkpoints, training libraries or personal files required."""
from collections import Counter
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import patch

import fileid_pilot as pilot
from verify_pilot import held_out


class PilotTests(unittest.TestCase):
    def test_balanced_reproducible_and_separate(self):
        pools = []
        for split, count in enumerate((80, 4, 6, 8, 12)):
            rows = pilot.examples(split, count)
            self.assertEqual(rows, pilot.examples(split, count))
            pairs = Counter((task, label) for task, _, label in rows)
            self.assertEqual(len(pairs), 16)
            self.assertEqual(set(pairs.values()), {count})
            stems = {re.match(r"[ABC]: ([a-z]+)", line)[1]
                     for _, prompt, _ in rows for line in prompt.splitlines()[1:]}
            self.assertTrue(all(stems.isdisjoint(previous) for previous in pools))
            pools.append(stems)

    def test_replay_rejects_different_questions(self):
        for expanded, split in ((False, "2"), (True, "4")):
            with self.assertRaisesRegex(ValueError, "Held-out"):
                held_out({"expanded": expanded, "split_hashes": {split: "bad"}})

    def test_answer_keys(self):
        for task, prompt, label in pilot.examples(0, 20):
            items = prompt.splitlines()[1:]
            if task in ("photo", "audio"):
                endings = (".jpeg", ".jpg", ".png") if task == "photo" else (".wav", ".mp3", ".flac")
                matches = [i for i, line in enumerate(items) if line.endswith(endings)]
            else:
                values = [int(re.findall(r"\d+", line)[-1]) for line in items]
                matches = [i for i, n in enumerate(values) if n == max(values)]
            self.assertEqual(label, matches[0] if len(matches) == 1 else 3)

    def test_unknown_file_or_changed_checkpoint_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            fixture = folder / "config.json"
            fixture.write_bytes(b"{}")
            with patch.object(pilot, "PINS", {"config.json":pilot.digest(fixture)}):
                pilot.verify(folder)
                fixture.write_bytes(b"{ }")
                with self.assertRaises(ValueError):
                    pilot.verify(folder)
                (folder / "unexpected.py").touch()
                with self.assertRaises(ValueError):
                    pilot.verify(folder)


if __name__ == "__main__":
    unittest.main()
