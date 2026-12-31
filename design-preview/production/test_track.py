import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import track


class ProductionPlanTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.file = self.root / "progress.js"
        self.file.write_text('window.planUpdate({"version":0,"events":[],"results":[],"mode":"pending"});')
        override = patch.object(track, "STATE", self.file)
        override.start()
        self.addCleanup(override.stop)

    def test_eta_baseline_survives_updates_and_resets_on_restart(self):
        def record(at, done, total=100):
            with track.change() as state:
                state["libraryAnalysis"] = dict(at=at, total=total, captioned=done)
            return track.read()["analysisStart"]["at"]

        self.assertEqual(record(100, 1), 100)
        self.assertEqual(record(190, 7), 100)
        self.assertEqual(record(280, 2), 280)
        self.assertEqual(record(370, 3, 101), 370)
        self.assertEqual(record(700, 5, 101), 700)

    def test_reachable_backlog(self):
        pending = track.rows()
        self.assertTrue(pending)
        completed = set()
        while pending:
            available = [key for key, row in pending.items() if set(row[5].split()) <= completed]
            self.assertTrue(available, f"Missing prerequisite or cycle in {list(pending)}")
            for key in available:
                completed.add(key)
                del pending[key]

    def test_gates_and_evidence(self):
        with self.assertRaisesRegex(ValueError, "hold"):
            track.update("update", "BASE-01", "running", "Start")
        track.update("approve", note="Test approval")
        with self.assertRaisesRegex(ValueError, "Waiting"):
            track.update("update", "BASE-02", "running", "Too early")
        with self.assertRaisesRegex(ValueError, "evidence"):
            track.update("update", "BASE-01", "done", "Missing evidence")
        track.update("update", "BASE-01", "done", "Ready", evidence="Test receipt")
        track.update("update", "BASE-02", "running", "Started", by="Test worker")
        with self.assertRaisesRegex(ValueError, "dependent"):
            track.update("update", "BASE-01", "todo", "Reopen")
        track.update("pause", note="Stop new work")
        with self.assertRaisesRegex(ValueError, "hold"):
            track.update("update", "BASE-03", "running", "Still on hold")
        self.assertEqual(track.read()["version"], 4)

    def test_catalog_snapshot(self):
        data = (track.HERE / "catalog.js").read_text(encoding="utf-8")
        self.assertEqual(json.loads(data.split("=", 1)[1].strip().removesuffix(";")), track.catalog())

    def test_benchmark_adapter(self):
        models = [m for m in track.catalog() if m["runnable"] and "macos" in m["platforms"]][:2]
        self.assertEqual(len(models), 2)
        plan = self.root / "tests.json"
        plan.write_text(json.dumps({"suite":"fileid-vision-v1","models":models}))
        with self.assertRaisesRegex(ValueError, "approval"):
            track.bench(plan, track.__file__)
        track.update("approve", note="Test approval")
        result = {"model":models[0]["id"], "benchmark":{"hardware":"test", "measuredAt":"example", "loadSeconds":1}}
        outputs = [subprocess.CompletedProcess([], 0, json.dumps(result)), subprocess.CompletedProcess([], 1, "{}")]
        with patch("track.sys.platform","darwin"), patch("track.subprocess.run", side_effect=outputs) as run:
            self.assertEqual(track.bench(plan, track.__file__, "FileID", "CPU"), 1)
            self.assertEqual([call.args[0][1] for call in run.call_args_list], [m["id"] for m in models])
        a, b = track.read()["results"]
        self.assertEqual(a["batch"], b["batch"])
        self.assertIn("benchmark", a)
        self.assertIn("error", b)
        self.assertEqual((a["runtime"], b["device"]), ("FileID", "CPU"))
        run = track.read()["benchRun"]
        self.assertEqual((run["total"], run["finished"], run["failed"], run["testing"]), (2, 2, 1, None))
        models[0]["revision"] = "stale"
        plan.write_text(json.dumps({"suite":"fileid-vision-v1","models":models}))
        with self.assertRaisesRegex(ValueError, "revision"):
            track.bench(plan, track.__file__)

    def test_inventory_limits_records_to_shared_vision_variants(self):
        track.update("approve", note="Local test")
        candidate = next(m for m in track.catalog() if m["runnable"])
        item = dict(id=candidate["id"], format="gguf", role="vision", installed=True,
                    runnable=True, fits=True, fitsNow=False, estimatedResidentGB=1.2,
                    benchmark={"private": "unrelated"})
        track.record_inventory([item, dict(item, id="other")])
        snapshot = track.read()["inventory"]["variants"]
        self.assertEqual(list(snapshot), [candidate["id"]])
        self.assertEqual(snapshot[candidate["id"]]["revision"], candidate["revision"])
        self.assertFalse(snapshot[candidate["id"]]["fitsNow"])
        self.assertNotIn("benchmark", snapshot[candidate["id"]])
        track.update("pause", note="Stop")
        with self.assertRaisesRegex(ValueError, "paused"):
            track.record_inventory([])
        self.assertEqual(track.read()["inventory"]["variants"], snapshot)

    def test_timeout_does_not_record_runner_path(self):
        track.update("approve", note="Local test")
        model = next(m for m in track.catalog() if m["runnable"] and "windows" in m["platforms"])
        plan = self.root / "tests.json"
        plan.write_text(json.dumps({"suite": "fileid-vision-v1", "models": [model]}))
        timeout = subprocess.TimeoutExpired(["private-path", model["id"]], 1800)
        with patch("track.sys.platform", "win32"), patch("track.subprocess.run", side_effect=timeout):
            self.assertEqual(track.bench(plan, track.__file__), 1)
        self.assertNotIn("private-path", json.dumps(track.read()))


if __name__ == "__main__":
    unittest.main()
