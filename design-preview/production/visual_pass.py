"""Resumable FileID captions, blank retries and independent quality checks.

The caller supplies engine launch, drive checks and export. Only the engine
writes to the main catalog. Keep the checkpoint and review copy private.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import time
from contextlib import closing

PRIMARY = "qwen2_5_vl_7b_instruct_gguf_q4_k_m"
FALLBACK = "inkling_2_mini_gguf_ud_iq3_xxs"
ELIGIBLE = "failed=0 AND kind IN ('image','video','pdf')"
SAVED = "length(trim(coalesce(vlm_description,''),char(9,10,13,32)))>0"
UNCERTAIN = re.compile(
    r"\b(?:unclear|unreadable|illegible|indistinct|blurry|obscured|unsure|uncertain|"
    r"unknown|cannot|can['\u2019]t|unable to|not sure|possibly|too dark|low resolution|"
    r"(?:hard|difficult) to (?:tell|see|read|identify|determine|make out))\b", re.I)


def concern(text):
    words = text.split()
    if len(text.strip()) < 48 or len(words) < 6:
        return "short"
    if UNCERTAIN.search(text):
        return "uncertain"
    if len(words) > 12 and len(set(w.lower() for w in words)) * 3 < len(words):
        return "repetitive"
    return None


def select_checks(rows):
    """Flag weak captions plus a reproducible 1% sample per remaining media type."""
    flagged, pools = {}, {}
    for fid, kind, text in rows:
        reason = concern(text)
        if reason:
            flagged[fid] = reason
        else:
            pools.setdefault(kind, []).append(fid)
    for pool in pools.values():
        pool.sort(key=lambda i: hashlib.sha256(str(i).encode()).digest())
        for fid in pool[:(len(pool) + 99) // 100]:
            flagged[fid] = "sample"
    return sorted(flagged.items())


def read_db(path):
    return closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True, timeout=15))


class CaptionPass:
    def __init__(self, database, checkpoint, review):
        self.database = Path(database).resolve()
        self.checkpoint = Path(checkpoint).resolve()
        self.review = Path(review).resolve()
        if len({self.database, self.checkpoint, self.review}) != 3:
            raise ValueError("Use a separate catalog for independent checks")
        if self.checkpoint.exists():
            self.state = json.loads(self.checkpoint.read_text(encoding="utf-8"))
            if (self.state["models"] != [PRIMARY, FALLBACK] or self.state["total"] != self.counts()[0]
                    or self.state.get("catalog") != str(self.database)
                    or self.state.get("review") != str(self.review)):
                raise ValueError("Catalog or model pair changed. Review the checkpoint.")
        else:
            if self.review.exists():
                raise ValueError("Choose an unused review destination")
            total, saved, primary, fallback = self.counts()
            self.commit(total=total, preserved=saved, beforePrimary=primary, beforeFallback=fallback,
                        catalog=str(self.database), review=str(self.review), models=[PRIMARY, FALLBACK],
                        cursor=0, batch=[], blanks=0, unresolved=0, checks=[], checked=0, missed=0,
                        phase="primary", started=int(time.time()))

    def query(self, sql, args=(), review=False):
        with read_db(self.review if review else self.database) as db:
            return db.execute(sql, args).fetchall()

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

    def pending(self, batch, review=False):
        if not 1 <= len(batch) <= 100 or any(type(i) is not int or i < 1 for i in batch):
            raise ValueError("Invalid analysis selection")
        marks = ",".join("?" for _ in batch)
        saved = f"({SAVED}) AND vlm_model=?" if review else SAVED
        args = [FALLBACK, *batch] if review else batch
        rows = self.query(f"SELECT id, {saved} FROM files WHERE {ELIGIBLE} AND id IN ({marks}) ORDER BY id",
                          args, review)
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
        phase = state["phase"]
        done, target = primary + state["blanks"], total - state["preserved"]
        checked = state["checked"]
        if phase == "fallback":
            done, target = fallback + state["unresolved"], state["blanks"]
        elif phase in ("checks", "verifying"):
            batch = state["batch"]
            if batch:
                checked += len(batch) - len(self.pending(batch, True))
            done, target = checked, len(state["checks"])
        return dict(at=int(time.time()), total=total, captioned=saved, primarySaved=primary,
                    fallbackSaved=fallback, preserved=state["preserved"], phase=phase,
                    unresolved=state["unresolved"], started=state["started"], primary=PRIMARY,
                    fallback=FALLBACK, stageDone=done, stageTotal=target, blanks=state["blanks"],
                    checks=len(state["checks"]), checked=checked, missed=state["missed"],
                    samples=sum(reason == "sample" for _, reason in state["checks"]))

    def prepare_checks(self):
        if self.state["phase"] != "copy":
            raise ValueError("Unexpected review copy")
        if not self.review.exists():
            self.review.parent.mkdir(parents=True, exist_ok=True)
            tmp = self.review.with_suffix(".partial")
            with read_db(self.database) as src, closing(sqlite3.connect(tmp)) as dst:
                src.backup(dst)
                dst.execute("CREATE TABLE fileid_review_run(started INTEGER)")
                dst.execute("INSERT INTO fileid_review_run VALUES(?)", (self.state["started"],))
                dst.commit()
            os.replace(tmp, self.review)
        self.verify_copy()
        self.commit(phase="checks")

    def verify_copy(self):
        if self.query("SELECT started FROM fileid_review_run", review=True) != [(self.state["started"],)]:
            raise ValueError("Review catalog does not match the current pass")

    def run(self, analyze, publish, check):
        while True:
            check()
            state = self.state
            phase = state["phase"]
            if phase == "verifying":
                report = self.progress()
                if (report["captioned"] + report["unresolved"] != report["total"]
                        or report["checked"] != report["checks"]):
                    raise ValueError("Unaccounted files remain in the catalog")
                publish()
                return report
            if phase == "copy":
                publish()
                self.prepare_checks()
                continue
            review = phase == "checks"
            if review:
                self.verify_copy()
            batch = state["batch"]
            if not batch:
                if review:
                    batch = [i for i, _ in state["checks"][state["checked"]:state["checked"] + 100]]
                else:
                    batch = [i for i, in self.query(
                        f"SELECT id FROM files WHERE {ELIGIBLE} AND NOT ({SAVED}) AND id>? ORDER BY id LIMIT 100",
                        (state["cursor"],))]
                if not batch:
                    if phase == "primary":
                        rows = self.query(f"SELECT id,kind,vlm_description FROM files WHERE {ELIGIBLE} AND ({SAVED}) AND vlm_model=?", (PRIMARY,))
                        self.commit(phase="fallback", cursor=0, checks=select_checks(rows))
                    elif phase == "fallback" and state["checks"]:
                        self.commit(phase="copy")
                    else:
                        self.commit(phase="verifying")
                    continue
                self.commit(batch=batch)
            ids = self.pending(batch, review)
            if ids:
                publish()
                check()
                # The engine's skipExisting compares model IDs, so the explicit
                # selection protects earlier captions across different models.
                analyze(dict(modelKind=PRIMARY if phase == "primary" else FALLBACK,
                             fileIDs=ids, skipExisting=True, tagsOnly=False, proposeRenames=False), review)
                check()
            missing = len(self.pending(batch, review))
            counter = {"primary": "blanks", "fallback": "unresolved", "checks": "missed"}[phase]
            self.commit(cursor=batch[-1], batch=[], checked=state["checked"] + (len(batch) if review else 0),
                        **{counter: state[counter] + missing})
