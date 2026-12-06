//! Acceptance checks for the jarvisd rows in docs/pack/RUST_AND_SPEED.md.
//! Each test name states the criterion it checks.

use jarvis_speed::{
    nearest_rank_p95, parse_sample, suite_cleared, BudgetId, CacheError, GateCache, Ledger, Sample,
    SampleError, StoredGate, Verdict, BOARD_UPDATE_MIN_AGENTS, BOARD_UPDATE_P95_LIMIT_MS,
    DIFF_MIN_FILES, GATE_REPLAY_MIN_RUNS, PTY_MIN_BYTES_PER_SECOND, SOURCE,
};
use serde_json::{json, Value};

fn check(report: &jarvis_speed::SpeedReport, id: BudgetId) -> jarvis_speed::BudgetCheck {
    report
        .budgets
        .iter()
        .find(|budget| budget.id == id)
        .unwrap_or_else(|| panic!("missing {}", id.as_str()))
        .clone()
}

fn record(ledger: &mut Ledger, sample: Sample) {
    let id = sample.budget_id();
    ledger.record(id, sample).expect("sample matches its id");
}

/// The catalog lists the six jarvisd gates from RUST_AND_SPEED.md and no other component.
#[test]
fn catalog_lists_the_six_jarvisd_gates_from_rust_and_speed_and_no_other_component() {
    assert_eq!(BudgetId::ALL.len(), 6);
    let mut seen = Vec::new();
    for id in BudgetId::ALL {
        assert_eq!(BudgetId::parse(id.as_str()), Some(id));
        assert!(!id.gate().is_empty(), "{}", id.as_str());
        assert!(!id.component().is_empty());
        seen.push(id.component());
    }
    seen.sort_unstable();
    assert_eq!(
        seen,
        [
            "diff",
            "event_log",
            "gate_runner",
            "line_checks",
            "pty",
            "workspace",
        ]
    );
    assert_eq!(
        BudgetId::EventLogBoardP95.gate(),
        "Board update p95 < 250 ms at 20 agents (benchmark in repo)"
    );
    assert_eq!(
        BudgetId::PtyStreams.gate(),
        "50 MB/s on one pane without UI freeze"
    );
    assert_eq!(
        BudgetId::Diff10kWorktree.gate(),
        "Diff of a 10k-file worktree under budget"
    );
    assert_eq!(
        BudgetId::WorkspaceRestore.gate(),
        "Isolation tests + restore time measured"
    );
    assert_eq!(
        BudgetId::GateReplay.gate(),
        "Same verdicts as the factory's gates.py on 100 recorded runs"
    );
    assert_eq!(
        BudgetId::LineChecks.gate(),
        "fast-anything replay: identical findings, faster"
    );
    assert_eq!(
        BudgetId::EventLogBoardP95
            .limit()
            .expect("board limit")
            .value,
        BOARD_UPDATE_P95_LIMIT_MS
    );
    assert_eq!(
        BudgetId::PtyStreams.limit().expect("pty limit").value,
        PTY_MIN_BYTES_PER_SECOND
    );
    assert!(BudgetId::Diff10kWorktree.limit().is_none());
}

/// An empty ledger reports every budget not_measured and cleared false, and the JSON does not contain PASS.
#[test]
fn empty_ledger_is_not_measured_and_not_cleared_and_json_does_not_contain_pass() {
    let report = Ledger::new().report();
    assert!(!report.cleared);
    assert_eq!(report.source, SOURCE);
    assert!(!report.note.contains("PASS"));
    assert_eq!(report.budgets.len(), BudgetId::ALL.len());
    for budget in &report.budgets {
        assert_eq!(budget.verdict, Verdict::NotMeasured);
        assert!(!budget.submitted);
        assert!(!budget.detail.contains("PASS"));
        assert!(!budget.detail.is_empty());
    }
    let text = serde_json::to_string(&report).expect("report serializes");
    assert!(!text.contains("PASS"), "{text}");
    assert!(text.contains("\"cleared\":false"), "{text}");
    let value: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(value["cleared"], false);
}

/// Nearest-rank p95 uses index ceil(0.95 * n) - 1.
#[test]
fn nearest_rank_p95_uses_index_ceil_0_95_n_minus_one() {
    assert_eq!(nearest_rank_p95(&[]), None);
    assert_eq!(nearest_rank_p95(&[249]), Some(249));
    assert_eq!(nearest_rank_p95(&[10, 30]), Some(30));
    assert_eq!(nearest_rank_p95(&[3, 1, 2]), Some(3));
    let hundred: Vec<u64> = (0..100).collect();
    assert_eq!(nearest_rank_p95(&hundred), Some(94));
    let mut mostly_fast = vec![1; 18];
    mostly_fast.extend([400, 400]);
    assert_eq!(nearest_rank_p95(&mostly_fast), Some(400));
    let mut one_outlier = vec![1; 19];
    one_outlier.push(400);
    assert_eq!(nearest_rank_p95(&one_outlier), Some(1));
}

/// Board update p95 is within_budget only when the sample has at least 20 agents and p95 < 250 ms.
#[test]
fn board_update_p95_is_within_budget_only_for_20_agents_and_p95_under_250_ms() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Board {
            agent_count: BOARD_UPDATE_MIN_AGENTS,
            update_ms: vec![12; 100],
        },
    );
    let report = ledger.report();
    let board = check(&report, BudgetId::EventLogBoardP95);
    assert_eq!(board.verdict, Verdict::WithinBudget);
    assert!(board.submitted);
    assert_eq!(
        board.detail,
        "recorded p95 is 12 ms at 20 agents; target is < 250 ms"
    );
    assert!(!report.cleared, "one budget does not clear the suite");
}

/// A board sample with p95 of 250 ms is missed.
#[test]
fn board_update_p95_of_250_ms_is_missed() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Board {
            agent_count: 20,
            update_ms: vec![BOARD_UPDATE_P95_LIMIT_MS],
        },
    );
    let board = check(&ledger.report(), BudgetId::EventLogBoardP95);
    assert_eq!(board.verdict, Verdict::Missed);
    assert_eq!(
        board.detail,
        "recorded p95 is 250 ms at 20 agents; target is < 250 ms"
    );
}

/// A board sample with fewer than 20 agents is not_measured.
#[test]
fn board_update_with_fewer_than_20_agents_is_not_measured() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Board {
            agent_count: 19,
            update_ms: vec![1],
        },
    );
    let board = check(&ledger.report(), BudgetId::EventLogBoardP95);
    assert_eq!(board.verdict, Verdict::NotMeasured);
    assert_eq!(board.detail, "recorded 19 agents; the gate requires 20");
    assert!(board.submitted);
}

/// A supplied p95 field is ignored. The check computes p95 from update_ms.
#[test]
fn board_check_computes_p95_from_update_ms_and_ignores_a_supplied_p95_field() {
    let body = json!({
        "id": "event_log_board_p95",
        "agent_count": 20,
        "update_ms": [300],
        "p95": 1,
        "verdict": "within_budget"
    });
    let (id, sample) = parse_sample(&body).expect("parsed");
    assert_eq!(id, BudgetId::EventLogBoardP95);
    let mut ledger = Ledger::new();
    ledger.record(id, sample).expect("recorded");
    let board = check(&ledger.report(), BudgetId::EventLogBoardP95);
    assert_eq!(board.verdict, Verdict::Missed);
    assert!(board.detail.contains("300 ms"));
}

/// PTY throughput is within_budget only at or above 50_000_000 bytes/s with ui_frozen false.
#[test]
fn pty_throughput_is_within_budget_only_at_50_000_000_bytes_per_second_without_ui_freeze() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Pty {
            bytes_per_second: PTY_MIN_BYTES_PER_SECOND,
            ui_frozen: Some(false),
        },
    );
    let pty = check(&ledger.report(), BudgetId::PtyStreams);
    assert_eq!(pty.verdict, Verdict::WithinBudget);
    assert_eq!(
        pty.detail,
        "recorded 50000000 bytes/s and without a UI freeze; target is 50000000 bytes/s without a UI freeze"
    );

    record(
        &mut ledger,
        Sample::Pty {
            bytes_per_second: PTY_MIN_BYTES_PER_SECOND - 1,
            ui_frozen: Some(false),
        },
    );
    let slow = check(&ledger.report(), BudgetId::PtyStreams);
    assert_eq!(slow.verdict, Verdict::Missed);
}

/// A PTY sample that froze the UI is missed.
#[test]
fn pty_sample_that_froze_the_ui_is_missed() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Pty {
            bytes_per_second: PTY_MIN_BYTES_PER_SECOND,
            ui_frozen: Some(true),
        },
    );
    let pty = check(&ledger.report(), BudgetId::PtyStreams);
    assert_eq!(pty.verdict, Verdict::Missed);
    assert!(pty.detail.contains("the UI froze"));
}

/// A PTY sample that omits the UI observation is not_measured.
#[test]
fn pty_sample_without_a_ui_freeze_observation_is_not_measured() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Pty {
            bytes_per_second: PTY_MIN_BYTES_PER_SECOND,
            ui_frozen: None,
        },
    );
    let pty = check(&ledger.report(), BudgetId::PtyStreams);
    assert_eq!(pty.verdict, Verdict::NotMeasured);
    assert_eq!(pty.detail, "UI freeze was not recorded");
}

/// A diff of fewer than 10_000 files is not_measured.
#[test]
fn diff_of_fewer_than_10_000_files_is_not_measured() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Diff {
            file_count: DIFF_MIN_FILES - 1,
            duration_ms: Some(1),
        },
    );
    let diff = check(&ledger.report(), BudgetId::Diff10kWorktree);
    assert_eq!(diff.verdict, Verdict::NotMeasured);
    assert_eq!(
        diff.detail,
        "recorded 9999 files; the gate requires a 10000-file worktree"
    );
}

/// A diff of 10_000 files with a recorded duration is limit_not_set.
#[test]
fn diff_of_a_10k_file_worktree_is_limit_not_set_because_the_note_has_no_numeric_ceiling() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Diff {
            file_count: DIFF_MIN_FILES,
            duration_ms: Some(40),
        },
    );
    let diff = check(&ledger.report(), BudgetId::Diff10kWorktree);
    assert_eq!(diff.verdict, Verdict::LimitNotSet);
    assert_eq!(
        diff.detail,
        "recorded 40 ms for 10000 files; RUST_AND_SPEED.md sets no numeric ceiling, so the budget is not met"
    );
    assert_ne!(diff.verdict, Verdict::WithinBudget);
}

/// Workspace isolation failure is missed.
#[test]
fn workspace_isolation_failure_is_missed() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Workspace {
            isolation_passed: Some(false),
            restore_ms: Some(10),
        },
    );
    let workspace = check(&ledger.report(), BudgetId::WorkspaceRestore);
    assert_eq!(workspace.verdict, Verdict::Missed);
    assert_eq!(workspace.detail, "isolation tests failed");
}

/// Workspace isolation pass without a restore time is not_measured.
#[test]
fn workspace_isolation_pass_without_a_restore_time_is_not_measured() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Workspace {
            isolation_passed: Some(true),
            restore_ms: None,
        },
    );
    let workspace = check(&ledger.report(), BudgetId::WorkspaceRestore);
    assert_eq!(workspace.verdict, Verdict::NotMeasured);
    assert_eq!(workspace.detail, "restore time was not recorded");
}

/// Workspace isolation pass with a recorded restore time is within_budget.
#[test]
fn workspace_isolation_pass_with_a_recorded_restore_time_is_within_budget() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Workspace {
            isolation_passed: Some(true),
            restore_ms: Some(1_200),
        },
    );
    let workspace = check(&ledger.report(), BudgetId::WorkspaceRestore);
    assert_eq!(workspace.verdict, Verdict::WithinBudget);
    assert_eq!(
        workspace.detail,
        "isolation tests passed and restore time 1200 ms was recorded"
    );
}

/// Gate replay under 100 runs is not_measured.
#[test]
fn gate_replay_under_100_runs_is_not_measured() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::GateReplay {
            compared_runs: GATE_REPLAY_MIN_RUNS - 1,
            mismatches: 0,
        },
    );
    let gate = check(&ledger.report(), BudgetId::GateReplay);
    assert_eq!(gate.verdict, Verdict::NotMeasured);
    assert_eq!(
        gate.detail,
        "recorded 99 compared runs; the gate requires 100"
    );
}

/// Gate replay of 100 runs with a mismatch is missed.
#[test]
fn gate_replay_of_100_runs_with_a_mismatch_is_missed() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::GateReplay {
            compared_runs: 100,
            mismatches: 2,
        },
    );
    let gate = check(&ledger.report(), BudgetId::GateReplay);
    assert_eq!(gate.verdict, Verdict::Missed);
    assert_eq!(gate.detail, "recorded 2 mismatches across 100 runs");
}

/// Gate replay of 100 runs with zero mismatches is within_budget.
#[test]
fn gate_replay_of_100_runs_with_zero_mismatches_is_within_budget() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::GateReplay {
            compared_runs: 100,
            mismatches: 0,
        },
    );
    let gate = check(&ledger.report(), BudgetId::GateReplay);
    assert_eq!(gate.verdict, Verdict::WithinBudget);
    assert_eq!(gate.detail, "recorded 0 mismatches across 100 runs");
}

/// Line checks that were not replayed are not_measured.
#[test]
fn line_checks_that_were_not_replayed_are_not_measured() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::LineChecks {
            replayed: false,
            findings_identical: true,
            faster: true,
        },
    );
    let line = check(&ledger.report(), BudgetId::LineChecks);
    assert_eq!(line.verdict, Verdict::NotMeasured);
    assert_eq!(line.detail, "fast-anything replay was not run");
}

/// Line checks with different findings or not faster are missed.
#[test]
fn line_checks_with_different_findings_or_not_faster_are_missed() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::LineChecks {
            replayed: true,
            findings_identical: false,
            faster: true,
        },
    );
    assert_eq!(
        check(&ledger.report(), BudgetId::LineChecks).verdict,
        Verdict::Missed
    );
    assert_eq!(
        check(&ledger.report(), BudgetId::LineChecks).detail,
        "replay findings were not identical"
    );

    record(
        &mut ledger,
        Sample::LineChecks {
            replayed: true,
            findings_identical: true,
            faster: false,
        },
    );
    assert_eq!(
        check(&ledger.report(), BudgetId::LineChecks).detail,
        "replay was not faster"
    );

    record(
        &mut ledger,
        Sample::LineChecks {
            replayed: true,
            findings_identical: false,
            faster: false,
        },
    );
    assert_eq!(
        check(&ledger.report(), BudgetId::LineChecks).detail,
        "replay findings were not identical and the replay was not faster"
    );
}

/// Line checks with identical findings and faster are within_budget.
#[test]
fn line_checks_with_identical_findings_and_faster_are_within_budget() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::LineChecks {
            replayed: true,
            findings_identical: true,
            faster: true,
        },
    );
    let line = check(&ledger.report(), BudgetId::LineChecks);
    assert_eq!(line.verdict, Verdict::WithinBudget);
    assert_eq!(
        line.detail,
        "replay findings were identical and the replay was faster"
    );
}

/// The suite stays uncleared while the diff gate has no numeric ceiling.
#[test]
fn the_suite_cannot_clear_while_the_diff_gate_has_no_numeric_ceiling() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::Board {
            agent_count: 20,
            update_ms: vec![1],
        },
    );
    record(
        &mut ledger,
        Sample::Pty {
            bytes_per_second: PTY_MIN_BYTES_PER_SECOND,
            ui_frozen: Some(false),
        },
    );
    record(
        &mut ledger,
        Sample::Diff {
            file_count: DIFF_MIN_FILES,
            duration_ms: Some(1),
        },
    );
    record(
        &mut ledger,
        Sample::Workspace {
            isolation_passed: Some(true),
            restore_ms: Some(1),
        },
    );
    record(
        &mut ledger,
        Sample::GateReplay {
            compared_runs: 100,
            mismatches: 0,
        },
    );
    record(
        &mut ledger,
        Sample::LineChecks {
            replayed: true,
            findings_identical: true,
            faster: true,
        },
    );
    let report = ledger.report();
    assert!(!report.cleared);
    assert_eq!(
        check(&report, BudgetId::Diff10kWorktree).verdict,
        Verdict::LimitNotSet
    );
    assert_eq!(
        check(&report, BudgetId::EventLogBoardP95).verdict,
        Verdict::WithinBudget
    );
    let text = serde_json::to_string(&report).expect("json");
    assert!(!text.contains("PASS"));
    assert!(text.contains("\"cleared\":false"));
}

/// Replacing a within_budget sample with a miss drops that budget. A prior sample cannot stick.
#[test]
fn a_later_sample_replaces_an_earlier_one() {
    let mut ledger = Ledger::new();
    record(
        &mut ledger,
        Sample::GateReplay {
            compared_runs: 100,
            mismatches: 0,
        },
    );
    assert_eq!(
        check(&ledger.report(), BudgetId::GateReplay).verdict,
        Verdict::WithinBudget
    );
    record(
        &mut ledger,
        Sample::GateReplay {
            compared_runs: 100,
            mismatches: 1,
        },
    );
    assert_eq!(
        check(&ledger.report(), BudgetId::GateReplay).verdict,
        Verdict::Missed
    );
}

/// An empty check list is not cleared.
#[test]
fn an_empty_check_list_is_not_cleared() {
    assert!(!suite_cleared(&[]));
}

/// A gate-cache miss does not report a gate result.
#[test]
fn a_gate_cache_miss_does_not_report_a_gate_result() {
    let cache = GateCache::new();
    let miss = cache.lookup("abc", "unit");
    assert!(!miss.hit);
    assert!(!miss.reuse);
    assert_eq!(miss.gate_passed, None);
    assert_eq!(miss.evidence, None);
    let text = serde_json::to_string(&miss).expect("json");
    assert!(!text.contains("gate_passed"), "{text}");
    assert!(!text.contains("PASS"), "{text}");
}

/// A gate-cache hit returns the stored verdict and evidence, including a failure.
#[test]
fn a_cache_hit_reuses_a_failed_verdict_and_does_not_turn_it_into_a_success() {
    let mut cache = GateCache::new();
    cache
        .store(StoredGate {
            tree_hash: "abc".into(),
            gate_id: "unit".into(),
            gate_passed: false,
            evidence: "exit 1".into(),
        })
        .expect("stored");
    let hit = cache.lookup("abc", "unit");
    assert!(hit.hit);
    assert!(hit.reuse);
    assert_eq!(hit.gate_passed, Some(false));
    assert_eq!(hit.evidence.as_deref(), Some("exit 1"));
    let other = cache.lookup("def", "unit");
    assert!(!other.hit);
    assert_eq!(other.gate_passed, None);
}

/// A cache store without evidence is refused.
#[test]
fn a_cache_store_without_evidence_is_refused() {
    let mut cache = GateCache::new();
    let err = cache
        .store(StoredGate {
            tree_hash: "abc".into(),
            gate_id: "unit".into(),
            gate_passed: true,
            evidence: "   ".into(),
        })
        .expect_err("blank evidence");
    assert_eq!(err, CacheError::EvidenceRequired);
    assert!(cache.lookup("abc", "unit").gate_passed.is_none());
}

/// A second store with a different verdict is a conflict and the first verdict remains.
#[test]
fn a_conflicting_cache_store_keeps_the_first_verdict() {
    let mut cache = GateCache::new();
    cache
        .store(StoredGate {
            tree_hash: "tree".into(),
            gate_id: "lint".into(),
            gate_passed: false,
            evidence: "exit 1".into(),
        })
        .expect("first");
    let err = cache
        .store(StoredGate {
            tree_hash: "tree".into(),
            gate_id: "lint".into(),
            gate_passed: true,
            evidence: "exit 0".into(),
        })
        .expect_err("conflict");
    assert_eq!(err, CacheError::VerdictConflict);
    assert_eq!(cache.lookup("tree", "lint").gate_passed, Some(false));
    cache
        .store(StoredGate {
            tree_hash: "tree".into(),
            gate_id: "lint".into(),
            gate_passed: false,
            evidence: "exit 1".into(),
        })
        .expect("same verdict is idempotent");
}

/// The speed crate does not depend on the event log.
#[test]
fn the_speed_crate_does_not_depend_on_the_event_log() {
    let manifest = include_str!("../Cargo.toml");
    assert!(!manifest.contains("jarvis-store"));
    assert!(!manifest.contains("jarvis-events"));
    assert!(!manifest.contains("jarvis-board"));
}

/// Unknown and partial JSON samples are refused instead of being treated as within_budget.
#[test]
fn unknown_and_partial_json_samples_are_refused() {
    let unknown = parse_sample(&json!({"id": "startup"})).expect_err("unknown");
    assert_eq!(unknown, SampleError::UnknownBudget);
    let missing = parse_sample(&json!({})).expect_err("missing id");
    assert_eq!(missing.as_str(), "missing_id");
    let partial =
        parse_sample(&json!({"id": "line_checks", "replayed": true})).expect_err("partial");
    assert_eq!(partial.as_str(), "missing_findings_identical");
    let negative = parse_sample(&json!({
        "id": "event_log_board_p95",
        "agent_count": -1,
        "update_ms": [1]
    }))
    .expect_err("negative");
    assert_eq!(negative.as_str(), "not_a_whole_number");
}
