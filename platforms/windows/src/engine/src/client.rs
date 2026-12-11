//! Client side of the engine's NDJSON stdio protocol, for front ends that run
//! the engine binary as a child process (CLI, TUI, GTK).

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::util::error::{Context as _, Result};

use crate::ipc::{
    DiscoveryCompletePayload, Empty, EngineError, FaceClusteringResult, IpcEvent, ScanComplete, ScanPhase, ScanProgress,
    StartScanPayload, Wrap,
};
use crate::util::civil_time::Timestamp;

/// Largest engine frame a client accepts; longer lines are discarded whole.
pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

pub fn engine_exe_name() -> &'static str {
    if cfg!(windows) {
        "FileIDEngine.exe"
    } else {
        "FileIDEngine"
    }
}

/// Find the engine binary: `$FILEID_ENGINE_BIN` / `$FILEID_ENGINE`, beside the
/// current executable, the dev-layout engine target dir, system install dirs,
/// then `PATH`.
pub fn locate_engine() -> Option<PathBuf> {
    let exe = engine_exe_name();
    for var in ["FILEID_ENGINE_BIN", "FILEID_ENGINE"] {
        if let Some(path) = std::env::var_os(var).filter(|value| !value.is_empty()).map(PathBuf::from)
            && path.is_file() {
                return Some(path);
            }
    }
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        candidates.push(dir.join(exe));
        candidates.push(dir.join("fileid-engine"));
        if let Some(platforms) = dir.ancestors().find(|ancestor| ancestor.ends_with("platforms")) {
            for profile in ["release", "debug"] {
                candidates.push(platforms.join("windows/src/engine/target").join(profile).join(exe));
            }
        }
    }
    if cfg!(all(unix, not(target_os = "macos"))) {
        for system in ["/usr/lib/FileID/FileIDEngine", "/usr/libexec/FileID/FileIDEngine", "/usr/lib/FileID/fileid-engine"] {
            candidates.push(PathBuf::from(system));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|dir| dir.join(exe)));
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

pub fn spawn(engine: &Path, envs: &[(&str, &OsStr)], stderr: Stdio) -> std::io::Result<Child> {
    let mut command = Command::new(engine);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(stderr);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.spawn()
}

/// A command a scan conversation sends, written exactly as the matching `IpcCommand`. Front ends that only drive scans encode these two instead of linking the encoder for every command.
pub enum ScanCommand {
    StartScan { id: String, payload: StartScanPayload },
    RunFaceClustering { id: String },
}

impl fileid_json::ToJson for ScanCommand {
    fn write_json(&self, out: &mut Vec<u8>) {
        let (id, tag) = match self {
            Self::StartScan { id, .. } => (id, "startScan"),
            Self::RunFaceClustering { id } => (id, "runFaceClustering"),
        };
        out.extend_from_slice(b"{\"id\":");
        id.write_json(out);
        out.extend_from_slice(b",\"payload\":{\"");
        out.extend_from_slice(tag.as_bytes());
        out.extend_from_slice(b"\":");
        match self {
            Self::StartScan { payload, .. } => payload.write_json(out),
            Self::RunFaceClustering { .. } => Empty {}.write_json(out),
        }
        out.extend_from_slice(b"}}");
    }
}

pub fn send_command<W: Write>(writer: &mut W, command: &ScanCommand) -> Result<()> {
    let mut line = fileid_json::to_vec(command).context("serializing engine command")?;
    line.push(b'\n');
    writer
        .write_all(&line)
        .and_then(|()| writer.flush())
        .context("writing engine command")
}

pub fn start_scan_command(id: &str, root: &Path, rescan: bool) -> ScanCommand {
    ScanCommand::StartScan {
        id: id.to_string(),
        payload: StartScanPayload {
            root_path: root.to_string_lossy().into_owned(),
            root_bookmark: None,
            root_display: None,
            rescan,
            excluded_paths: None,
        },
    }
}

pub enum BoundedLine {
    Eof,
    Line,
    Oversize,
}

/// Read one `\n`-terminated line into `buffer` without ever holding more than
/// `max_bytes`. An oversize line is consumed through its newline and reported
/// as `Oversize`, so the stream resynchronizes on the next frame.
pub fn read_bounded_line<R: BufRead>(reader: &mut R, buffer: &mut Vec<u8>, max_bytes: usize) -> std::io::Result<BoundedLine> {
    buffer.clear();
    let mut draining = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if draining {
                BoundedLine::Oversize
            } else if buffer.is_empty() {
                BoundedLine::Eof
            } else {
                BoundedLine::Line
            });
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let take = newline.unwrap_or(available.len());
        if draining || buffer.len().saturating_add(take) > max_bytes {
            draining = true;
        } else {
            buffer.extend_from_slice(&available[..take]);
        }
        reader.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            if draining {
                buffer.clear();
                return Ok(BoundedLine::Oversize);
            }
            if buffer.last() == Some(&b'\r') {
                buffer.pop();
            }
            return Ok(BoundedLine::Line);
        }
    }
}

pub enum Frame {
    Event(Box<IpcEvent>),
    Oversize,
}

/// Feed every engine event (and every discarded oversize line) to `on_frame`
/// until EOF or until it returns `false`. Blank and non-event lines are skipped.
pub fn read_frames<R: BufRead>(reader: R, max_bytes: usize, mut on_frame: impl FnMut(Frame) -> bool) -> std::io::Result<()> {
    read_lines(reader, max_bytes, |line| match line {
        None => on_frame(Frame::Oversize),
        Some(line) => match fileid_json::from_slice::<IpcEvent>(line) {
            Ok(event) => on_frame(Frame::Event(Box::new(event))),
            Err(_) => true,
        },
    })
}

/// Each bounded line (`None` for a discarded oversize one) until EOF or until `on_line` returns `false`.
fn read_lines<R: BufRead>(mut reader: R, max_bytes: usize, mut on_line: impl FnMut(Option<&[u8]>) -> bool) -> std::io::Result<()> {
    let mut line = Vec::with_capacity(8 * 1024);
    loop {
        let more = match read_bounded_line(&mut reader, &mut line, max_bytes)? {
            BoundedLine::Eof => return Ok(()),
            BoundedLine::Oversize => on_line(None),
            BoundedLine::Line => on_line(Some(&line)),
        };
        if !more {
            return Ok(());
        }
    }
}

/// The engine events a scan conversation acts on, decoded as they are in an [`IpcEvent`]. [`drive_scan`] skips every
/// other event without decoding it, so a front end that only drives scans does not link every event's decoder.
pub enum ScanEvent {
    Progress(ScanProgress),
    PhaseChanged(ScanPhase),
    DiscoveryComplete(DiscoveryCompletePayload),
    ScanComplete(ScanComplete),
    Error(EngineError),
    FaceClusteringComplete(FaceClusteringResult),
}

struct ScanFrame {
    _t: Timestamp,
    payload: ScanPayload,
}

fileid_json::object!(de ScanFrame {
    _t: "t",
    payload: "payload",
});

struct ScanPayload(Option<ScanEvent>);

const SCAN_EVENT_TAGS: [&str; 6] = ["progress", "phaseChanged", "discoveryComplete", "scanComplete", "error", "faceClusteringComplete"];

fn unwrap<T: fileid_json::FromJson>(p: &mut fileid_json::Parser<'_>) -> fileid_json::Result<T> {
    <Wrap<T> as fileid_json::FromJson>::from_json(p).map(|wrapped| wrapped.inner)
}

impl fileid_json::FromJson for ScanPayload {
    fn from_json(p: &mut fileid_json::Parser<'_>) -> fileid_json::Result<Self> {
        let tag = p.begin_tagged(&SCAN_EVENT_TAGS)?;
        let event = match &*tag {
            "progress" => Some(ScanEvent::Progress(unwrap(p)?)),
            "phaseChanged" => Some(ScanEvent::PhaseChanged(unwrap(p)?)),
            "discoveryComplete" => Some(ScanEvent::DiscoveryComplete(fileid_json::FromJson::from_json(p)?)),
            "scanComplete" => Some(ScanEvent::ScanComplete(unwrap(p)?)),
            "error" => Some(ScanEvent::Error(unwrap(p)?)),
            "faceClusteringComplete" => Some(ScanEvent::FaceClusteringComplete(unwrap(p)?)),
            _ => {
                p.skip_value()?;
                None
            }
        };
        p.end_tagged()?;
        Ok(Self(event))
    }
}

pub enum ScanOutcome {
    Complete {
        scan: ScanComplete,
        clustering: FaceClusteringResult,
    },
    Error {
        kind: String,
        message: String,
    },
    Aborted,
}

/// Run one scan conversation over an engine's stdout/stdin after `startScan`
/// was sent: forward every event payload to `on_event`, request face
/// clustering once the scan completes, and return when clustering finishes,
/// the engine reports an error, or the stream ends.
pub fn drive_scan<R: Read, W: Write>(
    stdout: R,
    stdin: &mut W,
    request_id: &str,
    mut on_event: impl FnMut(&ScanEvent),
) -> ScanOutcome {
    let mut scan: Option<ScanComplete> = None;
    let mut outcome = None;
    let read = read_lines(BufReader::new(stdout), MAX_FRAME_BYTES, |line| {
        let Some(Ok(ScanFrame { payload: ScanPayload(Some(event)), .. })) = line.map(fileid_json::from_slice::<ScanFrame>) else {
            return true;
        };
        on_event(&event);
        match event {
            ScanEvent::ScanComplete(complete) => {
                scan = Some(complete);
                let command = ScanCommand::RunFaceClustering {
                    id: format!("{request_id}-face-clustering"),
                };
                if let Err(error) = send_command(stdin, &command) {
                    outcome = Some(ScanOutcome::Error {
                        kind: "face_clustering_start_failed".to_string(),
                        message: error.to_string(),
                    });
                }
            }
            ScanEvent::FaceClusteringComplete(result) => {
                if let Some(scan) = scan.take() {
                    outcome = Some(ScanOutcome::Complete {
                        scan,
                        clustering: result,
                    });
                }
            }
            ScanEvent::Error(error) => {
                outcome = Some(ScanOutcome::Error {
                    kind: error.kind,
                    message: error.message,
                });
            }
            _ => {}
        }
        outcome.is_none()
    });
    if let Some(outcome) = outcome {
        return outcome;
    }
    match (scan, read) {
        (Some(_), _) => ScanOutcome::Error {
            kind: "face_clustering_aborted".to_string(),
            message: "FileID’s helper stopped before it finished grouping faces. Press Group faces in People to try again.".to_string(),
        },
        (None, Err(error)) => ScanOutcome::Error {
            kind: "engine_output_error".to_string(),
            message: error.to_string(),
        },
        (None, Ok(())) => ScanOutcome::Aborted,
    }
}

/// Wait for the engine to exit after stdin EOF, killing it after `timeout`.
pub fn wait_briefly(child: &mut Child, timeout: Duration) -> std::io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return child.wait().map(|_| ());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{CommandPayload, EventPayload, IpcCommand};

    fn stream(events: &[EventPayload]) -> String {
        events
            .iter()
            .map(|payload| fileid_json::to_string(&IpcEvent::now(payload.clone())).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn complete() -> EventPayload {
        EventPayload::ScanComplete(Wrap::new(ScanComplete {
            session_id: "s".into(),
            total_files: 12,
            processed_files: 11,
            failed_files: 1,
            total_seconds: 2.5,
        }))
    }

    fn clustered() -> EventPayload {
        EventPayload::FaceClusteringComplete(Wrap::new(FaceClusteringResult {
            person_count: 3,
            face_count: 9,
            unmatched_faces: 2,
            duration_seconds: 0.4,
            deferred_faces: None,
            review_queued: None,
        }))
    }

    #[test]
    fn scan_completion_requests_face_clustering_before_success() {
        let mut commands = Vec::new();
        let mut seen = 0;
        let input = format!("noise\n\n{}", stream(&[complete(), clustered()]));
        let outcome = drive_scan(input.as_bytes(), &mut commands, "cli-scan", |_| seen += 1);
        let ScanOutcome::Complete { scan, clustering } = outcome else {
            panic!("scan must finish after clustering");
        };
        assert_eq!((scan.processed_files, clustering.person_count, seen), (11, 3, 2));
        let command: IpcCommand = fileid_json::from_slice(&commands).unwrap();
        assert_eq!(command.id, "cli-scan-face-clustering");
        assert!(matches!(command.payload, CommandPayload::RunFaceClustering(_)));
    }

    #[test]
    fn errors_and_early_exit_are_distinct_outcomes() {
        let error = EventPayload::Error(Wrap::new(EngineError::new("models_not_installed", "install")));
        let mut sink = Vec::new();
        let input = stream(&[error, complete()]);
        assert!(matches!(
            drive_scan(input.as_bytes(), &mut sink, "x", |_| {}),
            ScanOutcome::Error { kind, .. } if kind == "models_not_installed"
        ));
        assert!(sink.is_empty(), "nothing after the error is processed");
        assert!(matches!(drive_scan(&b""[..], &mut sink, "x", |_| {}), ScanOutcome::Aborted));
        let input = stream(&[complete()]);
        assert!(matches!(
            drive_scan(input.as_bytes(), &mut sink, "x", |_| {}),
            ScanOutcome::Error { kind, .. } if kind == "face_clustering_aborted"
        ));
    }

    #[test]
    fn frame_reader_rejects_oversize_and_resynchronizes() {
        let event = stream(&[complete()]);
        let input = format!("{}\n{event}\r\n", "x".repeat(event.len() + 2));
        let mut frames = Vec::new();
        read_frames(input.as_bytes(), event.len() + 1, |frame| {
            frames.push(matches!(frame, Frame::Event(_)));
            true
        })
        .unwrap();
        assert_eq!(frames, [false, true]);
    }

    #[test]
    fn frame_reader_bounds_unterminated_input() {
        let mut reader = std::io::Cursor::new(vec![b'x'; 4096]);
        let mut buffer = Vec::new();
        assert!(matches!(read_bounded_line(&mut reader, &mut buffer, 16).unwrap(), BoundedLine::Oversize));
        assert!(buffer.len() <= 16);
        assert!(matches!(read_bounded_line(&mut reader, &mut buffer, 16).unwrap(), BoundedLine::Eof));
    }

    #[test]
    fn scan_commands_encode_as_their_ipc_commands() {
        let start = start_scan_command("cli-scan", Path::new("/tmp/a \"b\""), true);
        let ScanCommand::StartScan { id, payload } = &start else { unreachable!() };
        let full = IpcCommand { id: id.clone(), payload: CommandPayload::StartScan(payload.clone()) };
        assert_eq!(fileid_json::to_vec(&start).unwrap(), fileid_json::to_vec(&full).unwrap());
        let cluster = ScanCommand::RunFaceClustering { id: "x-face-clustering".into() };
        let full = IpcCommand { id: "x-face-clustering".into(), payload: CommandPayload::RunFaceClustering(Empty {}) };
        assert_eq!(fileid_json::to_vec(&cluster).unwrap(), fileid_json::to_vec(&full).unwrap());
    }

    fn as_payload(event: ScanEvent) -> EventPayload {
        match event {
            ScanEvent::Progress(p) => EventPayload::Progress(Wrap::new(p)),
            ScanEvent::PhaseChanged(p) => EventPayload::PhaseChanged(Wrap::new(p)),
            ScanEvent::DiscoveryComplete(p) => EventPayload::DiscoveryComplete(p),
            ScanEvent::ScanComplete(p) => EventPayload::ScanComplete(Wrap::new(p)),
            ScanEvent::Error(p) => EventPayload::Error(Wrap::new(p)),
            ScanEvent::FaceClusteringComplete(p) => EventPayload::FaceClusteringComplete(Wrap::new(p)),
        }
    }

    fn scan_frame(line: &str) -> fileid_json::Result<Option<ScanEvent>> {
        fileid_json::from_slice::<ScanFrame>(line.as_bytes()).map(|frame| frame.payload.0)
    }

    #[test]
    fn scan_events_decode_as_ipc_events_and_others_are_skipped() {
        let progress = r#"{"t":"2026-12-11T00:00:00Z","payload":{"progress":{"_0":{"sessionId":"s","phase":"tagging","total":9,"discovered":9,"processed":3,"failed":1,"filesPerSecond":2.5,"residentMb":10,"availableMb":20}}}}"#;
        let progress = fileid_json::from_slice::<IpcEvent>(progress.as_bytes()).unwrap().payload;
        let scan_events = [
            progress,
            EventPayload::PhaseChanged(Wrap::new(ScanPhase::Tagging)),
            EventPayload::DiscoveryComplete(DiscoveryCompletePayload { total_files: 7 }),
            complete(),
            EventPayload::Error(Wrap::new(EngineError::new("k", "m"))),
            clustered(),
        ];
        for payload in &scan_events {
            let line = fileid_json::to_string(&IpcEvent::now(payload.clone())).unwrap();
            let narrow = as_payload(scan_frame(&line).unwrap().unwrap());
            let full = fileid_json::from_slice::<IpcEvent>(line.as_bytes()).unwrap().payload;
            assert_eq!(fileid_json::to_string(&narrow).unwrap(), fileid_json::to_string(&full).unwrap());
        }
        let other = EventPayload::LibraryWiped(Wrap::new(crate::ipc::LibraryWiped { ok: true, message: None }));
        assert!(scan_frame(&fileid_json::to_string(&IpcEvent::now(other)).unwrap()).unwrap().is_none());
        assert!(scan_frame(r#"{"t":"2026-12-11T00:00:00Z","payload":{"notAnEvent":{"x":[1,{"y":2}]}}}"#).unwrap().is_none());
        for bad in [r#"{"payload":{"scanComplete":{"_0":{}}}}"#, r#"{"t":"2026-12-11T00:00:00Z","payload":{"progress":{"_0":1}}}"#] {
            assert!(scan_frame(bad).is_err());
            assert!(fileid_json::from_slice::<IpcEvent>(bad.as_bytes()).is_err());
        }
    }
}
