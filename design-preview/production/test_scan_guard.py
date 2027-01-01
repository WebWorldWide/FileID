"""Exercise guard failures without exhausting memory or using user files."""
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest

from scan_guard import RetryBatch, ScanGuard, available_mib, run_engine
from visual_pass import CaptionPass, PRIMARY, FALLBACK


class GuardTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        db = sqlite3.connect(self.root / "files.sqlite")
        self.addCleanup(db.close)
        self.db = db
        db.executescript("""
            CREATE TABLE files(id INTEGER PRIMARY KEY,kind TEXT DEFAULT 'image',failed INTEGER DEFAULT 0,
                               vlm_description TEXT,vlm_model TEXT);
            INSERT INTO files(id) VALUES(1),(2),(3);
        """)
        self.route = CaptionPass(self.root/"files.sqlite", self.root/"guard.json", self.root/"review.sqlite")
        self.payload = dict(modelKind=PRIMARY, fileIDs=[1, 2, 3], proposeRenames=False)
        self.status = []
        self.delays = []
        self.calls = []
        self.guard = ScanGuard(lambda: None, lambda *args: self.status.append(args),
                               free=lambda: 8000, sleep=self.delays.append)
        self.validated = []

    def launch(self, payload, review):
        self.calls.append(payload["fileIDs"])

    def run_batch(self, launch=None):
        self.guard.run(self.route, self.payload, False, launch or self.launch, self.validated.append)

    def test_memory_probe(self):
        self.assertGreater(available_mib(), 0)

    def test_preflight_requires_stable_memory(self):
        samples = iter([2300, 5500, 4200, 5500, 6000])
        self.guard.free = lambda: next(samples)
        self.run_batch()
        self.assertEqual(sum(self.delays), 60)
        self.assertEqual(self.calls, [[1, 2, 3]])
        self.assertEqual(self.status[-1][0], None)

    def test_failure_rechecks_and_skips_prior_writes(self):
        def attempt(payload, review):
            self.launch(payload, review)
            if len(self.calls) == 1:
                with self.db as db:
                    db.execute("UPDATE files SET vlm_model=?,vlm_description='keep' WHERE id=1", (PRIMARY,))
                raise RetryBatch("memory")
        self.run_batch(attempt)
        self.assertEqual(self.validated, [False])
        self.assertEqual(self.calls, [[1, 2, 3], [2, 3]])
        self.assertIn(("memory", 1, 8000), self.status)
        self.assertEqual(self.payload["fileIDs"], [1, 2, 3])

    def test_review_retries_stay_in_copy(self):
        with self.db as db:
            db.execute("UPDATE files SET vlm_model=?,vlm_description='keep'", (PRIMARY,))
        route = CaptionPass(self.root/"files.sqlite", self.root/"review.json", self.root/"check.sqlite")
        def attempt(payload, review):
            self.assertTrue(review)
            self.assertEqual(payload["modelKind"], FALLBACK)
            self.launch(payload, review)
            db = sqlite3.connect(route.review)
            with db:
                db.execute("UPDATE files SET vlm_model=? WHERE id<=?", (FALLBACK, len(self.calls)*2))
            db.close()
            if len(self.calls) == 1:
                raise RetryBatch("worker")
        def analyze(payload, review):
            self.guard.run(route, payload, review, attempt, self.validated.append)
        report = route.run(analyze, lambda: None, lambda: None)
        self.assertEqual(self.calls, [[1, 2, 3], [3]])
        self.assertEqual(self.validated, [True])
        self.assertEqual(report["missed"], 0)
        self.assertEqual(report["preserved"], 3)

    def test_stop_during_memory_wait(self):
        self.guard.free = lambda: 1000
        def check():
            if self.delays:
                raise InterruptedError("manual stop")
        self.guard.check = check
        with self.assertRaises(InterruptedError):
            self.run_batch()
        self.assertEqual(self.calls, [])

    def test_permanent_errors_do_not_retry(self):
        def bad(*_):
            raise ValueError("invalid catalog")
        with self.assertRaises(ValueError):
            self.run_batch(bad)
        self.assertEqual(self.delays, [])

    def test_retries_are_bounded(self):
        def fail(payload, review):
            self.launch(payload, review)
            raise RetryBatch("worker")
        with self.assertRaisesRegex(RuntimeError, "retry limit"):
            self.run_batch(fail)
        self.assertEqual(len(self.calls), 5)
        self.assertEqual(len(self.validated), 4)

    def test_drive_guard_blocks_retry(self):
        def fail(*_):
            raise RetryBatch("worker")
        def validate(*_):
            raise ValueError("drive changed")
        with self.assertRaisesRegex(ValueError, "drive changed"):
            self.guard.run(self.route, self.payload, False, fail, validate)

    def worker(self, body, **kwargs):
        code = """import sys,json,time
def send(key,**data):
 print(json.dumps({'payload':{key:{'_0':data}}}),flush=True)
send('ready')
assert json.loads(input())['payload']['deepAnalyzeAll']['fileIDs']==[1,2,3]
""" + body
        run_engine([sys.executable, "-B", "-u", "-c", code], self.root, os.environ, self.payload,
                   self.guard, grace=0.4, poll=0.05, **kwargs)

    def test_worker_completion(self):
        self.worker("send('deepAnalyzeComplete',processed=3,cancelled=False)\ninput()")

    def test_worker_crash_and_stall(self):
        with self.assertRaisesRegex(RetryBatch, "worker"):
            self.worker("sys.exit(2)")
        with self.assertRaisesRegex(RetryBatch, "stall"):
            self.worker("while True:\n send('deepAnalyzeProgress',processed=1)\n time.sleep(0.02)", timeout=0.5)

    def test_running_worker_releases_on_low_memory(self):
        self.guard.free = lambda: 2200 if (self.root/'ready').exists() else 8000
        with self.assertRaisesRegex(RetryBatch, "memory"):
            self.worker("""open('ready','w').close()
assert 'deepAnalyzeCancel' in json.loads(input())['payload']
open('cancelled','w').close()
input()
""", timeout=4)
        self.assertTrue((self.root/'cancelled').exists())

    def test_helper_and_permanent_errors(self):
        with self.assertRaisesRegex(RetryBatch, "worker"):
            self.worker("send('error',kind='deep_analyze_failed',message='FileID helper ran into a problem.')\ninput()")
        with self.assertRaisesRegex(RuntimeError, "refused"):
            self.worker("send('error',kind='deep_analyze_failed',message='Invalid selection')\ninput()")
        with self.assertRaises(InterruptedError):
            self.worker("send('deepAnalyzeComplete',processed=0,cancelled=True)\ninput()")
