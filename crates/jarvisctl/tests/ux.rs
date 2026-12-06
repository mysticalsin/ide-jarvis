//! jarvisctl help, usage errors, and board/replay projections.
//!
//! Each test names the behaviour it checks. The binary is the real `jarvisctl`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn jarvisctl(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jarvisctl"))
        .args(args)
        .output()
        .expect("spawn jarvisctl")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

fn stdout(output: &Output) -> String {
    text(&output.stdout)
}

fn stderr(output: &Output) -> String {
    text(&output.stderr)
}

fn assert_exit(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        stdout(output),
        stderr(output)
    );
}

fn sample_log() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/events.jsonl")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("jarvisctl-ux-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("scratch dir");
    dir.join(name)
}

fn crate_version() -> String {
    let workspace =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
            .expect("workspace manifest");
    workspace
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("version = \"")
                .and_then(|rest| rest.strip_suffix('"'))
                .map(str::to_owned)
        })
        .expect("workspace version")
}

/// Help with no arguments, `help`, `--help`, and `-h` lists board and replay and exits 0.
#[test]
fn help_with_no_args_help_command_and_help_flags_lists_board_and_replay_on_stdout() {
    for args in [
        vec![],
        vec!["help"],
        vec!["--help"],
        vec!["-h"],
        vec!["help", "help"],
    ] {
        let output = jarvisctl(&args);
        assert_exit(&output, 0);
        assert!(
            stderr(&output).is_empty(),
            "help stderr: {}",
            stderr(&output)
        );
        let page = stdout(&output);
        assert!(page.contains("board"), "{page}");
        assert!(page.contains("replay"), "{page}");
        assert!(
            page.contains("usage: jarvisctl <command> [options]"),
            "{page}"
        );
        assert!(page.contains("Exit codes:"), "{page}");
    }
}

/// `board` help documents the log path, `--now`, and `--json`.
#[test]
fn board_help_documents_the_log_now_and_json() {
    for args in [
        vec!["help", "board"],
        vec!["board", "--help"],
        vec!["board", "-h"],
    ] {
        let output = jarvisctl(&args);
        assert_exit(&output, 0);
        assert!(stderr(&output).is_empty(), "{}", stderr(&output));
        let page = stdout(&output);
        assert!(page.contains("<events.jsonl>"), "{page}");
        assert!(page.contains("--now"), "{page}");
        assert!(page.contains("--json"), "{page}");
        assert!(
            page.contains("usage: jarvisctl board <events.jsonl> [--now <ms>] [--json]"),
            "{page}"
        );
    }
}

/// `replay` help documents one line per event and then the same board.
#[test]
fn replay_help_documents_each_event_then_the_same_board() {
    for args in [vec!["help", "replay"], vec!["replay", "--help"]] {
        let output = jarvisctl(&args);
        assert_exit(&output, 0);
        let page = stdout(&output);
        assert!(page.contains("each event"), "{page}");
        assert!(page.contains("accepted lane"), "{page}");
        assert!(page.contains("rejected"), "{page}");
        assert!(
            page.contains("same board") || page.contains("matches `board`"),
            "{page}"
        );
        assert!(
            page.contains("usage: jarvisctl replay <events.jsonl> [--now <ms>] [--json]"),
            "{page}"
        );
    }
}

/// `version`, `--version`, and `-V` print the crate version.
#[test]
fn version_prints_the_crate_version() {
    let version = crate_version();
    assert!(!version.is_empty());
    for args in [vec!["version"], vec!["--version"], vec!["-V"]] {
        let output = jarvisctl(&args);
        assert_exit(&output, 0);
        assert!(stderr(&output).is_empty(), "{}", stderr(&output));
        assert_eq!(stdout(&output), format!("{version}\n"));
    }
    let extra = jarvisctl(&["version", "board"]);
    assert_exit(&extra, 2);
    assert!(
        stderr(&extra).contains("unexpected argument: board"),
        "{}",
        stderr(&extra)
    );
}

/// An unknown command names that command and exits 2.
#[test]
fn unknown_command_names_the_command_and_exits_2() {
    let output = jarvisctl(&["nope"]);
    assert_exit(&output, 2);
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let err = stderr(&output);
    assert!(err.starts_with("unknown command: nope\n"), "{err}");
    assert!(err.contains("jarvisctl help"), "{err}");

    let topic = jarvisctl(&["help", "nope"]);
    assert_exit(&topic, 2);
    assert!(
        stderr(&topic).starts_with("unknown command: nope\n"),
        "{}",
        stderr(&topic)
    );
}

/// `board` and `replay` without a log name the missing argument and exit 2.
#[test]
fn board_and_replay_without_a_log_name_the_missing_argument_and_exit_2() {
    for command in ["board", "replay"] {
        let output = jarvisctl(&[command]);
        assert_exit(&output, 2);
        assert!(stdout(&output).is_empty(), "{}", stdout(&output));
        let err = stderr(&output);
        assert!(
            err.contains(&format!("jarvisctl {command}: missing <events.jsonl>")),
            "{err}"
        );
        assert!(
            err.contains(&format!("usage: jarvisctl {command} ")),
            "{err}"
        );
    }
}

/// An unknown flag names the flag and exits 2.
#[test]
fn unknown_flag_names_the_flag_and_exits_2() {
    let log = sample_log();
    let log = log.to_str().expect("utf-8 path");
    let output = jarvisctl(&["board", log, "--nope"]);
    assert_exit(&output, 2);
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let err = stderr(&output);
    assert!(err.starts_with("unknown argument: --nope\n"), "{err}");
    assert!(err.contains("usage: jarvisctl board "), "{err}");

    let extra = jarvisctl(&["replay", log, "extra.jsonl"]);
    assert_exit(&extra, 2);
    assert!(
        stderr(&extra).starts_with("unexpected argument: extra.jsonl\n"),
        "{}",
        stderr(&extra)
    );
}

/// `--now` without a value exits 2.
#[test]
fn now_missing_a_value_exits_2() {
    let log = sample_log();
    let log = log.to_str().expect("utf-8 path");
    for args in [vec!["board", log, "--now"], vec!["replay", "--now="]] {
        let output = jarvisctl(&args);
        assert_exit(&output, 2);
        assert!(stdout(&output).is_empty(), "{}", stdout(&output));
        assert!(
            stderr(&output).starts_with("missing value for --now\n"),
            "{}",
            stderr(&output)
        );
    }
}

/// A non-integer `--now` names the bad value and exits 2.
#[test]
fn now_that_is_not_an_integer_exits_2() {
    let log = sample_log();
    let log = log.to_str().expect("utf-8 path");
    let spaced = jarvisctl(&["board", "--now", "soon", log]);
    assert_exit(&spaced, 2);
    assert!(
        stderr(&spaced).starts_with("invalid --now: soon (expected integer milliseconds)\n"),
        "{}",
        stderr(&spaced)
    );

    let inline = jarvisctl(&["replay", log, "--now=12ms"]);
    assert_exit(&inline, 2);
    assert!(
        stderr(&inline).starts_with("invalid --now: 12ms (expected integer milliseconds)\n"),
        "{}",
        stderr(&inline)
    );
}

/// Zero and negative clocks are accepted millisecond values.
#[test]
fn now_accepts_zero_and_negative_milliseconds() {
    let path = scratch("one-idea.jsonl");
    fs::write(
        &path,
        r#"{"id":"e1","seq":1,"ts_ms":1000,"org_id":"o","project_id":"p","card_id":"c1","kind":{"type":"idea_captured","title":"Hello"}}
"#,
    )
    .expect("write log");
    let path = path.to_str().expect("utf-8 path");
    for now in ["0", "-5"] {
        let output = jarvisctl(&["board", path, &format!("--now={now}")]);
        assert_exit(&output, 0);
        assert!(stderr(&output).is_empty(), "{}", stderr(&output));
        assert!(stdout(&output).contains("Ideas (1)"), "{}", stdout(&output));
    }
}

/// A missing or unreadable log exits 1 and names the path.
#[test]
fn unreadable_log_exits_1_and_names_the_path() {
    let missing = scratch("missing-events.jsonl");
    let _ = fs::remove_file(&missing);
    let missing_arg = missing.to_str().expect("utf-8 path");
    let output = jarvisctl(&["board", missing_arg]);
    assert_exit(&output, 1);
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    assert!(
        stderr(&output).starts_with(&format!("cannot read {missing_arg}:")),
        "{}",
        stderr(&output)
    );

    let dir = scratch("not-a-file");
    fs::create_dir_all(&dir).expect("dir");
    let dir_arg = dir.to_str().expect("utf-8 path");
    let replay = jarvisctl(&["replay", dir_arg]);
    assert_exit(&replay, 1);
    assert!(
        stderr(&replay).starts_with(&format!("cannot read {dir_arg}:")),
        "{}",
        stderr(&replay)
    );
}

/// A malformed JSONL line is reported with its line number.
#[test]
fn bad_event_log_reports_the_line_number() {
    let path = scratch("bad-line.jsonl");
    fs::write(&path, "\n{not json}\n").expect("write log");
    let path = path.to_str().expect("utf-8 path");
    let output = jarvisctl(&["replay", path]);
    assert_exit(&output, 1);
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    let err = stderr(&output);
    assert!(err.starts_with("bad event log: line 2:"), "{err}");
}

/// `board` keeps the sample lane lines the scaffold recorded.
#[test]
fn board_text_keeps_the_sample_lane_projection() {
    let log = sample_log();
    let log = log.to_str().expect("utf-8 path");
    let output = jarvisctl(&["board", log, "--now", "63600000"]);
    assert_exit(&output, 0);
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let page = stdout(&output);
    let auth = page
        .lines()
        .find(|line| line.contains("auth-fix"))
        .expect("auth-fix line");
    assert!(auth.contains("devon"), "{auth}");
    assert!(auth.contains("in lane 59m"), "{auth}");
    assert!(auth.contains("ETA p50 49m p80 55m (n=7)"), "{auth}");
    let pty = page
        .lines()
        .find(|line| line.contains("pty-pool"))
        .expect("pty-pool line");
    assert!(
        pty.contains("waiting on you: permission: run docker compose up"),
        "{pty}"
    );
    assert!(page.contains("Working (1)"), "{page}");
    assert!(page.contains("Needs you (1)"), "{page}");
    assert!(page.contains("In review (1)"), "{page}");
    assert!(page.contains("Ready to merge (1)"), "{page}");
    assert!(
        page.contains("\nRejected events (1):\n  e90: SameFamilyReview\n"),
        "{page}"
    );
    let working = page.find("Working (1)").expect("working");
    let needs = page.find("Needs you (1)").expect("needs you");
    let review = page.find("In review (1)").expect("review");
    assert!(working < needs && needs < review, "{page}");
}

/// `replay` lists every event and ends with the same board text.
#[test]
fn replay_lists_each_event_and_ends_with_the_same_board() {
    let log = sample_log();
    let raw = fs::read_to_string(&log).expect("sample log");
    let count = raw.lines().filter(|line| !line.trim().is_empty()).count();
    let log = log.to_str().expect("utf-8 path");
    let board = jarvisctl(&["board", log, "--now", "63600000"]);
    let replay = jarvisctl(&["replay", "--now", "63600000", log]);
    assert_exit(&board, 0);
    assert_exit(&replay, 0);
    let board_text = stdout(&board);
    let replay_text = stdout(&replay);
    assert!(
        replay_text.ends_with(&board_text),
        "replay did not end with the board text"
    );
    let trace = replay_text
        .strip_suffix(&board_text)
        .expect("suffix")
        .to_owned();
    let mut lines = trace.lines();
    let header = format!("replay {count} events");
    assert_eq!(lines.next(), Some(header.as_str()));
    assert_eq!(lines.next(), Some(""));
    let events: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
    assert_eq!(events.len(), count);
    assert_eq!(
        events
            .iter()
            .filter(|line| line.contains(" rejected "))
            .count(),
        1
    );
    assert!(events.iter().any(|line| {
        line.starts_with("e1 seq 1 ts 0 card done-0 idea_captured accepted lane Ideas")
    }));
    assert!(events.iter().any(|line| {
        line.contains("e84 ")
            && line.contains("card pty-pool agent_needs_input accepted lane Needs you")
    }));
}

/// Replay names SameFamilyReview and DuplicateIdea.
#[test]
fn replay_names_same_family_review_and_duplicate_idea() {
    let log = sample_log();
    let log = log.to_str().expect("utf-8 path");
    let sample = jarvisctl(&["replay", log, "--now", "63600000"]);
    assert_exit(&sample, 0);
    let page = stdout(&sample);
    assert!(
        page.contains(
            "e90 seq 90 ts 61860000 card merge-q review_verdict rejected SameFamilyReview lane In review"
        ),
        "{page}"
    );

    let path = scratch("duplicate-idea.jsonl");
    fs::write(
        &path,
        concat!(
            r#"{"id":"a","seq":1,"ts_ms":1,"org_id":"o","project_id":"p","card_id":"c1","kind":{"type":"idea_captured","title":"One"}}"#,
            "\n",
            r#"{"id":"b","seq":2,"ts_ms":2,"org_id":"o","project_id":"p","card_id":"c1","kind":{"type":"idea_captured","title":"Two"}}"#,
            "\n",
            r#"{"id":"c","seq":1,"ts_ms":3,"org_id":"o","project_id":"p","card_id":"missing","kind":{"type":"task_ready"}}"#,
            "\n",
        ),
    )
    .expect("write log");
    let path = path.to_str().expect("utf-8 path");
    let output = jarvisctl(&["replay", path]);
    assert_exit(&output, 0);
    let page = stdout(&output);
    assert!(
        page.contains("b seq 2 ts 2 card c1 idea_captured rejected DuplicateIdea lane Ideas"),
        "{page}"
    );
    assert!(
        page.contains("c seq 1 ts 3 card missing task_ready rejected UnknownCard\n"),
        "{page}"
    );
    assert!(!page.contains("rejected UnknownCard lane"), "{page}");
}

/// Flags may precede the log, and the last `--now` wins.
#[test]
fn flags_may_precede_the_log_and_the_last_now_wins() {
    let log = sample_log();
    let log = log.to_str().expect("utf-8 path");
    let after = jarvisctl(&["board", log, "--json", "--now", "63600000"]);
    let before = jarvisctl(&["board", "--now", "1", "--json", log, "--now=63600000"]);
    assert_exit(&after, 0);
    assert_exit(&before, 0);
    let left: serde_json::Value = serde_json::from_str(&stdout(&after)).expect("json");
    let right: serde_json::Value = serde_json::from_str(&stdout(&before)).expect("json");
    assert_eq!(left, right);
    assert!(left.get("cards").is_some(), "{left}");
}

/// `replay --json` lists accepted and rejected steps and the same board object.
#[test]
fn replay_json_lists_accepted_and_rejected_steps() {
    let log = sample_log();
    let raw = fs::read_to_string(&log).expect("sample log");
    let count = raw.lines().filter(|line| !line.trim().is_empty()).count();
    let log = log.to_str().expect("utf-8 path");
    let board = jarvisctl(&["board", log, "--json", "--now", "63600000"]);
    let replay = jarvisctl(&["replay", log, "--json", "--now", "63600000"]);
    assert_exit(&board, 0);
    assert_exit(&replay, 0);
    let board_json: serde_json::Value = serde_json::from_str(&stdout(&board)).expect("board json");
    let replay_json: serde_json::Value =
        serde_json::from_str(&stdout(&replay)).expect("replay json");
    assert_eq!(replay_json["events"], count);
    assert_eq!(replay_json["board"], board_json);
    let steps = replay_json["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), count);
    let first = steps.iter().find(|step| step["id"] == "e1").expect("e1");
    assert_eq!(first["result"], "accepted");
    assert_eq!(first["kind"], "idea_captured");
    assert_eq!(first["lane"], "ideas");
    let rejected = steps.iter().find(|step| step["id"] == "e90").expect("e90");
    assert_eq!(rejected["result"], "rejected");
    assert_eq!(rejected["kind"], "review_verdict");
    assert_eq!(rejected["reason"], "SameFamilyReview");
    assert_eq!(rejected["lane"], "review");
}
