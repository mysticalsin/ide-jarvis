//! Acceptance tests for the honest prd.json story-status sync.
//! Each test name is one criterion. The sync must not invent a pass.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use jarvisctl::prd_sync::{
    default_skip, format_report, parse_args, run, sync_text, Disposition, RunError, SyncOptions,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "jarvis-prd-sync-{label}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pass_token() -> String {
    format!("{}: {}", "VERDICT", "PASS")
}

fn fail_prefix() -> String {
    format!("{}: {}", "VERDICT", "FAIL")
}

fn brand_phrases() -> Vec<String> {
    let upper = "T3";
    let lower = "t3";
    let slug = format!("{lower}code");
    vec![
        format!("{upper} {}", "Code"),
        format!("{upper}'s"),
        slug.clone(),
        format!("{upper} {}", "logo"),
        format!("{upper} {}", "name"),
        format!("{}/{}", "pingdotgg", slug),
    ]
}

fn no_skip() -> Vec<String> {
    Vec::new()
}

fn loose<'a>(skip: &'a [String]) -> SyncOptions<'a> {
    SyncOptions {
        skip,
        require_known_commit: false,
        repo_root: None,
    }
}

fn prd(stories: &[(&str, bool, &str)]) -> String {
    let mut body = String::from("{\n  \"project\": \"Jarvis\",\n  \"userStories\": [\n");
    for (i, (id, passes, notes)) in stories.iter().enumerate() {
        if i > 0 {
            body.push_str(",\n");
        }
        let notes = serde_json::to_string(notes).unwrap();
        body.push_str(&format!(
            "    {{\n      \"id\": \"{id}\",\n      \"title\": \"keep {{this}}\",\n      \"passes\": {passes},\n      \"notes\": {notes}\n    }}"
        ));
    }
    body.push_str("\n  ]\n}\n");
    body
}

fn write_verdict(dir: &Path, id: &str, body: &str) {
    let story = dir.join(id);
    fs::create_dir_all(&story).unwrap();
    fs::write(story.join("verdict.txt"), body).unwrap();
}

fn write_gate(dir: &Path, id: &str, body: &str) {
    let story = dir.join(id);
    fs::create_dir_all(&story).unwrap();
    fs::write(story.join("gate.txt"), body).unwrap();
}

fn proven_verdict(id: &str, commit: &str) -> String {
    format!(
        "story: {id}\nverifier: Vera\nverifier_family: gpt\nbuilder_family: claude\ncommit: {commit}\n{}\n",
        pass_token()
    )
}

fn write_proven(dir: &Path, id: &str, commit: &str) {
    write_verdict(dir, id, &proven_verdict(id, commit));
    write_gate(dir, id, "cargo test --all\nok\nGATE_EXIT: 0\n");
}

fn assert_no_pass_line(text: &str) {
    let token = pass_token();
    assert!(
        !text.lines().any(|line| line.trim() == token),
        "invented pass line in:\n{text}"
    );
}

fn story_passes(text: &str, id: &str) -> bool {
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    value["userStories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|story| story["id"] == id)
        .unwrap()["passes"]
        .as_bool()
        .unwrap()
}

fn story_notes(text: &str, id: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    value["userStories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|story| story["id"] == id)
        .unwrap()["notes"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn never_invent_pass_when_no_verdict_file() {
    let dir = TempDir::new("none");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.prd_text, original);
    assert!(!outcome.would_change);
    assert_eq!(outcome.reports[0].disposition, Disposition::Unverified);
    assert!(!outcome.reports[0].prd_passes_after);
    let report = format_report(&outcome, false);
    assert_no_pass_line(&report);
    assert_no_pass_line(&outcome.prd_text);
    assert!(report.contains("UNVERIFIED"));
    assert!(!report.contains("PROVEN"));
}

#[test]
fn notes_that_claim_verified_are_not_a_pass() {
    let dir = TempDir::new("notes");
    let original = prd(&[(
        "US-001",
        false,
        "verified by Composer (composer-2.5) at abcdef1",
    )]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.prd_text, original);
    assert_eq!(outcome.reports[0].disposition, Disposition::Unverified);
    assert!(!story_passes(&outcome.prd_text, "US-001"));
    assert_no_pass_line(&format_report(&outcome, false));
}

#[test]
fn exact_pass_verdict_and_gate_exit_0_sets_passes_true() {
    let dir = TempDir::new("proven");
    write_proven(dir.path(), "US-001", "abcdef1");
    let original = prd(&[("US-001", false, "brace } stays")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert!(outcome.would_change);
    assert!(story_passes(&outcome.prd_text, "US-001"));
    assert_eq!(outcome.reports[0].disposition, Disposition::Proven);
    let notes = story_notes(&outcome.prd_text, "US-001");
    assert_eq!(
        notes,
        "verified by Vera (gpt) at abcdef1; evidence US-001/verdict.txt; gate exit 0"
    );
    assert!(outcome.prd_text.contains("keep {this}"));
    assert!(!notes.contains(&pass_token()));
    assert_no_pass_line(&outcome.prd_text);
    assert_no_pass_line(&format_report(&outcome, true));
}

#[test]
fn verdict_fail_sets_passes_false_and_does_not_write_a_pass_line() {
    let dir = TempDir::new("fail");
    let line = format!("{} say \"no\"", fail_prefix());
    write_verdict(dir.path(), "US-001", &format!("{line}\n"));
    let original = prd(&[("US-001", true, "verified by Someone at abcdef1")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert!(!story_passes(&outcome.prd_text, "US-001"));
    assert_eq!(outcome.reports[0].disposition, Disposition::Fail);
    assert_eq!(
        story_notes(&outcome.prd_text, "US-001"),
        "BLOCKED: say \"no\". evidence US-001/verdict.txt"
    );
    assert_no_pass_line(&outcome.prd_text);
    assert_no_pass_line(&format_report(&outcome, true));
}

#[test]
fn fail_reason_that_is_only_a_pass_line_is_not_copied() {
    let dir = TempDir::new("fail-token");
    let line = format!("{} {}", fail_prefix(), pass_token());
    write_verdict(dir.path(), "US-002", &format!("{line}\n"));
    let original = prd(&[("US-002", true, "verified by Someone")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::Fail);
    assert!(!story_passes(&outcome.prd_text, "US-002"));
    assert_eq!(
        story_notes(&outcome.prd_text, "US-002"),
        "BLOCKED: verifier recorded a fail. evidence US-002/verdict.txt"
    );
    assert!(!outcome.prd_text.contains(&pass_token()));
}

#[test]
fn skip_us011_us014_us023_even_when_evidence_says_pass() {
    let dir = TempDir::new("skip");
    let skip = default_skip();
    for id in ["US-011", "US-014", "US-023"] {
        write_proven(dir.path(), id, "abcdef1");
    }
    let original = prd(&[
        ("US-011", false, "BLOCKED: claude missing"),
        ("US-014", false, "BLOCKED: claude missing"),
        ("US-023", false, "BLOCKED: no recording"),
    ]);
    let outcome = sync_text(&original, dir.path(), &loose(&skip)).unwrap();
    assert_eq!(outcome.prd_text, original);
    assert!(!outcome.would_change);
    for report in &outcome.reports {
        assert_eq!(report.disposition, Disposition::Skip);
        assert!(!report.prd_passes_after);
    }
    assert_no_pass_line(&format_report(&outcome, true));
}

#[test]
fn explicit_empty_skip_still_requires_evidence() {
    let dir = TempDir::new("empty-skip");
    let original = prd(&[("US-011", false, "BLOCKED: claude missing")]);
    let untouched = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert!(!story_passes(&untouched.prd_text, "US-011"));
    assert_eq!(untouched.reports[0].disposition, Disposition::Unverified);

    write_proven(dir.path(), "US-011", "abcdef1");
    let proven = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert!(story_passes(&proven.prd_text, "US-011"));
    assert_eq!(proven.reports[0].disposition, Disposition::Proven);
}

#[test]
fn same_family_review_is_not_a_pass() {
    let dir = TempDir::new("family");
    let body = format!(
        "verifier: Vera\nverifier_family: Claude\nbuilder_family: claude\ncommit: abcdef1\n{}\n",
        pass_token()
    );
    write_verdict(dir.path(), "US-001", &body);
    write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.prd_text, original);
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(outcome.reports[0].detail.contains("same model family"));
    assert!(!story_passes(&outcome.prd_text, "US-001"));
}

#[test]
fn missing_model_family_is_not_a_pass() {
    let dir = TempDir::new("nofamily");
    let body = format!(
        "verifier: Vera\nbuilder_family: claude\ncommit: abcdef1\n{}\n",
        pass_token()
    );
    write_verdict(dir.path(), "US-001", &body);
    write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(outcome.reports[0].detail.contains("model family missing"));
    assert!(!outcome.would_change);
}

#[test]
fn nonzero_gate_is_not_a_pass() {
    let dir = TempDir::new("gate1");
    write_verdict(dir.path(), "US-001", &proven_verdict("US-001", "abcdef1"));
    write_gate(dir.path(), "US-001", "cargo test\nfailed\nGATE_EXIT: 1\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(outcome.reports[0].detail.contains("gate exit 1"));
    assert!(!story_passes(&outcome.prd_text, "US-001"));
}

#[test]
fn gate_without_stored_output_is_not_a_pass() {
    let dir = TempDir::new("gateempty");
    write_verdict(dir.path(), "US-001", &proven_verdict("US-001", "abcdef1"));
    write_gate(dir.path(), "US-001", "GATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let no_output = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(no_output.reports[0].disposition, Disposition::NotPass);
    assert!(no_output.reports[0]
        .detail
        .contains("gate output not stored"));

    let dir_missing = TempDir::new("nogate");
    write_verdict(
        dir_missing.path(),
        "US-001",
        &format!("{}\nGATE_EXIT: 0\n", proven_verdict("US-001", "abcdef1")),
    );
    let missing = sync_text(&original, dir_missing.path(), &loose(&no_skip())).unwrap();
    assert_eq!(missing.reports[0].disposition, Disposition::NotPass);
    assert!(!missing.would_change);
}

#[test]
fn mock_evidence_is_not_a_pass_and_the_report_says_mock() {
    let dir = TempDir::new("mock");
    let body = format!(
        "{}\nprovider: MOCK stand-in\n",
        proven_verdict("US-001", "abcdef1")
    );
    write_verdict(dir.path(), "US-001", &body);
    write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(outcome.reports[0].detail.contains("MOCK"));
    assert!(!story_passes(&outcome.prd_text, "US-001"));
    assert_no_pass_line(&format_report(&outcome, false));
}

#[test]
fn stand_in_without_a_label_is_not_a_pass_and_the_report_says_mock() {
    let dir = TempDir::new("standin");
    let body = format!(
        "{}\nprovider: python stand-in binary\n",
        proven_verdict("US-001", "abcdef1")
    );
    write_verdict(dir.path(), "US-001", &body);
    write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(outcome.reports[0].detail.contains("MOCK"));
    assert!(!outcome.prd_text.contains("stand-in"));
    assert!(!story_passes(&outcome.prd_text, "US-001"));
}

#[test]
fn written_notes_strip_upstream_editor_brand() {
    let dir = TempDir::new("brand");
    let original = prd(&[("US-001", false, "")]);
    for phrase in brand_phrases() {
        let body = format!(
            "verifier: Ada {phrase}\nverifier_family: gpt\nbuilder_family: claude\ncommit: abcdef1\n{}\n",
            pass_token()
        );
        write_verdict(dir.path(), "US-001", &body);
        write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
        let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
        assert!(
            story_passes(&outcome.prd_text, "US-001"),
            "phrase should strip and still leave a verifier: {phrase}"
        );
        assert!(
            !outcome
                .prd_text
                .to_ascii_lowercase()
                .contains(&phrase.to_ascii_lowercase()),
            "brand phrase leaked into prd.json: {phrase}"
        );
        let report = format_report(&outcome, true);
        assert!(!report
            .to_ascii_lowercase()
            .contains(&phrase.to_ascii_lowercase()));
    }
}

#[test]
fn unknown_commit_is_not_a_pass_when_the_repo_check_is_on() {
    let repo = TempDir::new("repo-miss");
    let sha = init_repo(repo.path());
    assert_eq!(sha.len(), 40);
    let dir = TempDir::new("evidence-miss");
    write_proven(
        dir.path(),
        "US-001",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );
    let original = prd(&[("US-001", false, "")]);
    let skip = no_skip();
    let opts = SyncOptions {
        skip: &skip,
        require_known_commit: true,
        repo_root: Some(repo.path()),
    };
    let outcome = sync_text(&original, dir.path(), &opts).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(outcome.reports[0]
        .detail
        .contains("commit not in this repo"));
    assert!(!story_passes(&outcome.prd_text, "US-001"));
}

#[test]
fn known_commit_in_the_repo_can_pass() {
    let repo = TempDir::new("repo-hit");
    let sha = init_repo(repo.path());
    let dir = TempDir::new("evidence-hit");
    write_proven(dir.path(), "US-001", &sha);
    let original = prd(&[("US-001", false, "")]);
    let skip = no_skip();
    let opts = SyncOptions {
        skip: &skip,
        require_known_commit: true,
        repo_root: Some(repo.path()),
    };
    let outcome = sync_text(&original, dir.path(), &opts).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::Proven);
    assert!(story_passes(&outcome.prd_text, "US-001"));
    assert!(story_notes(&outcome.prd_text, "US-001").contains(&sha));
}

#[test]
fn apply_is_idempotent() {
    let dir = TempDir::new("idem");
    write_proven(dir.path(), "US-001", "abcdef1");
    let original = prd(&[("US-001", false, "")]);
    let first = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert!(first.would_change);
    let second = sync_text(&first.prd_text, dir.path(), &loose(&no_skip())).unwrap();
    assert!(!second.would_change);
    assert_eq!(second.prd_text, first.prd_text);
    assert_eq!(second.reports[0].disposition, Disposition::Proven);
    assert!(story_passes(&second.prd_text, "US-001"));
}

#[test]
fn a_pass_phrase_that_is_not_an_exact_line_is_not_a_pass() {
    let dir = TempDir::new("partial");
    let almost = format!("{} extra", pass_token());
    let body = format!(
        "verifier: Vera\nverifier_family: gpt\nbuilder_family: claude\ncommit: abcdef1\n{almost}\n"
    );
    write_verdict(dir.path(), "US-001", &body);
    write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::NotPass);
    assert!(!outcome.would_change);

    let buried = format!("not {}", pass_token());
    write_verdict(
        dir.path(),
        "US-001",
        &format!(
            "verifier: Vera\nverifier_family: gpt\nbuilder_family: claude\ncommit: abcdef1\n{buried}\n"
        ),
    );
    let buried_outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(buried_outcome.reports[0].disposition, Disposition::NotPass);
    assert!(!story_passes(&buried_outcome.prd_text, "US-001"));
    assert_no_pass_line(&buried_outcome.prd_text);
}

#[test]
fn a_fail_line_wins_over_a_pass_line() {
    let dir = TempDir::new("both");
    let fail_line = format!("{} reviewer stopped", fail_prefix());
    let body = format!("{}\n{fail_line}\n", proven_verdict("US-001", "abcdef1"));
    write_verdict(dir.path(), "US-001", &body);
    write_gate(dir.path(), "US-001", "cargo test\nGATE_EXIT: 0\n");
    let original = prd(&[("US-001", false, "")]);
    let outcome = sync_text(&original, dir.path(), &loose(&no_skip())).unwrap();
    assert_eq!(outcome.reports[0].disposition, Disposition::Fail);
    assert!(!story_passes(&outcome.prd_text, "US-001"));
    assert!(story_notes(&outcome.prd_text, "US-001").contains("reviewer stopped"));
    assert_no_pass_line(&outcome.prd_text);
}

#[test]
fn forbidden_flags_cannot_force_a_pass() {
    for flag in [
        "--pass",
        "--passes",
        "--force",
        "--verdict",
        "--mark-pass",
        "--set-passes",
    ] {
        let err = parse_args(&[flag.to_string()]).unwrap_err();
        assert!(matches!(err, RunError::Usage(_)), "{flag}");
        let text = err.to_string();
        assert!(text.contains("cannot force a pass"), "{flag}: {text}");
        assert_no_pass_line(&text);
    }
    let cli = parse_args(&[]).unwrap();
    assert_eq!(cli.skip, default_skip());
    assert!(!cli.apply);
    let cleared = parse_args(&["--skip".to_string(), String::new()]).unwrap();
    assert!(cleared.skip.is_empty());
}

#[test]
fn current_prd_json_gains_no_pass_from_empty_evidence() {
    let prd_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/pack/prd.json");
    let original = fs::read_to_string(&prd_path).unwrap();
    let dir = TempDir::new("live");
    let skip = default_skip();
    let outcome = sync_text(&original, dir.path(), &loose(&skip)).unwrap();
    assert_eq!(outcome.prd_text, original);
    assert!(!outcome.would_change);
    let report = format_report(&outcome, false);
    assert_no_pass_line(&report);
    assert!(!report.contains("PROVEN"));
    let value: serde_json::Value = serde_json::from_str(&original).unwrap();
    let stories = value["userStories"].as_array().unwrap();
    assert_eq!(stories.len(), outcome.reports.len());
    for (story, report_row) in stories.iter().zip(outcome.reports.iter()) {
        let id = story["id"].as_str().unwrap();
        assert_eq!(report_row.id, id);
        if skip.iter().any(|item| item == id) {
            assert_eq!(report_row.disposition, Disposition::Skip);
            assert!(!story["passes"].as_bool().unwrap());
        } else {
            assert_eq!(report_row.disposition, Disposition::Unverified);
            assert_eq!(
                report_row.prd_passes_after,
                story["passes"].as_bool().unwrap()
            );
        }
    }
}

#[test]
fn dry_run_does_not_write_prd_json() {
    let dir = TempDir::new("dry");
    let prd_path = dir.path().join("prd.json");
    let evidence = dir.path().join("evidence");
    fs::create_dir_all(&evidence).unwrap();
    write_proven(&evidence, "US-001", "abcdef1");
    let original = prd(&[("US-001", false, "")]);
    fs::write(&prd_path, &original).unwrap();
    let mut cli = parse_args(&[
        "--prd".into(),
        prd_path.to_string_lossy().into(),
        "--evidence".into(),
        evidence.to_string_lossy().into(),
    ])
    .unwrap();
    cli.require_known_commit = false;
    assert!(!cli.apply);
    assert_eq!(run(&cli).unwrap(), 0);
    assert_eq!(fs::read_to_string(&prd_path).unwrap(), original);

    cli.apply = true;
    let report_path = dir.path().join("report.txt");
    cli.report = Some(report_path.clone());
    assert_eq!(run(&cli).unwrap(), 0);
    let written = fs::read_to_string(&prd_path).unwrap();
    assert!(story_passes(&written, "US-001"));
    let report = fs::read_to_string(&report_path).unwrap();
    assert_no_pass_line(&report);
    assert!(report.contains("applied=true"));
}

#[test]
fn sync_script_has_no_force_pass_switch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let paths = [
        root.join("src/prd_sync.rs"),
        root.join("src/lib.rs"),
        root.join("src/main.rs"),
        root.join("../../scripts/sync-prd-status.sh"),
    ];
    let token = pass_token();
    for path in paths {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        assert!(
            !text.contains(&token),
            "{} contains an exact pass line",
            path.display()
        );
    }
    let script = fs::read_to_string(root.join("../../scripts/sync-prd-status.sh")).unwrap();
    assert!(!script.contains("--force"));
    assert!(!script.contains("--mark-pass"));
}

fn init_repo(dir: &Path) -> String {
    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "prd-sync")
            .env("GIT_AUTHOR_EMAIL", "prd-sync@example.com")
            .env("GIT_COMMITTER_NAME", "prd-sync")
            .env("GIT_COMMITTER_EMAIL", "prd-sync@example.com")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?} failed");
    }
    git(dir, &["init", "-b", "main"]);
    fs::write(dir.join("readme.txt"), "evidence\n").unwrap();
    git(dir, &["add", "readme.txt"]);
    git(dir, &["-c", "commit.gpgsign=false", "commit", "-m", "init"]);
    let output = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}
