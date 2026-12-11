//! `fileid restructure`. Plans through the engine's `plan_restructure`, the planner behind the app's Organize Folders tab (respect stage, semantic passes, rule cascade, learned corrections), so the CLI never plans a move the app would not. `--apply` runs the engine's `RestructureApply` in-process.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fileid_engine::ipc::{RestructureApplyResult, RestructureCategoryCount, RestructureMove};
use fileid_engine::pipeline::restructure_apply::RestructureApply;
use fileid_engine::pipeline::restructure_plan::{PlanFailure, plan_restructure, stored_plan_moves};
use fileid_engine::util::error::{Context, Result, bail};
use fileid_engine::util::sync::Mutex;
use fileid_sqlite::params;

use fileid_engine::read::restructure::{library_root, plan_root_bounds};
use fileid_engine::util::path_safety::strip_extended_length;
use fileid_engine::util::read_only::require_all_writable;

use crate::context::{Ctx, display_path, print_json, terminal_text};

const MAX_PRINTED_MOVES: usize = 200;
const PLAN_FILE_COUNT_SQL: &str = "SELECT COUNT(*) FROM files f
 WHERE f.failed = 0
   AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
        OR (f.path_text COLLATE NOCASE >= ?2 AND f.path_text COLLATE NOCASE < ?3))";

/// A private folder for a paged plan, removed when the command ends, so the CLI never replaces the app's saved plan.
#[derive(Debug)]
struct PlanDir {
    path: PathBuf,
}

impl PlanDir {
    fn create() -> Result<Self> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fileid-restructure-{}-{nonce}-{seq}",
            std::process::id()
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&path)
            .with_context(|| format!("creating restructure plan folder {}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for PlanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The whole plan: inline, or saved in `dir` when it is larger than the preview the engine returns.
struct Plan {
    dir: PlanDir,
    root: String,
    plan_id: Option<String>,
    preview: Vec<RestructureMove>,
    move_count: u64,
    categories: Vec<RestructureCategoryCount>,
}

impl Plan {
    fn moves(&self) -> Result<Box<dyn Iterator<Item = Result<RestructureMove>> + '_>> {
        Ok(match &self.plan_id {
            Some(plan_id) => Box::new(stored_plan_moves(&self.dir.path, plan_id, &self.root)?),
            None => Box::new(self.preview.iter().cloned().map(Ok)),
        })
    }

    fn sample(&self) -> &[RestructureMove] {
        &self.preview[..self.preview.len().min(MAX_PRINTED_MOVES)]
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
    let root_text = library_root.to_string_lossy().into_owned();
    let (bound_root, bound_prefix, bound_upper) = plan_root_bounds(&root_text);
    let file_count = conn
        .query_row(
            PLAN_FILE_COUNT_SQL,
            params![bound_root, bound_prefix, bound_upper],
            |r| r.get::<_, i64>(0),
        )?
        .max(0) as u64;
    if file_count == 0 {
        bail!(
            "no scanned files are under {}. Run `fileid scan` on that folder first.",
            library_root.display()
        );
    }
    if apply && let Err(refusal) = require_all_writable([&library_root]) {
        let sentence = refusal.sentence();
        if !dry_run {
            bail!("{sentence}");
        }
        return report_read_only_dry_run(ctx, &library_root, symlinks, &sentence);
    }

    let plan = make_plan(conn, &root_text)?;
    let mut counts: Vec<CategoryReport> = plan
        .categories
        .iter()
        .map(|c| CategoryReport {
            category: c.category.clone(),
            count: u64::from(c.count),
        })
        .collect();
    counts.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.category.cmp(&b.category))
    });

    if apply {
        return apply_plan(
            ctx,
            &library_root,
            &plan,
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
            library_root: root_text,
            file_count,
            move_count: plan.move_count,
            categories: &counts,
        };
        write_report(&report, &plan)?;
        return Ok(());
    }

    let move_count = plan.move_count;
    println!("{}", ctx.bold("Proposed restructure (read-only plan):"));
    println!("  Library root: {}", display_path(&root_text));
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
    for m in plan.sample() {
        println!(
            "    {}  {}  {}",
            terminal_text(&file_name(&m.source)),
            ctx.dim("→"),
            terminal_text(&rel_to(&library_root, Path::new(&m.destination)))
        );
        if let Some(reason) = &m.reason {
            println!(
                "        {}",
                ctx.dim(&format!("{} · {}", m.confidence, reason))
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

fn make_plan(conn: fileid_sqlite::Connection, root: &str) -> Result<Plan> {
    let dir = PlanDir::create()?;
    let db = Arc::new(Mutex::new(conn));
    let cancel = AtomicBool::new(false);
    let planned = match plan_restructure(&db, root, true, Some(&dir.path), &cancel) {
        Ok(planned) => planned,
        Err(PlanFailure::Root) => {
            bail!(
                "{} isn't an existing folder. Choose the folder again.",
                root
            )
        }
        Err(failure) => bail!("restructure: {failure}"),
    };
    let move_count = planned.total_moves.unwrap_or(planned.moves.len() as u64);
    Ok(Plan {
        dir,
        root: planned.library_root,
        plan_id: planned.plan_id,
        preview: planned.moves,
        move_count,
        categories: planned.category_counts,
    })
}

fn report_read_only_dry_run(
    ctx: &Ctx,
    library_root: &Path,
    symlinks: bool,
    sentence: &str,
) -> Result<()> {
    let notice = format!("{sentence} Apply would be refused.");
    if ctx.json {
        print_json(&fileid_json::json!({
            "command": "restructure", "mode": "apply", "dryRun": true,
            "useSymlinks": symlinks,
            "libraryRoot": library_root.to_string_lossy(),
            "applyRefused": notice,
        }));
    } else {
        println!("{}", ctx.bold(&notice));
        ctx.progress(&format!("  {}", ctx.dim("dry run — nothing was moved.")));
    }
    Ok(())
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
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
fn write_report(head: &impl fileid_json::ToJson, plan: &Plan) -> Result<()> {
    let moves = plan.moves()?;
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
                "tier": m.tier,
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
fn apply_plan(ctx: &Ctx, library_root: &Path, plan: &Plan, options: ApplyOptions) -> Result<()> {
    let move_count = plan.move_count;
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
    let refusal = read_only_refusal(plan)?;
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
            plan,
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
        for m in plan.sample() {
            println!(
                "    {}  {}  {}",
                terminal_text(&file_name(&m.source)),
                ctx.dim("→"),
                terminal_text(&rel_to(library_root, Path::new(&m.destination)))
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
        plan.moves()?,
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
fn read_only_refusal(plan: &Plan) -> Result<Option<String>> {
    let sources = plan.moves()?.flatten().map(|m| PathBuf::from(m.source));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn plan_folder_is_private_to_the_owner() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = PlanDir::create().unwrap();
        let mode = std::fs::metadata(&dir.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        let path = dir.path.clone();
        drop(dir);
        assert!(!path.exists());
    }
}
