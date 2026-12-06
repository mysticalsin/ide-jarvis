//! Acceptance tests for US-023. Each test name states its criterion.
//!
//! The recorded run is `docs/evidence/stage-1/`, produced by
//! `apps/web/scripts/check-stage1.mjs`. These tests check that record.
//! They do not treat a MOCK stand-in as Claude Code or Codex.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

fn jarvisctl_bin() -> PathBuf {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace.join("target"))
        .join("debug/jarvisctl");
    if !path.is_file() {
        let status = Command::new("cargo")
            .args(["build", "-p", "jarvisctl"])
            .current_dir(&workspace)
            .status()
            .expect("cargo build jarvisctl");
        assert!(status.success(), "jarvisctl did not build");
    }
    assert!(path.is_file(), "missing {}", path.display());
    path
}

fn evidence() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/evidence/stage-1")
}

fn read_json(name: &str) -> Value {
    let path = evidence().join(name);
    let text =
        fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn events() -> Vec<Value> {
    let text = fs::read_to_string(evidence().join("events.jsonl")).expect("events.jsonl");
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("event json"))
        .collect()
}

/// Recorded run (screen capture plus event log) of: create project, connect a repo, two ideas to specs, Claude Code on one card and Codex on the other in separate worktrees, a permission prompt answered from the board, gates run, cross-family review, merge approved
#[test]
fn recorded_run_of_create_project_connect_a_repo_two_ideas_two_agents_permission_gates_review_and_merge(
) {
    let report = read_json("report.json");
    assert_eq!(
        report["criteria_passed"], false,
        "the record must not claim US-023 passed"
    );
    assert_eq!(report["story"], "US-023");
    assert!(
        report["repo_connected"]
            .as_str()
            .unwrap_or("")
            .starts_with('/'),
        "connect a repo: {report}"
    );
    for name in ["board.png", "inspector-claude.png"] {
        let path = evidence().join(name);
        let len = fs::metadata(&path)
            .unwrap_or_else(|err| panic!("{name}: {err}"))
            .len();
        assert!(len > 1000, "{name} is not a screen capture ({len} bytes)");
    }
    let claude = fs::read_to_string(evidence().join("terminal-claude.txt")).unwrap();
    let codex = fs::read_to_string(evidence().join("terminal-codex.txt")).unwrap();
    assert!(claude.contains("MOCK stand-in for claude-code"), "{claude}");
    assert!(claude.contains("MOCK received: y"), "{claude}");
    assert!(codex.contains("MOCK stand-in for codex"), "{codex}");
    assert!(
        !claude.contains("Claude Code session") && claude.contains("not Claude Code"),
        "terminal must say it is a stand-in: {claude}"
    );

    let rows = events();
    let kinds = |card: &str| -> Vec<String> {
        rows.iter()
            .filter(|event| event["card_id"] == card)
            .map(|event| event["kind"]["type"].as_str().unwrap().to_owned())
            .collect()
    };
    let expected = [
        "idea_captured",
        "spec_approved",
        "task_ready",
        "agent_started",
    ];
    assert_eq!(kinds("claude-card"), expected);
    assert_eq!(kinds("codex-card"), expected);
    let forbidden = [
        "agent_needs_input",
        "agent_resumed",
        "agent_finished",
        "gate_result",
        "review_verdict",
        "merge_approved",
        "merged",
    ];
    for event in &rows {
        let kind = event["kind"]["type"].as_str().unwrap();
        assert!(
            !forbidden.contains(&kind),
            "event log invents a step that did not run: {kind}"
        );
    }
    let claude_start = rows
        .iter()
        .find(|event| event["card_id"] == "claude-card" && event["kind"]["type"] == "agent_started")
        .unwrap();
    let codex_start = rows
        .iter()
        .find(|event| event["card_id"] == "codex-card" && event["kind"]["type"] == "agent_started")
        .unwrap();
    assert_eq!(claude_start["kind"]["family"], "anthropic");
    assert_eq!(codex_start["kind"]["family"], "open_ai");
    assert_ne!(
        claude_start["kind"]["workspace"]["path"],
        codex_start["kind"]["workspace"]["path"]
    );
    assert_eq!(report["permission_buttons"], 0);
    assert_eq!(report["review_status"], 409);
    assert_eq!(report["merge_status"], 409);
    assert_eq!(report["factory"]["error"], "factory not connected");
}

/// Event log replays to the same final board through `jarvisctl board`
#[test]
fn event_log_replays_to_the_same_final_board_through_jarvisctl_board() {
    let log = evidence().join("events.jsonl");
    let rows = events();
    let now = rows
        .iter()
        .filter_map(|event| event["ts_ms"].as_i64())
        .max()
        .unwrap();
    let output = Command::new(jarvisctl_bin())
        .arg("board")
        .arg(&log)
        .arg("--now")
        .arg(now.to_string())
        .arg("--json")
        .output()
        .expect("jarvisctl");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let replay: Value = serde_json::from_slice(&output.stdout).expect("jarvisctl json");
    let stored: Value = serde_json::from_str(
        &fs::read_to_string(evidence().join("jarvisctl.json")).expect("jarvisctl.json"),
    )
    .unwrap();
    assert_eq!(replay["cards"], stored["cards"]);
    let board = read_json("board.json");
    for card in ["claude-card", "codex-card"] {
        assert_eq!(replay["cards"][card]["lane"], "working");
        let http = board["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|column| {
                column["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["id"] == card)
            })
            .unwrap();
        assert_eq!(http["lane"], replay["cards"][card]["lane"]);
    }
}

/// KNOWN_ISSUES.md lists every failure seen during the run
#[test]
fn known_issues_md_lists_every_failure_seen_during_the_run() {
    let report = read_json("report.json");
    let issues =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../KNOWN_ISSUES.md"))
            .unwrap();
    let failures = report["failures"].as_array().expect("failures");
    assert!(failures.len() >= 6, "{failures:?}");
    for failure in failures {
        let text = failure.as_str().unwrap();
        assert!(
            issues.contains(text),
            "KNOWN_ISSUES.md is missing a failure from the run: {text}"
        );
    }
}
