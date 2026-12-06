//! `jarvisctl board` prints Archive only when a card is archived.

use std::io::Write;
use std::process::Command;

fn board(jsonl: &str) -> String {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "jarvis-archive-{}-{}.jsonl",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    ));
    let mut file = std::fs::File::create(&path).expect("temp log");
    file.write_all(jsonl.as_bytes()).expect("write log");
    let output = Command::new(env!("CARGO_BIN_EXE_jarvisctl"))
        .args(["board", path.to_str().expect("utf8 path"), "--now", "1000"])
        .output()
        .expect("jarvisctl");
    let _ = std::fs::remove_file(&path);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("stdout utf8")
}

#[test]
fn an_active_card_does_not_print_an_archive_section() {
    let stdout = board(
        "{\"id\":\"e1\",\"seq\":1,\"ts_ms\":1,\"org_id\":\"o\",\"project_id\":\"p\",\"card_id\":\"keep\",\"kind\":{\"type\":\"idea_captured\",\"title\":\"Keep\"}}\n",
    );
    assert!(stdout.contains("Ideas (1)"));
    assert!(
        !stdout.contains("Archive"),
        "an empty archive must not change the projection text:\n{stdout}"
    );
}

#[test]
fn an_archived_card_prints_under_archive_and_not_under_its_lane_or_merge_intelligence() {
    let stdout = board(
        "\
{\"id\":\"e1\",\"seq\":1,\"ts_ms\":1,\"org_id\":\"o\",\"project_id\":\"p\",\"card_id\":\"keep\",\"kind\":{\"type\":\"idea_captured\",\"title\":\"Keep\"}}\n\
{\"id\":\"e2\",\"seq\":2,\"ts_ms\":2,\"org_id\":\"o\",\"project_id\":\"p\",\"card_id\":\"keep\",\"kind\":{\"type\":\"card_archived\",\"reason\":\"clutter\"}}\n",
    );
    let archive_at = stdout
        .find("Archive (1)")
        .unwrap_or_else(|| panic!("missing archive section:\n{stdout}"));
    let merge_at = stdout
        .find("Merge intelligence")
        .unwrap_or_else(|| panic!("missing merge section:\n{stdout}"));
    assert!(archive_at < merge_at);
    let lanes = &stdout[..archive_at];
    assert!(lanes.contains("Ideas (0)"), "{lanes}");
    assert!(!lanes.contains("keep"), "{lanes}");
    let archive = &stdout[archive_at..merge_at];
    assert!(
        archive.contains("  keep           -          lane Ideas | clutter"),
        "{archive}"
    );
    let merge = &stdout[merge_at..];
    assert!(!merge.contains("keep"), "{merge}");
}
