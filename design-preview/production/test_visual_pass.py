"""Exercise hybrid caption routing on private temporary catalogs."""
from pathlib import Path
import sqlite3
import tempfile
import unittest

from visual_pass import CaptionPass, PRIMARY, FALLBACK, select_checks, concern


class TestVisualPass(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.db = Path(folder.name) / "catalog.sqlite"
        self.checkpoint = Path(folder.name) / "pass.json"
        self.review = self.db.with_name("secondary.sqlite")
        con = sqlite3.connect(self.db)
        self.addCleanup(con.close)
        self.connection = con
        con.executescript("""
            CREATE TABLE files(id INTEGER PRIMARY KEY, kind TEXT DEFAULT 'image',
                    failed INTEGER DEFAULT 0, vlm_description TEXT, vlm_model TEXT);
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
        return CaptionPass(self.db, self.checkpoint, self.review)

    def save(self, model, ids, review=False):
        db = sqlite3.connect(self.review if review else self.db)
        try:
            with db:
                db.executemany("UPDATE files SET vlm_model=?,vlm_description=? WHERE id=?",
                               [(model, model[:4], i) for i in ids])
        finally:
            db.close()

    def record(self, payload, review):
        self.assertTrue(payload["skipExisting"])
        self.assertFalse(payload["proposeRenames"])
        self.assertFalse(payload["tagsOnly"])
        self.assertTrue(1 <= len(payload["fileIDs"]) <= 100)
        self.calls.append((payload["modelKind"], payload["fileIDs"], review))

    def test_blank_retries_and_isolated_reviews(self):
        def run(payload, review):
            self.record(payload, review)
            if review:
                self.save(FALLBACK, [2], True)
            elif payload["modelKind"] == PRIMARY:
                self.save(PRIMARY, [2])
                with self.connection as db:
                    db.execute("UPDATE files SET vlm_description=char(9,32) WHERE id=3")
            else:
                self.save(FALLBACK, [3])
        route = self.route()
        phases = []
        result = route.run(run, lambda: phases.append(route.progress()["phase"]), lambda: None)
        self.assertEqual(phases, ["primary", "fallback", "copy", "checks", "verifying"])
        self.assertEqual(self.calls, [(PRIMARY, [2, 3, 4], False), (FALLBACK, [3, 4], False),
                                      (FALLBACK, [2], True)])
        self.assertEqual([result[k] for k in ("preserved", "primarySaved", "fallbackSaved",
                         "unresolved", "captioned", "total", "checked", "missed")], [1, 1, 1, 1, 3, 4, 1, 0])
        sql = "SELECT vlm_description FROM files WHERE id IN (1,2) ORDER BY id"
        self.assertEqual(route.query(sql), [("Keep me",), ("qwen",)])
        self.assertEqual(route.query(sql, review=True), [("Keep me",), ("inkl",)])

    def test_resume_in_all_three_stages(self):
        def interrupt(payload, review):
            self.record(payload, review)
            model, ids, _ = self.calls[-1]
            if len(self.calls) in (1, 3, 5):
                self.save(model, ids[:1], review)
                raise InterruptedError
        for _ in range(3):
            with self.assertRaises(InterruptedError):
                self.route().run(interrupt, lambda: None, lambda: None)
        result = self.route().run(interrupt, lambda: None, lambda: None)
        self.assertEqual(self.calls, [(PRIMARY, [2, 3, 4], False), (PRIMARY, [3, 4], False),
                                      (FALLBACK, [3, 4], False), (FALLBACK, [4], False),
                                      (FALLBACK, [2], True)])
        self.assertEqual(result["captioned"], 3)
        self.assertEqual(result["checked"], 1)
        self.route().run(lambda *_: self.fail("Already done"), lambda: None, lambda: None)

    def test_bounded_stages_and_missed_reviews(self):
        with self.connection as db:
            db.executemany("INSERT INTO files(id) VALUES(?)", [(i,) for i in range(7, 214)])
        def success(payload, review):
            self.record(payload, review)
            if not review:
                self.save(*self.calls[-1])
        report = self.route().run(success, lambda: None, lambda: None)
        self.assertEqual([len(ids) for _, ids, _ in self.calls], [100, 100, 10] * 2)
        self.assertEqual([review for _, _, review in self.calls], [False]*3 + [True]*3)
        self.assertEqual(report["captioned"], 211)
        self.assertEqual(report["missed"], 210)

    def test_existing_qwen_is_sampled_only_in_copy(self):
        self.save(PRIMARY, [2, 3, 4])
        report = self.route().run(self.record, lambda: None, lambda: None)
        self.assertEqual(self.calls, [(FALLBACK, [2, 3, 4], True)])
        self.assertEqual(report["preserved"], 4)
        self.assertEqual(report["fallbackSaved"], 0)

    def test_selection(self):
        good = "A bright orange bird rests on a silver railing above the water."
        rows = [(i, "image", good) for i in range(101)] + [(101, "pdf", good), (102, "video", good),
                (103, "video", "Short"), (104, "pdf", good + " The title is illegible.")]
        selected = select_checks(rows)
        self.assertEqual(selected, select_checks(reversed(rows)))
        self.assertEqual(len(selected), 6)
        self.assertEqual(selected[-4:], [(101, "sample"), (102, "sample"), (103, "short"), (104, "uncertain")])
        self.assertEqual(concern("person " * 20), "repetitive")

    def test_stop_and_changed_catalog(self):
        def check():
            if self.calls:
                raise InterruptedError
        with self.assertRaises(InterruptedError):
            self.route().run(self.record, lambda: None, check)
        self.assertEqual(self.calls, [(PRIMARY, [2, 3, 4], False)])
        with self.connection as db:
            db.execute("INSERT INTO files(id) VALUES(7)")
        with self.assertRaises(ValueError):
            self.route()
        with self.assertRaises(ValueError):
            CaptionPass(self.db, self.checkpoint, self.db)
