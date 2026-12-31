"""Run FileID visual analysis in bounded, resumable primary/fallback batches.

The caller owns engine launch, drive checks, cancellation and export. This
module reads the catalog and writes only a local checkpoint of numeric IDs.
"""
import json
import os
from pathlib import Path
import sqlite3
import time

PRIMARY = "inkling_2_mini_gguf_ud_iq3_xxs"
FALLBACK = "qwen2_5_vl_7b_instruct_gguf_q4_k_m"
ELIGIBLE = "failed=0 AND kind IN ('image','video','pdf')"
SAVED = "length(trim(coalesce(vlm_description,''),char(9,10,13,32)))>0"


class CaptionPass:
    def __init__(self, database, checkpoint):
        self.database = Path(database).resolve().as_uri() + "?mode=ro"
        self.checkpoint = Path(checkpoint)
        if self.checkpoint.exists():
            self.state = json.loads(self.checkpoint.read_text(encoding="utf-8"))
            if self.state["models"] != [PRIMARY, FALLBACK] or self.state["total"] != self.counts()[0]:
                raise ValueError("Catalog size or model pair changed. Review the checkpoint.")
        else:
            total, saved, primary, fallback = self.counts()
            self.commit(total=total, preserved=saved, beforePrimary=primary, beforeFallback=fallback,
                        models=[PRIMARY, FALLBACK], cursor=0, batch=[], unresolved=0,
                        phase="primary", started=int(time.time()))

    def query(self, sql, args=()):
        db = sqlite3.connect(self.database, uri=True, timeout=15)
        try:
            return db.execute(sql, args).fetchall()
        finally:
            db.close()

    def counts(self):
        return self.query(f"""SELECT count(*), count(*) FILTER (WHERE {SAVED}),
            count(*) FILTER (WHERE {SAVED} AND vlm_model=?),
            count(*) FILTER (WHERE {SAVED} AND vlm_model=?)
            FROM files WHERE {ELIGIBLE}""", (PRIMARY, FALLBACK))[0]

    def commit(self, **fields):
        state = {**getattr(self, "state", {}), **fields}
        tmp = self.checkpoint.with_suffix(".tmp")
        with tmp.open("w", encoding="utf-8") as stream:
            json.dump(state, stream, allow_nan=False)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(tmp, self.checkpoint)
        self.state = state

    def pending(self, batch):
        if not 1 <= len(batch) <= 100 or any(type(i) is not int or i < 1 for i in batch):
            raise ValueError("Invalid analysis selection")
        marks = ",".join("?" for _ in batch)
        rows = self.query(f"SELECT id, {SAVED} FROM files WHERE {ELIGIBLE} AND id IN ({marks}) ORDER BY id", batch)
        if [i for i, _ in rows] != batch:
            raise ValueError("Selected files changed during analysis")
        return [i for i, saved in rows if not saved]

    def progress(self):
        state = self.state
        total, saved, primary, fallback = self.counts()
        primary -= state["beforePrimary"]
        fallback -= state["beforeFallback"]
        if total != state["total"] or saved != state["preserved"] + primary + fallback:
            raise ValueError("Unexpected catalog changes")
        return dict(at=int(time.time()), total=total, captioned=saved, primarySaved=primary,
                    fallbackSaved=fallback, preserved=state["preserved"], phase=state["phase"],
                    unresolved=state["unresolved"], started=state["started"],
                    primary=PRIMARY, fallback=FALLBACK)

    def run(self, analyze, publish, check):
        while True:
            check()
            batch = self.state["batch"]
            if not batch:
                # Use a short first batch to exercise the handoff early.
                size = 100 if self.state["cursor"] else 6
                batch = [i for i, in self.query(
                    f"SELECT id FROM files WHERE {ELIGIBLE} AND NOT ({SAVED}) AND id>? ORDER BY id LIMIT ?",
                    (self.state["cursor"], size))]
                if not batch:
                    report = self.progress()
                    if report["captioned"] + report["unresolved"] != report["total"]:
                        raise ValueError("Unaccounted files remain in the catalog")
                    self.commit(phase="verifying")
                    publish()
                    return report
                self.commit(batch=batch, phase="primary")
            for phase, model in (("primary", PRIMARY), ("fallback", FALLBACK)):
                if phase == "primary" and self.state["phase"] == "fallback":
                    continue
                ids = self.pending(batch)
                if not ids:
                    break
                self.commit(phase=phase)
                publish()
                check()
                # skipExisting alone only checks the requested model. Always
                # restrict the engine to IDs still blank across all models.
                analyze(dict(modelKind=model, fileIDs=ids, skipExisting=True,
                             tagsOnly=False, proposeRenames=False))
                check()
            missing = len(self.pending(batch))
            self.commit(cursor=batch[-1], batch=[], phase="primary",
                        unresolved=self.state["unresolved"] + missing)
