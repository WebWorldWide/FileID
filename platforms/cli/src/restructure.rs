//! `fileid restructure`. `--plan` is read-only and uses the engine's rule-cascade classifier, so it matches the desktop Restructure tab when no CLIP embeddings exist. `--apply` runs the engine's `RestructureApply` in-process.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fileid_engine::ipc::{RestructureApplyResult, RestructureMove};
use fileid_engine::pipeline::restructure::{
    FileForClassify, PlannedIdentity, ProposedMove, classify,
};
use fileid_engine::pipeline::restructure_apply::RestructureApply;
use fileid_engine::util::error::{Context, Result, bail};
use fileid_engine::util::sync::Mutex;
use fileid_sqlite::params;

use fileid_engine::read::restructure::{
    PLAN_FILES_BY_PATH_SQL, library_root, plan_root_bounds, plan_row_to_file,
};
use fileid_engine::util::path_safety::strip_extended_length;
use fileid_engine::util::read_only::require_all_writable;

use crate::context::{Ctx, display_path, print_json, terminal_text};

const MAX_PRINTED_MOVES: usize = 200;
const CLASSIFY_CHUNK: usize = 4_096;
const PLAN_FILE_COUNT_SQL: &str = "SELECT COUNT(*) FROM files f
 WHERE f.failed = 0
   AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
        OR (f.path_text COLLATE NOCASE >= ?2 AND f.path_text COLLATE NOCASE < ?3))";

#[derive(Debug)]
struct PlanSpool {
    path: PathBuf,
}

impl PlanSpool {
    fn create() -> Result<(Self, BufWriter<File>)> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fileid-restructure-{}-{nonce}-{seq}.ndjson",
            std::process::id()
        ));
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options
            .open(&path)
            .with_context(|| format!("creating restructure spool {}", path.display()))?;
        Ok((Self { path }, BufWriter::new(file)))
    }

    fn iter(&self) -> Result<SpoolMoveIter> {
        let file = File::open(&self.path)
            .with_context(|| format!("opening restructure spool {}", self.path.display()))?;
        Ok(SpoolMoveIter {
            lines: BufReader::new(file).lines(),
        })
    }
}

impl Drop for PlanSpool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct SpoolMoveIter {
    lines: std::io::Lines<BufReader<File>>,
}

impl Iterator for SpoolMoveIter {
    type Item = Result<RestructureMove>;

    fn next(&mut self) -> Option<Self::Item> {
        self.lines.next().map(|line| {
            let line = line.context("reading restructure spool")?;
            fileid_json::from_str(&line).context("decoding restructure spool row")
        })
    }
}

struct CategoryReport {
    category: String,
    count: u64,
}

fileid_json::object!(ser CategoryReport {
    category: "category",
    count: "count",
});

struct PlanReport<'a> {
    command: &'static str,
    plan: bool,
    library_root: String,
    file_count: u64,
    move_count: u64,
    categories: &'a [CategoryReport],
}

fileid_json::object!(ser PlanReport<'a> {
    command: "command",
    plan: "plan",
    library_root: "libraryRoot",
    file_count: "fileCount",
    move_count: "moveCount",
    categories: "categories",
});

struct DryRunReport {
    command: &'static str,
    mode: &'static str,
    dry_run: bool,
    use_symlinks: bool,
    library_root: String,
    move_count: u64,
    apply_refused: Option<String>,
}

fileid_json::object!(ser DryRunReport {
    command: "command",
    mode: "mode",
    dry_run: "dryRun",
    use_symlinks: "useSymlinks",
    library_root: "libraryRoot",
    move_count: "moveCount",
    apply_refused: "applyRefused" [skip = Option::is_none],
});

#[derive(Clone, Copy)]
struct ApplyOptions {
    dry_run: bool,
    symlinks: bool,
    yes: bool,
}

pub fn run(
    ctx: &Ctx,
    plan: bool,
    apply: bool,
    dry_run: bool,
    symlinks: bool,
    yes: bool,
    root: Option<PathBuf>,
) -> Result<()> {
    if plan && apply {
        bail!("--plan and --apply are mutually exclusive; choose one");
    }
    // Neither flag is the read-only plan; every branch keys off `apply`.
    ctx.require_db_exists()?;
    let conn = fileid_engine::db::open_read(&ctx.db)?;

    let library_files = conn
        .query_row("SELECT COUNT(*) FROM files WHERE failed = 0", [], |r| {
            r.get::<_, i64>(0)
        })?
        .max(0) as u64;
    if library_files == 0 {
        if ctx.json {
            print_json(&fileid_json::json!({
                "command": "restructure", "plan": true, "fileCount": 0, "moves": [],
            }));
        } else {
            println!("Library is empty — nothing to restructure. Run `fileid scan <path>` first.");
        }
        return Ok(());
    }

    let library_root = resolve_library_root(&conn, root)?;
    let (root_text, root_prefix, root_upper) = plan_root_bounds(&library_root.to_string_lossy());
    let file_count = conn
        .query_row(
            PLAN_FILE_COUNT_SQL,
            params![root_text, root_prefix, root_upper],
            |r| r.get::<_, i64>(0),
        )?
        .max(0) as u64;
    if file_count == 0 {
        bail!(
            "no scanned files are under {}. Run `fileid scan` on that folder first.",
            library_root.display()
        );
    }
    let needs_spool = apply || ctx.json;
    let (spool, mut spool_writer) = if needs_spool {
        let (spool, writer) = PlanSpool::create()?;
        (Some(spool), Some(writer))
    } else {
        (None, None)
    };
    let mut counts: HashMap<String, u64> = HashMap::new();
    let mut sample = Vec::with_capacity(MAX_PRINTED_MOVES);
    let mut move_count = 0_u64;
    let mut chunk = Vec::with_capacity(CLASSIFY_CHUNK);
    let mut stmt = conn.prepare(PLAN_FILES_BY_PATH_SQL)?;
    let mut rows = stmt.query(params![root_text, root_prefix, root_upper])?;
    while let Some(row) = rows.next()? {
        chunk.push(plan_row_to_file(row)?);
        if chunk.len() >= CLASSIFY_CHUNK {
            absorb_chunk(
                &mut chunk,
                &library_root,
                &mut counts,
                &mut sample,
                &mut move_count,
                &mut spool_writer,
            )?;
        }
    }
    absorb_chunk(
        &mut chunk,
        &library_root,
        &mut counts,
        &mut sample,
        &mut move_count,
        &mut spool_writer,
    )?;
    if let Some(mut writer) = spool_writer {
        writer.flush().context("flushing restructure spool")?;
    }
    drop(rows);
    drop(stmt);
    drop(conn);

    let mut counts: Vec<CategoryReport> = counts
        .into_iter()
        .map(|(category, count)| CategoryReport { category, count })
        .collect();
    counts.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.category.cmp(&b.category))
    });

    if apply {
        return apply_spooled(
            ctx,
            &library_root,
            spool.as_ref().expect("apply always creates a spool"),
            &sample,
            move_count,
            ApplyOptions {
                dry_run,
                symlinks,
                yes,
            },
        );
    }

    if ctx.json {
        let report = PlanReport {
            command: "restructure",
            plan: true,
            library_root: library_root.to_string_lossy().into_owned(),
            file_count,
            move_count,
            categories: &counts,
        };
        write_report(
            &report,
            spool.as_ref().expect("JSON plan always creates a spool"),
        )?;
        return Ok(());
    }

    println!("{}", ctx.bold("Proposed restructure (read-only plan):"));
    println!(
        "  Library root: {}",
        display_path(library_root.to_string_lossy().as_ref())
    );
    println!("  Files:        {file_count}");
    println!("  Moves:        {move_count}");
    if move_count == 0 {
        println!("  Nothing to move — the library is already organized.");
        return Ok(());
    }
    println!("  {}", ctx.bold("By category:"));
    for c in &counts {
        println!("    {:<22} {}", terminal_text(&c.category), c.count);
    }
    println!("  {}", ctx.bold("Moves:"));
    for m in &sample {
        let src = m
            .source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| m.source.to_string_lossy().into_owned());
        let dest = rel_to(&library_root, &m.destination);
        println!(
            "    {}  {}  {}",
            terminal_text(&src),
            ctx.dim("→"),
            terminal_text(&dest)
        );
        if let Some(reason) = &m.reason {
            println!(
                "        {}",
                ctx.dim(&format!("{} · {}", m.confidence.as_str(), reason))
            );
        }
    }
    if move_count > MAX_PRINTED_MOVES as u64 {
        println!(
            "    {}",
            ctx.dim(&format!(
                "… and {} more (use --json for the full plan)",
                move_count - MAX_PRINTED_MOVES as u64
            ))
        );
    }
    ctx.progress(&format!(
        "  {}",
        ctx.dim("plan only — nothing moved. Run with --apply to execute (or --apply --dry-run to preview).")
    ));
    Ok(())
}

fn absorb_chunk(
    files: &mut Vec<FileForClassify>,
    library_root: &Path,
    counts: &mut HashMap<String, u64>,
    sample: &mut Vec<ProposedMove>,
    move_count: &mut u64,
    spool: &mut Option<BufWriter<File>>,
) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let identities: HashMap<i64, PlannedIdentity> = files
        .iter()
        .filter_map(|file| {
            file.identity
                .clone()
                .map(|identity| (file.file_id, identity))
        })
        .collect();
    for proposed in classify(files, library_root)
        .into_iter()
        .filter(|proposed| !proposed.is_noop())
    {
        *counts.entry(proposed.category.clone()).or_default() += 1;
        *move_count += 1;
        if sample.len() < MAX_PRINTED_MOVES {
            sample.push(proposed.clone());
        }
        if let Some(writer) = spool.as_mut() {
            fileid_json::to_writer(
                &mut *writer,
                &to_ipc_move(&proposed, identities.get(&proposed.file_id)),
            )
            .context("encoding restructure spool row")?;
            writer
                .write_all(b"\n")
                .context("writing restructure spool row")?;
        }
    }
    files.clear();
    Ok(())
}

fn resolve_library_root(
    conn: &fileid_sqlite::Connection,
    root: Option<PathBuf>,
) -> Result<PathBuf> {
    if let Some(root) = root {
        return Ok(strip_extended_length(
            &std::fs::canonicalize(&root).unwrap_or(root),
        ));
    }
    let (common, _) = library_root(conn)?.context("library has no indexed files")?;
    if common.parent().is_none() {
        bail!(
            "this library's files span multiple top-level locations with no \
             shared parent folder, so there's no safe root to organize into. \
             Re-run with an explicit destination, e.g. `fileid restructure <ROOT>`."
        );
    }
    Ok(common)
}

/// Writes `head` with a trailing `"moves"` array streamed from the spool, so a large plan is never held in memory.
fn write_report(head: &impl fileid_json::ToJson, spool: &PlanSpool) -> Result<()> {
    let moves = spool.iter()?;
    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let mut buf = Vec::with_capacity(512);
    head.write_json(&mut buf);
    buf.pop();
    buf.extend_from_slice(b",\"moves\":[");
    for (index, move_result) in moves.enumerate() {
        let m = move_result?;
        if index > 0 {
            buf.push(b',');
        }
        fileid_json::ToJson::write_json(
            &fileid_json::json!({
                "fileId": m.file_id,
                "source": m.source,
                "destination": m.destination,
                "category": m.category,
                "confidence": m.confidence,
                "reason": m.reason,
            }),
            &mut buf,
        );
        out.write_all(&buf).context("writing JSON output")?;
        buf.clear();
    }
    buf.extend_from_slice(b"]}\n");
    out.write_all(&buf).context("writing JSON output")?;
    out.flush().context("finishing JSON output")?;
    Ok(())
}

fn rel_to(root: &Path, dest: &Path) -> String {
    dest.strip_prefix(root)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| dest.to_string_lossy().into_owned())
}

/// Executes, or with `dry_run` previews, the moves via the engine's `RestructureApply` (the `applyRestructure` IPC path). `--symlinks` previews without relocating originals.
fn apply_spooled(
    ctx: &Ctx,
    library_root: &Path,
    spool: &PlanSpool,
    sample: &[ProposedMove],
    move_count: u64,
    options: ApplyOptions,
) -> Result<()> {
    let ApplyOptions {
        dry_run,
        symlinks,
        yes,
    } = options;
    if move_count == 0 {
        if ctx.json {
            print_json(&fileid_json::json!({
                "command": "restructure", "mode": "apply", "moveCount": 0, "dryRun": dry_run,
            }));
        } else {
            println!(
                "{}",
                ctx.bold("Nothing to move — the library is already organized.")
            );
        }
        return Ok(());
    }

    let verb = if symlinks { "symlink" } else { "move" };
    let refusal = read_only_refusal(spool)?;
    if !dry_run && let Some(sentence) = &refusal {
        bail!("{sentence}");
    }
    let dry_run_notice = refusal.map(|sentence| format!("{sentence} Apply would be refused."));

    if ctx.json && dry_run {
        write_report(
            &DryRunReport {
                command: "restructure",
                mode: "apply",
                dry_run: true,
                use_symlinks: symlinks,
                library_root: library_root.to_string_lossy().into_owned(),
                move_count,
                apply_refused: dry_run_notice.clone(),
            },
            spool,
        )?;
        return Ok(());
    }

    // Human preview only: under `--json` stdout must carry just the result object.
    if !ctx.json {
        println!(
            "{} {} file(s) into {}:",
            if dry_run {
                ctx.bold(&format!("DRY RUN — would {verb}"))
            } else {
                ctx.bold(&format!("Will {verb}"))
            },
            move_count,
            display_path(library_root.to_string_lossy().as_ref()),
        );
        for m in sample {
            let src = m
                .source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| m.source.to_string_lossy().into_owned());
            let dest = rel_to(library_root, &m.destination);
            println!(
                "    {}  {}  {}",
                terminal_text(&src),
                ctx.dim("→"),
                terminal_text(&dest)
            );
        }
        if move_count > MAX_PRINTED_MOVES as u64 {
            println!(
                "    {}",
                ctx.dim(&format!(
                    "… and {} more",
                    move_count - MAX_PRINTED_MOVES as u64
                ))
            );
        }
    }

    if dry_run {
        if let Some(sentence) = &dry_run_notice
            && !ctx.json
        {
            println!("{}", ctx.bold(sentence));
        }
        ctx.progress(&format!("  {}", ctx.dim("dry run — nothing was moved.")));
        return Ok(());
    }

    let prompt = format!(
        "{} {} file(s) under {}?{}",
        if symlinks {
            "Create symlinks for"
        } else {
            "Move"
        },
        move_count,
        library_root.display(),
        if symlinks {
            ""
        } else {
            " Originals are relocated (an undo journal is written)."
        },
    );
    if !ctx.confirm(&prompt, yes) {
        if ctx.json {
            print_json(&fileid_json::json!({
                "command": "restructure", "mode": "apply", "aborted": true,
                "reason": "not_confirmed",
            }));
        } else {
            println!(
                "Aborted — nothing moved. {}",
                ctx.dim("(pass --yes to skip the prompt)")
            );
        }
        return Ok(());
    }

    let conn = fileid_engine::db::open_writer(&ctx.db)?;
    let applier = RestructureApply::new(
        Arc::new(Mutex::new(conn)),
        library_root.to_path_buf(),
        symlinks,
    );
    let result = applier.apply_iter(
        spool.iter()?,
        Some(usize::try_from(move_count).context("restructure plan is too large")?),
    )?;
    let first_failure = applier.take_first_failure();

    if ctx.json {
        print_json(&fileid_json::json!({
            "command": "restructure", "mode": "apply", "dryRun": false,
            "useSymlinks": symlinks,
            "applied": result.applied,
            "failed": result.failed,
            "privilegeError": result.privilege_error,
        }));
        apply_outcome(&result, first_failure.as_deref())?;
        return Ok(());
    }
    let headline = if result.failed > 0 || result.privilege_error.is_some() {
        "Restructure apply did not complete."
    } else {
        "Restructure apply complete."
    };
    println!("{}", ctx.bold(headline));
    println!("  Applied:  {}", result.applied);
    if result.failed > 0 {
        println!("  Failed:   {}", result.failed);
    }
    if let Some(pe) = &result.privilege_error {
        println!("  {} {}", ctx.bold("Symlink privilege:"), terminal_text(pe));
    }
    if let Some(failure) = &first_failure {
        println!("  First failure: {}", terminal_text(failure));
    }
    apply_outcome(&result, first_failure.as_deref())?;
    Ok(())
}

/// The sentence a real apply is refused with when planned sources sit on a read-only drive.
fn read_only_refusal(spool: &PlanSpool) -> Result<Option<String>> {
    let sources = spool.iter()?.flatten().map(|m| PathBuf::from(m.source));
    Ok(require_all_writable(sources)
        .err()
        .map(|refusal| refusal.sentence()))
}

/// Maps an apply result to an exit status. Privilege refusals are not counted in `failed`, so `failed` alone would report success for a run that moved nothing.
fn apply_outcome(result: &RestructureApplyResult, first_failure: Option<&str>) -> Result<()> {
    if let Some(pe) = &result.privilege_error {
        bail!(
            "restructure: symlink mode was refused ({pe}); {} move(s) applied, the rest were abandoned",
            result.applied
        );
    }
    if result.failed > 0 {
        let reason = first_failure
            .map(|f| format!(" (first: {f})"))
            .unwrap_or_default();
        bail!("restructure: {} move(s) failed{reason}", result.failed);
    }
    Ok(())
}

fn to_ipc_move(pm: &ProposedMove, identity: Option<&PlannedIdentity>) -> RestructureMove {
    RestructureMove {
        file_id: pm.file_id,
        source: pm.source.to_string_lossy().into_owned(),
        destination: pm.destination.to_string_lossy().into_owned(),
        category: pm.category.clone(),
        tier: None,
        confidence: pm.confidence.as_str().to_string(),
        reason: pm.reason.clone(),
        content_hash: identity.and_then(|identity| identity.content_hash.clone()),
        size_bytes: identity.map(|identity| identity.size_bytes),
        file_ref: identity.and_then(|identity| identity.file_ref),
        modified_at: identity.map(|identity| identity.modified_at),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn plan_spool_is_private_to_the_owner() {
        use std::os::unix::fs::PermissionsExt as _;
        let (spool, writer) = PlanSpool::create().unwrap();
        drop(writer);
        let mode = std::fs::metadata(&spool.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }

    use super::*;
    use fileid_engine::pipeline::discovery::FileKind;
    use fileid_engine::pipeline::restructure::Confidence;
    use std::path::{Path, PathBuf};

    #[test]
    fn ipc_move_carries_plan_time_identity() {
        let proposed = ProposedMove {
            file_id: 7,
            source: PathBuf::from("/library/incoming/photo.jpg"),
            destination: PathBuf::from("/library/photos/photo.jpg"),
            category: "photo".into(),
            confidence: Confidence::Review,
            reason: None,
        };
        let identity = PlannedIdentity {
            content_hash: Some("aabb".into()),
            size_bytes: 42,
            file_ref: Some(91),
            modified_at: 123.0,
        };
        let move_ = to_ipc_move(&proposed, Some(&identity));
        assert_eq!(move_.content_hash.as_deref(), Some("aabb"));
        assert_eq!(move_.size_bytes, Some(42));
        assert_eq!(move_.file_ref, Some(91));
        assert_eq!(move_.modified_at, Some(123.0));
    }

    #[test]
    #[ignore = "explicit million-file bounded-memory regression"]
    fn million_file_plan_keeps_chunks_and_preview_bounded() {
        let root = Path::new("/library");
        let mut chunk = Vec::with_capacity(CLASSIFY_CHUNK);
        let mut counts = HashMap::new();
        let mut sample = Vec::new();
        let mut move_count = 0_u64;
        let mut spool = None;

        for id in 0..1_000_000_i64 {
            chunk.push(FileForClassify {
                file_id: id,
                source: root.join("incoming").join(format!("photo-{id}.jpg")),
                kind: FileKind::Image,
                modified_unix: 1_704_067_200.0,
                created_unix: None,
                person_name: None,
                location_lat: None,
                location_lon: None,
                has_text: false,
                vlm_proposed: None,
                identity: None,
            });
            assert!(chunk.len() <= CLASSIFY_CHUNK);
            if chunk.len() == CLASSIFY_CHUNK {
                absorb_chunk(
                    &mut chunk,
                    root,
                    &mut counts,
                    &mut sample,
                    &mut move_count,
                    &mut spool,
                )
                .unwrap();
            }
        }
        absorb_chunk(
            &mut chunk,
            root,
            &mut counts,
            &mut sample,
            &mut move_count,
            &mut spool,
        )
        .unwrap();

        assert!(chunk.is_empty());
        assert_eq!(sample.len(), MAX_PRINTED_MOVES);
        assert_eq!(move_count, 1_000_000);
        assert_eq!(counts.get("photo"), Some(&1_000_000));
    }
}
