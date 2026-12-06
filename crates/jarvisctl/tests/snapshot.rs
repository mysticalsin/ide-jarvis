//! `jarvisctl board --snapshot` prints the stable board snapshot JSON.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn jarvisctl_board_snapshot_prints_the_board_snapshot_json_and_writes_out() {
    let log = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/events.jsonl");
    let log = fs::canonicalize(&log).unwrap_or_else(|err| panic!("sample log: {err}"));
    let dir = std::env::temp_dir().join(format!("jarvis-snapshot-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    let out = dir.join("board-snapshot.json");
    let output = Command::new(env!("CARGO_BIN_EXE_jarvisctl"))
        .args([
            "board",
            log.to_str().expect("log path"),
            "--snapshot",
            "--out",
            out.to_str().expect("out path"),
        ])
        .output()
        .expect("run jarvisctl");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout utf-8");
    let file = fs::read_to_string(&out).unwrap_or_else(|err| panic!("read snapshot: {err}"));
    assert_eq!(file, stdout);
    assert!(stdout.contains("\"schema\": \"jarvis.board.snapshot/v1\""));
    assert!(stdout.contains("\"source\": \"event-log\""));
    assert!(stdout.contains("\"pty-pool\""));
    assert!(stdout.contains("\"SameFamilyReview\""));
    assert!(!stdout.contains("\"label\": \"MOCK\""));
    let _ = fs::remove_dir_all(&dir);
}
