use std::path::PathBuf;
use std::process::{Command, Stdio};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fileid-tui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn redirected_output_is_refused_before_anything_is_drawn_or_opened() {
    let dir = scratch("redirect");
    let db = dir.join("lib.sqlite");
    for db_args in [vec!["--db".into(), db.clone().into_os_string()], Vec::new()] {
        let out = Command::new(env!("CARGO_BIN_EXE_fileid-tui"))
            .args(&db_args)
            .env("LOCALAPPDATA", &dir)
            .env("XDG_DATA_HOME", &dir)
            .env("HOME", &dir)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{db_args:?}");
        assert!(
            out.stdout.is_empty(),
            "no frame is written into the pipe: {:?}",
            out.stdout
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("needs a terminal"), "{stderr}");
    }
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert!(
        left.is_empty(),
        "no library or scratch folder is created: {left:?}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn help_and_usage_errors_still_work_without_a_terminal() {
    let help = Command::new(env!("CARGO_BIN_EXE_fileid-tui"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("fileid-tui"));
    let bad = Command::new(env!("CARGO_BIN_EXE_fileid-tui"))
        .arg("--nope")
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&bad.stderr).contains("needs a terminal"));
}
