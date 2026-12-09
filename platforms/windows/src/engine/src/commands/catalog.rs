use crate::ipc::sink::Sink;
use crate::ipc::{
    CatalogChapter, CatalogHit, CatalogJob, CatalogRequest, CatalogResponse, EventPayload, IpcEvent, Wrap,
};
use crate::util::error::{bail, format_err, Result};
use crate::util::sync::Mutex;
use fileid_sqlite::{params, Connection, OptionalExtension};
use std::sync::Arc;

pub async fn handle(
    sink: Sink,
    database: Option<Arc<Mutex<Connection>>>,
    index: Option<Arc<crate::catalog_index::CatalogIndex>>,
    request: CatalogRequest,
) {
    let request_id = request.request_id.clone();
    if request.action == "acceptFaceGrouping" {
        let reply = super::face_grouping::accept(&request).unwrap_or_else(|error| response(&request_id, "error", Some(error.to_string())));
        sink.send(IpcEvent { t: crate::util::civil_time::Timestamp::now(), payload: EventPayload::CatalogResponse(Wrap::new(reply)) }).await;
        return;
    }
    if request.action == "rankTakesWithGoal"
        && let Some(database) = database.clone()
    {
        let goal = request.query.as_deref().unwrap_or("").trim().to_owned();
        let ids = request.file_ids.clone().unwrap_or_default();
        let reply = if goal.is_empty() || goal.chars().count() > 500 || !(2..=100).contains(&ids.len()) {
            response(&request_id, "error", Some("Invalid goal ranking request".into()))
        } else {
            match super::take_goal::rank(database, goal, ids).await {
                Ok(ranking) => {
                    let mut ok = response(&request_id, "ok", None);
                    ok.take_goal_ranking = Some(Box::new(ranking));
                    ok
                }
                Err(error) => response(&request_id, "error", Some(error.to_string())),
            }
        };
        sink.send(IpcEvent { t: crate::util::civil_time::Timestamp::now(), payload: EventPayload::CatalogResponse(Wrap::new(reply)) }).await;
        return;
    }
    let action = request.action.clone();
    let job_id = request.job_id.clone();
    let scheduler = database.clone();
    let result = fileid_rt::task::spawn_blocking(move || crate::util::qos::interactive(|| {
        if request.action == "scoreTakes" {
            let Some(database) = database else {
                bail!("FileID couldn't open its library. Quit and reopen FileID.")
            };
            return score_takes(&database, &request).map(|response| (response, None));
        }
        if request.action == "enqueueTimeline" {
            let Some(database) = database else {
                bail!("FileID couldn't open its library. Quit and reopen FileID.")
            };
            let (model, ffmpeg) = (super::timeline::installed_model(), super::timeline_media::available());
            let (id, response) = super::timeline::enqueue(&mut database.lock(), &request, model, ffmpeg)?;
            return Ok((response, Some(id)));
        }
        execute_with_index(database, index, request).map(|response| (response, None))
    }))
    .await;
    let response = match result {
        Ok(Ok((response, queued))) => {
            if let Some(database) = scheduler {
                let resumed = match (action == "resumeJob", job_id.clone()) {
                    (true, Some(id)) => super::timeline::with_db(&database, move |conn| is_job_of_kind(conn, &id, super::timeline::JOB_KIND))
                        .await
                        .unwrap_or(false),
                    _ => false,
                };
                let grouping = action == "enqueueTakeGrouping"
                    || (action == "resumeJob" && job_id.as_deref() == Some(super::take_grouping::JOB_ID));
                if grouping {
                    super::take_grouping::schedule(sink.clone(), database.clone());
                }
                if action == "enqueueFaceRefresh"
                    || (action == "resumeJob" && job_id.as_deref() == Some(super::face_refresh::JOB_ID))
                {
                    super::face_refresh::schedule(sink.clone(), database.clone());
                }
                if let Some(id) = queued.or(if resumed { job_id.clone() } else { None }) {
                    super::timeline::schedule(id, sink.clone(), database);
                }
            }
            if ["pauseJob", "cancelJob"].contains(&action.as_str())
                && let Some(id) = job_id.as_deref() {
                    super::timeline::interrupt(id);
                }
            response
        }
        Ok(Err(error)) => response(&request_id, "error", Some(error.to_string())),
        Err(error) => response(&request_id, "error", Some(error.to_string())),
    };
    sink.send(IpcEvent {
        t: crate::util::civil_time::Timestamp::now(),
        payload: EventPayload::CatalogResponse(Wrap::new(response)),
    })
    .await;
}

const POOLED_READS: [&str; 6] = ["search", "detail", "jobs", "proposeNames", "autoTakeGroups", "similarGroups"];

fn execute_with_index(
    database: Option<Arc<Mutex<Connection>>>,
    index: Option<Arc<crate::catalog_index::CatalogIndex>>,
    request: CatalogRequest,
) -> Result<CatalogResponse> {
    let Some(database) = database else {
        bail!("FileID couldn't open its library. Quit and reopen FileID.")
    };
    if let Some(index) = index {
        if request.action == "search" {
            return index.search(&request);
        }
        if ["pauseJob", "resumeJob", "cancelJob"].contains(&request.action.as_str())
            && request.job_id.as_deref() == Some(crate::catalog_index::CatalogIndex::job_id().as_str())
        {
            if request.request_id.is_empty() || request.request_id.chars().count() > 200 {
                bail!("Invalid catalog request")
            }
            index.control(&request)?;
            let mut result = response(&request.request_id, "ok", None);
            result.jobs = jobs(&database.lock())?;
            return Ok(result);
        }
    }
    // Reads run on a pooled read-only connection so they never wait on a scan's writes. The name and take-group suggestions
    // also list folders on the source drive, which must not happen while the shared writer is held.
    if POOLED_READS.contains(&request.action.as_str())
        && let Some(mut reader) = crate::db::reader_for(&database)?
    {
        return execute(&mut reader, &request);
    }
    let mut conn = database.lock();
    execute(&mut conn, &request)
}

/// The lock is held only to read files and cached signals, and again to store new ones.
fn score_takes(database: &Mutex<Connection>, request: &CatalogRequest) -> Result<CatalogResponse> {
    use super::catalog_take_auto::{prepare, store, TakeFaceAnalyzer};
    if request.request_id.is_empty() || request.request_id.chars().count() > 200 {
        bail!("Invalid catalog request")
    }
    let ids = request.file_ids.as_deref().ok_or_else(|| format_err!("File IDs required"))?;
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    let scored = {
        let mut workers = crate::apple::faces::VisionFaces::load_workers();
        let job = prepare(&database.lock(), ids, workers[0].id())?;
        super::catalog_take_auto::compute_with(job, &mut workers)
    };
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    let scored = super::catalog_take_auto::YuNetFaces::with_loaded(|faces| -> Result<_> {
        let job = prepare(&database.lock(), ids, faces.id())?;
        Ok(super::catalog_take_auto::compute(job, faces))
    })?;
    if let Err(error) = store(&database.lock(), &scored) {
        fileid_log::warn!(%error, "take scores were not cached");
    }
    let mut result = response(&request.request_id, "ok", None);
    result.take_qualities = Some(scored.qualities);
    Ok(result)
}

pub(crate) fn response(id: &str, status: &str, message: Option<String>) -> CatalogResponse {
    CatalogResponse {
        request_id: id.into(),
        status: status.into(),
        message,
        hits: vec![],
        chapters: vec![],
        jobs: vec![],
        events: None,
        takes: None,
        recommendation: None,
        suggested_take_groups: None,
        take_groups: None,
        take_qualities: None,
        take_goal_ranking: None,
        similar_groups: None,
        similar_group_total: None,
    }
}

pub fn execute(conn: &mut Connection, request: &CatalogRequest) -> Result<CatalogResponse> {
    if request.request_id.is_empty() || request.request_id.chars().count() > 200 {
        bail!("Invalid catalog request")
    }
    if request
        .timeline_mode
        .as_deref()
        .is_some_and(|mode| !["sampled", "moments"].contains(&mode))
    {
        bail!("Invalid timeline analysis mode")
    }
    let mut result = response(&request.request_id, "ok", None);
    match request.action.as_str() {
        "search" => {
            let (mode, query, limit, files_only) = super::catalog_search::validate(request)?;
            if mode != "keyword" {
                bail!("Picture search isn't available right now. Search by keyword instead.")
            }
            let root = super::roots::RootScope::load(conn, request.root_id)?;
            result.hits = super::catalog_search::select(search(conn, query, &[], root.as_ref())?, limit, files_only);
        }
        "detail" => {
            result.chapters = chapters(
                conn,
                request
                    .file_id
                    .ok_or_else(|| format_err!("File selection required"))?,
            )?;
        }
        "saveChapter" => {
            let c = request
                .chapter
                .as_ref()
                .ok_or_else(|| format_err!("Chapter required"))?;
            if c.id.is_empty()
                || c.id.chars().count() > 200
                || c.title.trim().is_empty()
                || c.title.chars().count() > 200
                || c.summary.chars().count() > 4000
                || !c.start_seconds.is_finite()
                || !c.end_seconds.is_finite()
                || c.start_seconds < 0.0
                || c.end_seconds < c.start_seconds
            {
                bail!("Invalid chapter")
            }
            let tx = conn.transaction()?;
            let (size, modified): (i64, Option<f64>) = tx.query_row(
                "SELECT size_bytes,modified_at FROM files WHERE id=?1",
                [c.file_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let revision = format!(
                "{}:{}",
                size,
                modified
                    .map(|m| m.to_bits().to_string())
                    .unwrap_or_else(|| "unknown".into())
            );
            let owner: Option<i64> = tx
                .query_row("SELECT file_id FROM catalog_chapters WHERE id=?1", [&c.id], |r| {
                    r.get(0)
                })
                .optional()?;
            if owner.is_some_and(|owner| owner != c.file_id) {
                bail!("Chapter belongs to another file")
            }
            let before = chapters(&tx, c.file_id)?.into_iter().find(|chapter| chapter.id == c.id);
            let mut saved = c.clone();
            saved.source_revision.clone_from(&revision);
            saved.model_version = "user".into();
            saved.confidence = 1.0;
            saved.user_edited = true;
            saved.stale = false;
            tx.execute("INSERT INTO catalog_chapters(id,file_id,start_seconds,end_seconds,title,summary,source_revision,model_version,confidence,user_edited,stale) VALUES(?1,?2,?3,?4,?5,?6,?7,'user',1,1,0) ON CONFLICT(id) DO UPDATE SET start_seconds=excluded.start_seconds,end_seconds=excluded.end_seconds,title=excluded.title,summary=excluded.summary,source_revision=excluded.source_revision,model_version='user',confidence=1,user_edited=1,stale=0", params![c.id,c.file_id,c.start_seconds,c.end_seconds,c.title,c.summary,revision])?;
            journal_chapter(&tx, c.file_id, &c.id, before.as_ref(), Some(&saved))?;
            tx.commit()?;
            result.chapters = chapters(conn, c.file_id)?;
        }
        "deleteChapter" => {
            let id = request
                .chapter_id
                .as_deref()
                .ok_or_else(|| format_err!("Chapter required"))?;
            let file = request
                .file_id
                .ok_or_else(|| format_err!("File selection required"))?;
            let tx = conn.transaction()?;
            let before = chapters(&tx, file)?
                .into_iter()
                .find(|chapter| chapter.id == id)
                .ok_or_else(|| format_err!("Chapter no longer available"))?;
            tx.execute(
                "DELETE FROM catalog_chapters WHERE id=?1 AND file_id=?2",
                params![id, file],
            )?;
            journal_chapter(&tx, file, id, Some(&before), None)?;
            tx.commit()?;
        }
        "undoChapterEdit" => {
            let file = request
                .file_id
                .ok_or_else(|| format_err!("File selection required"))?;
            let tx = conn.transaction()?;
            let (id,inverse,after): (String,String,String) = tx.query_row("SELECT o.id,o.inverse_json,c.after_json FROM catalog_operations o JOIN catalog_corrections c ON c.id=o.id WHERE c.file_id=?1 AND c.kind='chapter' AND o.state='completed' ORDER BY o.rowid DESC LIMIT 1", [file], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            if let Some(mut before) = fileid_json::from_str::<Option<CatalogChapter>>(&inverse)? {
                let (size, modified): (i64, Option<f64>) =
                    tx.query_row("SELECT size_bytes,modified_at FROM files WHERE id=?1", [file], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })?;
                let revision = format!(
                    "{}:{}",
                    size,
                    modified
                        .map(|m| m.to_bits().to_string())
                        .unwrap_or_else(|| "unknown".into())
                );
                before.stale |= before.source_revision != revision;
                tx.execute("INSERT INTO catalog_chapters(id,file_id,start_seconds,end_seconds,title,summary,source_revision,model_version,confidence,user_edited,stale) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET start_seconds=excluded.start_seconds,end_seconds=excluded.end_seconds,title=excluded.title,summary=excluded.summary,source_revision=excluded.source_revision,model_version=excluded.model_version,confidence=excluded.confidence,user_edited=excluded.user_edited,stale=excluded.stale",params![before.id,file,before.start_seconds,before.end_seconds,before.title,before.summary,before.source_revision,before.model_version,before.confidence,before.user_edited,before.stale])?;
            } else if let Some(after) = fileid_json::from_str::<Option<CatalogChapter>>(&after)? {
                tx.execute(
                    "DELETE FROM catalog_chapters WHERE id=?1 AND file_id=?2",
                    params![after.id, file],
                )?;
            }
            tx.execute("UPDATE catalog_operations SET state='undone' WHERE id=?1", [id])?;
            tx.commit()?;
            result.chapters = chapters(conn, file)?;
        }
        "jobs" => result.jobs = jobs(conn)?,
        "pauseJob" | "resumeJob" | "cancelJob" => {
            // Only jobs with a worker in this engine can change state.
            let id = request.job_id.as_deref().unwrap_or_default();
            let tx = conn.transaction()?;
            if !is_job_of_kind(&tx, id, super::timeline::JOB_KIND)?
                && !is_job_of_kind(&tx, id, super::take_grouping::JOB_KIND)?
                && !is_job_of_kind(&tx, id, super::face_refresh::JOB_KIND)?
            {
                bail!("This job has no supported worker in this engine.")
            }
            let current: String = tx.query_row("SELECT state FROM catalog_jobs WHERE id=?1", [id], |r| r.get(0))?;
            if !["queued", "running", "paused"].contains(&current.as_str())
                || (request.action == "resumeJob" && current != "paused")
            {
                bail!("This job cannot make that transition")
            }
            let target = match request.action.as_str() {
                "pauseJob" => "paused",
                "resumeJob" => "queued",
                _ => "cancelled",
            };
            tx.execute(
                "UPDATE catalog_jobs SET state=?1,updated_at=?2 WHERE id=?3",
                params![target, crate::util::civil_time::Timestamp::now().unix_millis() as f64 / 1000.0, id],
            )?;
            tx.commit()?;
            result.jobs = jobs(conn)?;
        }
        "enqueueTimeline" => {
            let (model, ffmpeg) = (super::timeline::installed_model(), super::timeline_media::available());
            return Ok(super::timeline::enqueue(conn, request, model, ffmpeg)?.1);
        }
        "autoTakeGroups" => {
            let (offset, limit) = super::catalog_take_auto::page_bounds(request.offset, request.limit)?;
            result.take_groups = Some(super::catalog_take_auto::discover(conn, offset, limit)?);
        }
        "enqueueTakeGrouping" => return super::take_grouping::enqueue(conn, request),
        "takeGroupProposals" => return super::take_grouping::proposals(conn, request),
        "enqueueFaceRefresh" => {
            return super::face_refresh::enqueue(conn, request, super::face_refresh::current_model().as_deref());
        }
        "decideTakeGroup" => {
            let decision = request.take_decision.as_ref().ok_or_else(|| format_err!("Decision required"))?;
            super::catalog_take_auto::decide(conn, decision)?;
        }
        "proposeNames" => {
            result.hits = super::catalog_names::propose(conn, request)?;
        }
        "learnNames" => result.hits = super::catalog_names::learn(conn, request)?,
        "namePreferences" => result.hits = super::catalog_names::preferences(conn)?,
        "resetNamePreferences" => result.hits = super::catalog_names::reset(conn)?,
        "unlearnNames" => result.hits = super::catalog_names::unlearn(conn, request)?,
        "rankTakesWithGoal" => {
            let goal = request.query.as_deref().unwrap_or("").trim();
            let ids = request.file_ids.as_deref().unwrap_or(&[]);
            if goal.is_empty() || goal.chars().count() > 500 || !(2..=100).contains(&ids.len()) {
                bail!("Invalid goal ranking request")
            }
            result.take_goal_ranking = Some(Box::new(super::catalog_take_auto::goal_unavailable(goal, ids)));
        }
        "scoreTakes" => bail!("Scoring runs outside the catalog lock"),
        "similarGroups" => return super::catalog_similar::page(conn, request),
        "acceptFaceGrouping" => return super::face_grouping::accept(request),
        "removeFaceGrouping" => bail!("Face grouping is removed outside the catalog lock"),
        "listEvents" | "suggestTakeGroups" | "saveEvent" | "deleteEvent" | "undoEventEdit" | "takeGroup"
        | "setTakeFeedback" | "undoTakeFeedback" => {
            crate::commands::catalog_takes::execute(conn, request, &mut result)?;
        }
        _ => bail!("Unknown catalog action"),
    }
    Ok(result)
}

fn journal_chapter(
    conn: &Connection,
    file: i64,
    chapter_id: &str,
    before: Option<&CatalogChapter>,
    after: Option<&CatalogChapter>,
) -> Result<()> {
    let id = crate::util::uuid::Uuid::new_v4().to_string();
    let now = crate::util::civil_time::Timestamp::now().unix_millis() as f64 / 1000.0;
    let before_json = fileid_json::to_string(&before)?;
    let after_json = fileid_json::to_string(&after)?;
    let plan = fileid_json::json!({"kind":"chapter","chapterID":chapter_id}).to_string();
    conn.execute("INSERT INTO catalog_corrections(id,file_id,kind,before_json,after_json,created_at) VALUES(?1,?2,'chapter',?3,?4,?5)",params![id,file,before_json,after_json,now])?;
    conn.execute(
        "INSERT INTO catalog_operations(id,plan_json,inverse_json,state,created_at) VALUES(?1,?2,?3,'completed',?4)",
        params![id, plan, before_json, now],
    )?;
    Ok(())
}

pub(crate) fn chapters(conn: &Connection, file: i64) -> Result<Vec<CatalogChapter>> {
    let mut statement = conn.prepare("SELECT id,file_id,start_seconds,end_seconds,title,summary,source_revision,model_version,confidence,user_edited,stale FROM catalog_chapters WHERE file_id=?1 ORDER BY start_seconds,id")?;
    let rows = statement
        .query_map([file], |r| {
            Ok(CatalogChapter {
                id: r.get(0)?,
                file_id: r.get(1)?,
                start_seconds: r.get(2)?,
                end_seconds: r.get(3)?,
                title: r.get(4)?,
                summary: r.get(5)?,
                source_revision: r.get(6)?,
                model_version: r.get(7)?,
                confidence: r.get(8)?,
                user_edited: r.get(9)?,
                stale: r.get(10)?,
            })
        })?
        .collect::<fileid_sqlite::Result<_>>()?;
    Ok(rows)
}

pub(crate) fn jobs(conn: &Connection) -> Result<Vec<CatalogJob>> {
    let mut statement = conn.prepare("SELECT id,kind,file_ids_json,state,progress,error,created_at,updated_at FROM catalog_jobs ORDER BY created_at DESC LIMIT 200")?;
    let rows = statement
        .query_map([], |r| {
            let json: Option<String> = r.get(2)?;
            let ids = json.and_then(|json| fileid_json::from_str(&json).ok()).unwrap_or_default();
            Ok(CatalogJob {
                id: r.get(0)?,
                kind: r.get(1)?,
                file_ids: ids,
                state: r.get(3)?,
                progress: r.get(4)?,
                error: r.get(5)?,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
            })
        })?
        .collect::<fileid_sqlite::Result<_>>()?;
    Ok(rows)
}

pub(crate) fn jobs_of_kind(conn: &Connection, kind: &str) -> Result<Vec<CatalogJob>> {
    Ok(jobs(conn)?.into_iter().filter(|job| job.kind == kind).collect())
}

pub(crate) fn is_job_of_kind(conn: &Connection, id: &str, kind: &str) -> Result<bool> {
    Ok(conn
        .query_row("SELECT kind FROM catalog_jobs WHERE id=?1", [id], |r| r.get::<_, String>(0))
        .optional()?
        .is_some_and(|found| found == kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chapter_evidence_is_searchable_and_stale_after_source_change() {
        let mut conn = crate::db::test_support::memory_db();
        crate::db::test_support::insert_file(&conn, 1, "/internal/Family Birthday.mov", "video");
        let request:CatalogRequest=fileid_json::from_value(fileid_json::json!({"requestID":"save","action":"saveChapter","chapter":{"id":"gift","fileID":1,"startSeconds":12.5,"endSeconds":20.0,"title":"Gift Opening","summary":"Grandma opens presents","sourceRevision":"untrusted","modelVersion":"untrusted","confidence":0.0,"userEdited":false,"stale":true}})).unwrap();
        let saved = execute(&mut conn, &request).unwrap();
        assert_eq!(saved.chapters[0].model_version, "user");
        assert!(saved.chapters[0].user_edited);
        let query: CatalogRequest = fileid_json::from_value(
            fileid_json::json!({"requestID":"search","action":"search","query":"Grandma presents"}),
        )
        .unwrap();
        let hits = execute(&mut conn, &query).unwrap().hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].start_seconds, Some(12.5));
        conn.execute("INSERT INTO catalog_events(id,title) VALUES('birthday','Birthday')", [])
            .unwrap();
        conn.execute("INSERT INTO catalog_take_scores(event_id,file_id,outcome_score,quality_score,confidence,explanation,source_revision,model_version,preferred) VALUES('birthday',1,0.9,0.5,0.8,'Fixture','old','fixture',1)",[]).unwrap();
        conn.execute("UPDATE files SET size_bytes=200 WHERE id=1", []).unwrap();
        let take: (bool, bool) = conn
            .query_row(
                "SELECT preferred,stale FROM catalog_take_scores WHERE file_id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(take.0 && take.1);
        assert!(execute(&mut conn, &query).unwrap().hits.is_empty());
        let detail: CatalogRequest =
            fileid_json::from_value(fileid_json::json!({"requestID":"detail","action":"detail","fileID":1})).unwrap();
        let detail = execute(&mut conn, &detail).unwrap();
        assert_eq!(detail.chapters[0].title, "Gift Opening");
        assert!(detail.chapters[0].stale);
        let reopened = execute(&mut conn, &request).unwrap();
        assert!(!reopened.chapters[0].stale);
        conn.execute("UPDATE catalog_operations SET created_at=999999999999 WHERE rowid=(SELECT MIN(rowid) FROM catalog_operations)",[]).unwrap();
        let undo: CatalogRequest =
            fileid_json::from_value(fileid_json::json!({"requestID":"undo","action":"undoChapterEdit","fileID":1}))
                .unwrap();
        assert!(execute(&mut conn, &undo).unwrap().chapters[0].stale);
        assert!(execute(&mut conn, &undo).unwrap().chapters.is_empty());
        assert!(execute(&mut conn, &undo).is_err());
    }

    fn save_chapter(conn: &mut Connection, chapter: CatalogChapter) -> Result<CatalogResponse> {
        let mut request: CatalogRequest = fileid_json::from_value(fileid_json::json!({"requestID":"save","action":"saveChapter"})).unwrap();
        request.chapter = Some(chapter);
        execute(conn, &request)
    }

    fn chapter(id: &str, file: i64, start: f64, end: f64, title: &str) -> CatalogChapter {
        CatalogChapter {
            id: id.into(),
            file_id: file,
            start_seconds: start,
            end_seconds: end,
            title: title.into(),
            summary: String::new(),
            source_revision: String::new(),
            model_version: "user".into(),
            confidence: 1.0,
            user_edited: true,
            stale: false,
        }
    }

    #[test]
    fn a_chapter_cannot_replace_another_files_chapter_and_bad_times_are_refused() {
        let mut conn = crate::db::test_support::memory_db();
        crate::db::test_support::insert_file(&conn, 1, "/internal/1.mov", "video");
        crate::db::test_support::insert_file(&conn, 2, "/internal/2.mov", "video");
        save_chapter(&mut conn, chapter("one", 1, 2.0, 3.0, "One")).unwrap();
        assert!(save_chapter(&mut conn, chapter("one", 2, 5.0, 6.0, "Taken over")).is_err());
        let kept: (i64, f64, String) = conn
            .query_row("SELECT file_id,start_seconds,title FROM catalog_chapters WHERE id='one'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(kept, (1, 2.0, "One".to_owned()), "the other file's chapter is untouched");
        for bad in [
            chapter("two", 2, -1.0, 3.0, "Two"),
            chapter("two", 2, 4.0, 3.0, "Two"),
            chapter("two", 2, 1.0, f64::INFINITY, "Two"),
            chapter("two", 2, f64::NAN, 3.0, "Two"),
            chapter("two", 2, 1.0, 3.0, "   "),
            chapter("two", 2, 1.0, 3.0, &"x".repeat(201)),
            chapter("", 2, 1.0, 3.0, "Two"),
        ] {
            let shown = format!("{bad:?}");
            assert!(save_chapter(&mut conn, bad).is_err(), "{shown}");
        }
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM catalog_chapters", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1, "nothing invalid was stored");
        let journaled: i64 = conn.query_row("SELECT COUNT(*) FROM catalog_corrections", [], |r| r.get(0)).unwrap();
        assert_eq!(journaled, 1, "only the valid save was journaled");
    }

    #[test]
    fn passages_observations_and_coverage_go_stale_when_the_source_changes() {
        let mut conn = crate::db::test_support::memory_db();
        for id in [1, 2] {
            crate::db::test_support::insert_file(&conn, id, &format!("/internal/{id}.mov"), "video");
            conn.execute(
                "INSERT INTO catalog_passages(id,file_id,start_seconds,end_seconds,text,source_revision,model_version,confidence) VALUES(?1,?2,1,2,'grandma sings happy birthday','100:10','speech',0.9)",
                params![format!("passage-{id}"), id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO catalog_coverage(id,file_id,start_seconds,end_seconds,status,source_revision,model_version) VALUES(?1,?2,0,5,'verified','100:10','speech')",
                params![format!("coverage-{id}"), id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO catalog_observations(id,file_id,start_seconds,end_seconds,source_revision,model_version,confidence,user_edited) VALUES(?1,?2,1,2,'100:10','faces',0.9,1)",
                params![format!("observation-{id}"), id],
            )
            .unwrap();
        }
        let query: CatalogRequest =
            fileid_json::from_value(fileid_json::json!({"requestID":"search","action":"search","query":"grandma birthday"})).unwrap();
        let state = |conn: &Connection, id: i64| -> (bool, String, bool) {
            conn.query_row(
                "SELECT p.stale,c.status,o.stale FROM catalog_passages p JOIN catalog_coverage c ON c.file_id=p.file_id \
                 JOIN catalog_observations o ON o.file_id=p.file_id WHERE p.file_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
        };
        conn.execute("UPDATE files SET scanned_at=5 WHERE id=1", []).unwrap();
        assert_eq!(state(&conn, 1), (false, "verified".into(), false), "a rescan of an unchanged file keeps its evidence");
        assert_eq!(execute(&mut conn, &query).unwrap().hits.iter().filter(|h| h.file_id == 1).count(), 1);

        conn.execute("UPDATE files SET size_bytes=200 WHERE id=1", []).unwrap();
        assert_eq!(state(&conn, 1), (true, "stale".into(), true));
        assert_eq!(state(&conn, 2), (false, "verified".into(), false), "another file keeps its evidence");
        conn.execute("UPDATE files SET modified_at=11 WHERE id=2", []).unwrap();
        assert_eq!(state(&conn, 2), (true, "stale".into(), true));
        assert!(execute(&mut conn, &query).unwrap().hits.is_empty(), "stale transcripts never answer a search");
    }

    #[test]
    fn name_and_take_group_suggestions_run_on_the_pooled_reader_not_the_shared_writer() {
        for action in ["proposeNames", "autoTakeGroups"] {
            assert!(POOLED_READS.contains(&action), "{action}");
        }
        let dir = std::env::temp_dir().join(format!("fileid-catalog-reader-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let writer = crate::db::open_writer(&dir.join("fileid.sqlite")).unwrap();
        crate::db::test_support::insert_file(&writer, 1, "/internal/IMG_0001.jpg", "image");
        let database = Arc::new(Mutex::new(writer));
        for value in [
            fileid_json::json!({"requestID":"names","action":"proposeNames","fileIDs":[1],"naming":{"style":"short","maxLength":40}}),
            fileid_json::json!({"requestID":"takes","action":"autoTakeGroups"}),
        ] {
            let request: CatalogRequest = fileid_json::from_value(value).unwrap();
            let reply = execute_with_index(Some(database.clone()), None, request).unwrap();
            assert_eq!(reply.status, "ok");
        }
        drop(database);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub(crate) fn search(conn: &Connection, query: &str, kinds: &[String], root: Option<&super::roots::RootScope>) -> Result<Vec<CatalogHit>> {
    super::catalog_retrieval::search(conn, query, kinds, &[], &[], None, root)
}
