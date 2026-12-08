use fileid_rt::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use fileid_rt::process::Command;
use fileid_rt::time::{Duration, Instant, timeout};
#[cfg(unix)]
use std::process::Stdio;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fileid-rt-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[fileid_rt::test]
async fn buffered_reads_split_lines_and_fill_buf() {
    let text: &[u8] = b"one\r\ntwo\nthree";
    let mut lines = BufReader::with_capacity(2, text).lines();
    let mut out = Vec::new();
    while let Some(line) = lines.next_line().await.unwrap() {
        out.push(line);
    }
    assert_eq!(out, ["one", "two", "three"]);

    let mut reader = BufReader::new(&b"abc\ndef"[..]);
    let first = reader.fill_buf().await.unwrap().to_vec();
    assert_eq!(first, b"abc\ndef");
    reader.consume(4);
    let mut line = String::new();
    assert_eq!(reader.read_line(&mut line).await.unwrap(), 3);
    assert_eq!(line, "def");
    assert!(reader.fill_buf().await.unwrap().is_empty());

    let mut limited = Vec::new();
    (&b"0123456789"[..]).take(4).read_to_end(&mut limited).await.unwrap();
    assert_eq!(limited, b"0123");
}

#[fileid_rt::test]
async fn files_round_trip_through_the_blocking_pool() {
    let dir = scratch("files");
    let path = dir.join("data.bin");
    let payload: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
    let mut file = fileid_rt::fs::File::create(&path).await.unwrap();
    for piece in payload.chunks(70_000) {
        file.write_all(piece).await.unwrap();
    }
    file.flush().await.unwrap();
    drop(file);
    assert_eq!(
        fileid_rt::fs::metadata(&path).await.unwrap().len(),
        payload.len() as u64
    );
    let mut back = Vec::new();
    fileid_rt::fs::File::open(&path)
        .await
        .unwrap()
        .read_to_end(&mut back)
        .await
        .unwrap();
    assert!(back == payload);

    let mut appended = fileid_rt::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .await
        .unwrap();
    appended.write_all(b"tail").await.unwrap();
    appended.flush().await.unwrap();
    assert_eq!(fileid_rt::fs::read(&path).await.unwrap().len(), payload.len() + 4);
    fileid_rt::fs::rename(&path, dir.join("moved")).await.unwrap();
    fileid_rt::fs::write(dir.join("w"), b"x").await.unwrap();
    fileid_rt::fs::remove_file(dir.join("moved")).await.unwrap();
    assert!(fileid_rt::fs::remove_file(dir.join("moved")).await.is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
fn shell(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script);
    command
}

#[cfg(windows)]
fn shell(script: &str) -> Command {
    let mut command = Command::new("cmd");
    command.arg("/C").arg(script);
    command
}

#[fileid_rt::test]
async fn child_output_and_exit_status() {
    let output = shell("echo hello && echo oops 1>&2").output().await.unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "oops");
    let status = shell("exit 3").status().await.unwrap();
    assert_eq!(status.code(), Some(3));
}

#[cfg(unix)]
#[fileid_rt::test]
async fn piped_stdin_and_streamed_stdout() {
    let mut child = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    stdin.write_all(b"a\nb\n").await.unwrap();
    stdin.flush().await.unwrap();
    assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("a"));
    assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("b"));
    drop(stdin);
    assert_eq!(lines.next_line().await.unwrap(), None);
    assert!(child.wait().await.unwrap().success());
    assert_eq!(child.id(), None);
}

#[fileid_rt::test]
async fn wait_can_be_raced_against_a_kill() {
    #[cfg(unix)]
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    #[cfg(windows)]
    let mut child = shell("ping -n 30 127.0.0.1 > NUL").spawn().unwrap();
    let start = Instant::now();
    for _ in 0..3 {
        assert!(timeout(Duration::from_millis(20), child.wait()).await.is_err());
    }
    assert!(child.try_wait().unwrap().is_none());
    child.start_kill().unwrap();
    let status = timeout(Duration::from_secs(5), child.wait()).await.unwrap().unwrap();
    assert!(!status.success());
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(child.start_kill().is_err());
}

#[cfg(unix)]
#[test]
fn kill_on_drop_kills_when_the_runtime_drops_the_owning_task() {
    let runtime = fileid_rt::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    let (pid_tx, pid_rx) = std::sync::mpsc::channel();
    runtime.spawn(async move {
        let mut child = Command::new("sleep").arg("30").kill_on_drop(true).spawn().unwrap();
        pid_tx.send(child.id().unwrap()).unwrap();
        let _ = child.wait().await;
    });
    let pid = pid_rx.recv().unwrap();
    drop(runtime);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let alive = std::process::Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .status()
            .unwrap()
            .success();
        if !alive {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "child {pid} survived its runtime");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
