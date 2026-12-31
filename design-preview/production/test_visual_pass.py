"""Exercise primary and fallback selection on private temporary catalogs."""
from pathlib import Path
import sqlite3
import tempfile
import unittest

from visual_pass import CaptionPass, PRIMARY, FALLBACK


class TestVisualPass(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.db = Path(folder.name) / "catalog.sqlite"
        self.checkpoint = Path(folder.name) / "pass.json"
        con = sqlite3.connect(self.db)
        self.addCleanup(con.close)
        self.connection = con
        con.execute("""CREATE TABLE files(id INTEGER PRIMARY KEY, kind TEXT DEFAULT 'image',
                    failed INTEGER DEFAULT 0, vlm_description TEXT, vlm_model TEXT)""")
        con.executescript("""
            INSERT INTO files(id,kind,failed,vlm_description,vlm_model) VALUES
                (1,'image',0,'Keep me','original'),
                (2,'video',0,NULL,NULL),
                (3,'image',0,'  ',NULL),
                (4,'pdf',0,NULL,NULL),
                (5,'image',1,NULL,NULL),
                (6,'audio',0,NULL,NULL);
        """)
        self.calls = []

    def route(self):
        return CaptionPass(self.db, self.checkpoint)

    def save(self, model, ids):
        with self.connection as db:
            db.executemany("UPDATE files SET vlm_model=?,vlm_description='ok' WHERE id=?",
                           [(model, i) for i in ids])

    def record(self, payload):
        self.assertTrue(payload["skipExisting"])
        self.assertFalse(payload["proposeRenames"])
        self.assertFalse(payload["tagsOnly"])
        self.assertTrue(1 <= len(payload["fileIDs"]) <= 100)
        self.calls.append((payload["modelKind"], payload["fileIDs"]))

    def test_only_blank_results_reach_fallback(self):
        def run(payload):
            self.record(payload)
            if payload["modelKind"] == PRIMARY:
                self.save(PRIMARY, [2])
                with self.connection as db:
                    db.execute("UPDATE files SET vlm_description=char(9,32) WHERE id=3")
            else:
                self.save(FALLBACK, [3])
        result = self.route().run(run, lambda: None, lambda: None)
        self.assertEqual(self.calls, [(PRIMARY, [2, 3, 4]), (FALLBACK, [3, 4])])
        self.assertEqual(result["preserved"], 1)
        self.assertEqual(result["primarySaved"], 1)
        self.assertEqual(result["fallbackSaved"], 1)
        self.assertEqual(result["unresolved"], 1)
        self.assertEqual(result["captioned"], 3)
        self.assertEqual(result["total"], 4)
        self.assertEqual(self.route().query("SELECT vlm_description FROM files WHERE id=1"), [("Keep me",)])

    def test_stop_in_either_stage_resumes_without_overwriting_saves(self):
        def interrupt(payload):
            self.record(payload)
            model, ids = self.calls[-1]
            if len(self.calls) != 2:
                self.save(model, ids[:1])
                raise InterruptedError
        for _ in range(2):
            with self.assertRaises(InterruptedError):
                self.route().run(interrupt, lambda: None, lambda: None)
        def finish(payload):
            self.record(payload)
            self.save(*self.calls[-1])
        result = self.route().run(finish, lambda: None, lambda: None)
        self.assertEqual(self.calls, [(PRIMARY, [2, 3, 4]), (PRIMARY, [3, 4]),
                                      (FALLBACK, [3, 4]), (FALLBACK, [4])])
        self.assertEqual(result["captioned"], 4)
        self.route().run(lambda _: self.fail("Already done"), lambda: None, lambda: None)

    def test_bounded_batches_do_not_send_empty_or_whole_library_requests(self):
        with self.connection as db:
            db.executemany("INSERT INTO files(id) VALUES(?)", [(i,) for i in range(7, 214)])
        def success(payload):
            self.record(payload)
            self.save(*self.calls[-1])
        result = self.route().run(success, lambda: None, lambda: None)
        self.assertEqual([len(ids) for _, ids in self.calls], [6, 100, 100, 4])
        self.assertTrue(all(model == PRIMARY for model, _ in self.calls))
        self.assertEqual(result["captioned"], 211)

    def test_stop_check_prevents_fallback_and_catalog_changes_block_resume(self):
        def check():
            if self.calls:
                raise InterruptedError
        with self.assertRaises(InterruptedError):
            self.route().run(self.record, lambda: None, check)
        self.assertEqual(self.calls, [(PRIMARY, [2, 3, 4])])
        with self.connection as db:
            db.execute("INSERT INTO files(id) VALUES(7)")
        with self.assertRaises(ValueError):
            self.route()
