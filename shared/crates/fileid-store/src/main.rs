//! fileid-db uses the standard library and fileid-store only.
#![forbid(unsafe_code)]
use fileid_store::{Database, Query, Record};
use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const HELP:&str="FileID portable file and tag database
  fileid-db new DB
  fileid-db stats DB
  fileid-db get DB ID
  fileid-db search DB [--kind KIND] [--ext EXT] [--tag TAG]... [--contains TEXT] [--failed] [--count | --limit N]
  fileid-db put DB GENERATION ID BYTES KIND EXT PATH [TAG]...
  fileid-db delete DB GENERATION ID

Search matches exact, case-sensitive fields and all requested tags. Results default to 50 rows.
Use stats to obtain the generation. Put replaces the entire record with failure flag clear.
Delete removes a database record only. Neither operation touches the indexed file.";

fn usage() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, HELP)
}
fn number<T: std::str::FromStr>(s: &str) -> io::Result<T> {
    s.parse().map_err(|_| usage())
}
fn run(args: &[String], mut out: impl Write) -> io::Result<()> {
    if args.is_empty() || matches!(args,[a] if a=="--help"||a=="-h") {
        return writeln!(out, "{HELP}");
    }
    let [action, file, rest @ ..] = args else {
        return Err(usage());
    };
    let path = Path::new(file);
    match (action.as_str(), rest) {
        ("new", []) => {
            Database::create(path, vec![])?;
            writeln!(out, "generation 1")
        }
        ("stats", []) => {
            let db = Database::open(path)?;
            let tags: usize = db.records().iter().map(|r| r.tags.len()).sum();
            let failed = db.records().iter().filter(|r| r.failed).count();
            writeln!(
                out,
                "generation {} files {} tags {tags} failed {failed}",
                db.generation(),
                db.records().len()
            )
        }
        ("get", [id]) => {
            let db = Database::open(path)?;
            let row = db.get(number(id)?).ok_or(io::ErrorKind::NotFound)?;
            writeln!(out, "{row:?}")
        }
        ("search", opts) => {
            let mut query = Query::default();
            let mut limit = None;
            let mut count = false;
            let mut args = opts.iter().map(String::as_str);
            while let Some(arg) = args.next() {
                match arg {
                    "--count" => count = true,
                    "--failed" => query.failed_only = true,
                    "--kind" => query.kind = Some(args.next().ok_or_else(usage)?),
                    "--ext" => query.extension = Some(args.next().ok_or_else(usage)?),
                    "--contains" => query.contains = Some(args.next().ok_or_else(usage)?),
                    "--tag" => query.tags.push(args.next().ok_or_else(usage)?),
                    "--limit" => limit = Some(number::<usize>(args.next().ok_or_else(usage)?)?),
                    _ => return Err(usage()),
                }
            }
            if count && limit.is_some() {
                return Err(usage());
            }
            let db = Database::open(path)?;
            let hits = db.search(&query);
            if count {
                return writeln!(out, "{}", hits.len());
            }
            for r in hits.into_iter().take(limit.unwrap_or(50)) {
                writeln!(out, "{}\t{:?}", r.id, r.path)?;
            }
            Ok(())
        }
        ("put", [generation, id, bytes, kind, ext, name, tags @ ..]) => {
            let row = Record {
                id: number(id)?,
                path: name.clone(),
                bytes: number(bytes)?,
                kind: kind.clone(),
                extension: ext.clone(),
                failed: false,
                tags: tags.to_vec(),
            };
            let next = Database::update(path, number(generation)?, |rows| {
                rows.insert(row.id, row);
                Ok(())
            })?;
            writeln!(out, "generation {next}")
        }
        ("delete", [generation, id]) => {
            let next = Database::update(path, number(generation)?, |rows| {
                rows.remove(&number::<i64>(id)?)
                    .ok_or(io::ErrorKind::NotFound)?;
                Ok(())
            })?;
            writeln!(out, "generation {next}")
        }
        _ => Err(usage()),
    }
}

fn main() -> ExitCode {
    let Ok(args) = env::args_os()
        .skip(1)
        .map(|s| s.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("Arguments must be valid Unicode");
        return ExitCode::FAILURE;
    };
    match run(&args, io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fileid-db: {e}");
            ExitCode::FAILURE
        }
    }
}
