//! Acceptance tests for US-002. Each test name states its criterion.
//!
//! Lane names and rules are read from `docs/pack/research/BOARD_LANDSCAPE.md`.
//! Factory states are read from the exported `factory/machines.json`.

use std::collections::BTreeSet;

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};

use crate::{factory, Board, Estimator, Lane, Rejection, MIN_SAMPLES};

const LANDSCAPE: &str = include_str!("../../../docs/pack/research/BOARD_LANDSCAPE.md");
const MACHINES: &str = include_str!("../../../factory/machines.json");

/// Locked factory state → lane mapping. This is the board's reading of the
/// factory export: every card state has one lane, and badge machines have none.
const EXPECTED_FACTORY_LANES: &[(&str, &str, Lane)] = &[
    ("ROADMAP", "wanted", Lane::Ideas),
    ("ROADMAP", "ready", Lane::Ready),
    ("ROADMAP", "in-progress", Lane::Working),
    ("ROADMAP", "review", Lane::Review),
    ("ROADMAP", "done", Lane::Merged),
    ("ROADMAP", "dropped", Lane::Dropped),
    ("EXECUTION", "research", Lane::Working),
    ("EXECUTION", "plan", Lane::Working),
    ("EXECUTION", "challenge", Lane::Working),
    ("EXECUTION", "execute", Lane::Working),
    ("EXECUTION", "validate", Lane::Working),
    ("EXECUTION", "qa", Lane::Qa),
    ("EXECUTION", "qa-blocked", Lane::NeedsYou),
    ("EXECUTION", "review-ready", Lane::Review),
    ("EXECUTION", "returned-ready", Lane::Ready),
    ("AUTOPILOT", "picked", Lane::Ready),
    ("AUTOPILOT", "claimed", Lane::Ready),
    ("AUTOPILOT", "worktree", Lane::Ready),
    ("AUTOPILOT", "lane", Lane::Ready),
    ("AUTOPILOT", "design", Lane::Specced),
    ("AUTOPILOT", "packet-check", Lane::Specced),
    ("AUTOPILOT", "awaiting-approval", Lane::NeedsYou),
    ("AUTOPILOT", "research", Lane::Working),
    ("AUTOPILOT", "plan", Lane::Working),
    ("AUTOPILOT", "plan-check", Lane::Working),
    ("AUTOPILOT", "debate", Lane::Working),
    ("AUTOPILOT", "execute", Lane::Working),
    ("AUTOPILOT", "verify", Lane::Working),
    ("AUTOPILOT", "qa", Lane::Qa),
    ("AUTOPILOT", "qa-check", Lane::Qa),
    ("AUTOPILOT", "review-check", Lane::Review),
    ("AUTOPILOT", "review", Lane::Review),
    ("AUTOPILOT", "failed", Lane::Ready),
    ("AUTOPILOT", "parked", Lane::NeedsYou),
    ("AUTOPILOT", "qa-blocked", Lane::NeedsYou),
    ("SHIP", "merge", Lane::ReadyToMerge),
    ("SHIP", "deploy", Lane::Merged),
    ("SHIP", "live", Lane::Shipped),
    ("PROPOSAL", "pending", Lane::NeedsYou),
    ("PROPOSAL", "approved", Lane::Specced),
    ("PROPOSAL", "held", Lane::NeedsYou),
    ("PROPOSAL", "rejected", Lane::Dropped),
    ("PROPOSAL", "retired", Lane::Dropped),
];

struct LaneRow {
    name: String,
    enters: String,
    leaves: String,
    rule: String,
}

fn documented_lane_table(doc: &str) -> Vec<LaneRow> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in doc.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("| Lane |") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if !trimmed.starts_with('|') {
            break;
        }
        let cells: Vec<&str> = trimmed
            .split('|')
            .map(str::trim)
            .filter(|cell| !cell.is_empty())
            .collect();
        if cells.is_empty() || cells[0].chars().all(|c| c == '-') {
            continue;
        }
        assert_eq!(
            cells.len(),
            4,
            "lane table row should have 4 cells, got {cells:?}"
        );
        rows.push(LaneRow {
            name: cells[0].to_string(),
            enters: cells[1].to_string(),
            leaves: cells[2].to_string(),
            rule: cells[3].to_string(),
        });
    }
    assert!(
        !rows.is_empty(),
        "lane table missing from BOARD_LANDSCAPE.md"
    );
    rows
}

fn lane_row<'a>(rows: &'a [LaneRow], name: &str) -> &'a LaneRow {
    rows.iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("documented lane table has no {name} row"))
}

fn mentions(lane: &str, field: &str, haystack: &str, needle: &str) {
    assert!(
        haystack.contains(needle),
        "{lane} {field} should mention {needle}, was {haystack:?}"
    );
}

fn envelope(card: &str, seq: u64, ts: i64, kind: EventKind) -> Envelope {
    Envelope {
        id: format!("e{seq}"),
        seq,
        ts_ms: ts,
        corr: Correlation {
            org_id: "o".into(),
            project_id: "p".into(),
            card_id: card.into(),
            agent_id: Some("devon".into()),
            ..Default::default()
        },
        kind,
    }
}

struct Script {
    board: Board,
    seq: u64,
}

impl Script {
    fn new() -> Self {
        Self {
            board: Board::default(),
            seq: 0,
        }
    }

    fn push(&mut self, card: &str, ts: i64, kind: EventKind) -> Result<(), Rejection> {
        self.seq += 1;
        self.board.apply(&envelope(card, self.seq, ts, kind))
    }

    fn ok(&mut self, card: &str, ts: i64, kind: EventKind) {
        self.push(card, ts, kind)
            .unwrap_or_else(|err| panic!("{card} at {ts} ms rejected: {err:?}"));
    }

    fn lane(&self, card: &str) -> Lane {
        self.board.cards[card].lane
    }
}

fn started(family: ModelFamily, branch: &str) -> EventKind {
    EventKind::AgentStarted {
        family,
        workspace: Workspace::Worktree { path: "/w".into() },
        branch: branch.to_string(),
    }
}

fn to_ready(script: &mut Script, card: &str) {
    script.ok(card, 0, EventKind::IdeaCaptured { title: card.into() });
    script.ok(
        card,
        1,
        EventKind::SpecApproved {
            spec_ref: "s".into(),
            size: TaskSize::M,
            touched_paths: vec![],
        },
    );
    script.ok(card, 2, EventKind::TaskReady);
    assert_eq!(script.lane(card), Lane::Ready);
}

fn to_working(script: &mut Script, card: &str, family: ModelFamily) {
    to_ready(script, card);
    let branch = format!("jarvis/{card}");
    script.ok(card, 3, started(family, &branch));
    assert_eq!(script.lane(card), Lane::Working);
    assert_eq!(
        script.board.cards[card].branch.as_deref(),
        Some(branch.as_str())
    );
}

fn to_review(script: &mut Script, card: &str, family: ModelFamily) {
    to_working(script, card, family);
    script.ok(card, 4, EventKind::AgentFinished);
    assert_eq!(script.lane(card), Lane::Review);
    assert_eq!(script.lane(card).label(), "In review");
}

fn to_qa(script: &mut Script, card: &str, author: ModelFamily, reviewer: ModelFamily) {
    to_review(script, card, author);
    script.ok(
        card,
        5,
        EventKind::ReviewVerdict {
            family: reviewer,
            passed: true,
            head_sha: "h".into(),
        },
    );
    assert_eq!(script.lane(card), Lane::Qa);
    assert_eq!(script.lane(card).label(), "QA");
}

fn finish_through_qa(script: &mut Script, card: &str, step: i64) {
    to_working(script, card, ModelFamily::Anthropic);
    script.ok(card, 3 + step, EventKind::AgentFinished);
    script.ok(
        card,
        3 + 2 * step,
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: true,
            head_sha: "h".into(),
        },
    );
    script.ok(
        card,
        3 + 3 * step,
        EventKind::QaResult {
            passed: true,
            evidence: "qa/run".into(),
        },
    );
    assert_eq!(script.lane(card), Lane::ReadyToMerge);
}

fn completed_visits(board: &Board, lane: Lane) -> usize {
    board
        .cards
        .values()
        .flat_map(|card| &card.history)
        .filter(|visit| visit.lane == lane && visit.left_ms.is_some())
        .count()
}

fn drop_is_terminal(script: &mut Script, card: &str, ts: i64) {
    script.ok(
        card,
        ts,
        EventKind::Dropped {
            reason: format!("drop {card}"),
        },
    );
    assert_eq!(script.lane(card), Lane::Dropped);
    assert_eq!(script.lane(card).label(), "Dropped");
    assert_eq!(
        script.push(card, ts + 1, EventKind::TaskReady),
        Err(Rejection::IllegalTransition {
            from: Lane::Dropped,
            event: "task_ready".into(),
        })
    );
}

fn assert_documented_names(rows: &[LaneRow]) {
    let documented: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    let implemented: Vec<&str> = Lane::ALL.iter().map(|lane| lane.label()).collect();
    assert_eq!(
        documented, implemented,
        "BOARD_LANDSCAPE.md lanes and Lane::ALL drifted"
    );
    assert_eq!(rows.len(), 12);
}

fn assert_documented_contract(rows: &[LaneRow]) {
    let ideas = lane_row(rows, "Ideas");
    mentions("Ideas", "enters", &ideas.enters, "idea_captured");
    assert_eq!(ideas.leaves, "spec approved");
    assert_eq!(ideas.rule, "none");

    let specced = lane_row(rows, "Specced");
    mentions("Specced", "enters", &specced.enters, "spec_approved");
    mentions("Specced", "leaves", &specced.leaves, "task_ready");
    mentions("Specced", "rule", &specced.rule, "Chief of Staff");

    let ready = lane_row(rows, "Ready");
    mentions("Ready", "enters", &ready.enters, "task_ready");
    mentions("Ready", "leaves", &ready.leaves, "agent_started");
    assert_eq!(ready.rule, "none");

    let working = lane_row(rows, "Working");
    mentions("Working", "enters", &working.enters, "agent_started");
    mentions("Working", "enters", &working.enters, "failed gate");
    mentions("Working", "leaves", &working.leaves, "agent_finished");
    mentions("Working", "rule", &working.rule, "Own branch, never main");

    let needs = lane_row(rows, "Needs you");
    mentions("Needs you", "enters", &needs.enters, "agent_needs_input");
    mentions(
        "Needs you",
        "enters",
        &needs.enters,
        "Working, Review or QA",
    );
    mentions("Needs you", "leaves", &needs.leaves, "agent_resumed");
    mentions(
        "Needs you",
        "rule",
        &needs.rule,
        "Sorted longest wait first",
    );

    let review = lane_row(rows, "In review");
    mentions("In review", "enters", &review.enters, "agent_finished");
    mentions("In review", "leaves", &review.leaves, "review_verdict");
    mentions(
        "In review",
        "rule",
        &review.rule,
        "Reviewer family must differ from author family",
    );

    let qa = lane_row(rows, "QA");
    mentions("QA", "enters", &qa.enters, "review passed");
    mentions("QA", "leaves", &qa.leaves, "qa_result");
    mentions("QA", "rule", &qa.rule, "evidence pointer required");

    let merge = lane_row(rows, "Ready to merge");
    mentions("Ready to merge", "enters", &merge.enters, "QA passed");
    mentions("Ready to merge", "leaves", &merge.leaves, "merged");
    mentions("Ready to merge", "rule", &merge.rule, "CI green");
    mentions("Ready to merge", "rule", &merge.rule, "merge_approved");

    let merged = lane_row(rows, "Merged");
    mentions("Merged", "enters", &merged.enters, "merged");
    mentions("Merged", "leaves", &merged.leaves, "deployed");
    assert_eq!(merged.rule, "none");

    let shipped = lane_row(rows, "Shipped");
    mentions("Shipped", "enters", &shipped.enters, "deployed");
    mentions("Shipped", "leaves", &shipped.leaves, "lesson_captured");
    assert_eq!(shipped.rule, "none");

    let learned = lane_row(rows, "Learned");
    mentions("Learned", "enters", &learned.enters, "lesson_captured");
    assert_eq!(learned.leaves, "terminal");

    let dropped = lane_row(rows, "Dropped");
    mentions("Dropped", "enters", &dropped.enters, "dropped");
    mentions("Dropped", "enters", &dropped.enters, "any lane");
    assert_eq!(dropped.leaves, "terminal");
    mentions("Dropped", "rule", &dropped.rule, "Reason required");
}

fn assert_happy_path_crosses_every_lane() {
    let mut script = Script::new();
    let card = "happy";
    to_working(&mut script, card, ModelFamily::Anthropic);
    script.ok(card, 4, EventKind::AgentFinished);
    assert_eq!(script.lane(card), Lane::Review);
    script.ok(
        card,
        5,
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: true,
            head_sha: "abc".into(),
        },
    );
    assert_eq!(script.lane(card), Lane::Qa);
    script.ok(
        card,
        6,
        EventKind::QaResult {
            passed: true,
            evidence: "qa/happy".into(),
        },
    );
    assert_eq!(script.lane(card), Lane::ReadyToMerge);
    assert_eq!(script.lane(card).label(), "Ready to merge");
    script.ok(card, 7, EventKind::CiResult { passed: true });
    assert_eq!(script.lane(card), Lane::ReadyToMerge);
    assert_eq!(script.board.cards[card].ci_passed, Some(true));
    script.ok(card, 8, EventKind::MergeApproved { by: "tony".into() });
    assert_eq!(script.lane(card), Lane::ReadyToMerge);
    assert_eq!(
        script.board.cards[card].merge_approved_by.as_deref(),
        Some("tony")
    );
    script.ok(card, 9, EventKind::Merged { sha: "def".into() });
    assert_eq!(script.lane(card), Lane::Merged);
    script.ok(card, 10, EventKind::Deployed { env: "prod".into() });
    assert_eq!(script.lane(card), Lane::Shipped);
    script.ok(
        card,
        11,
        EventKind::LessonCaptured {
            lesson_id: "L-1".into(),
        },
    );
    assert_eq!(script.lane(card), Lane::Learned);
    assert_eq!(script.board.cards[card].lessons, vec!["L-1".to_string()]);

    let visited: Vec<Lane> = script.board.cards[card]
        .history
        .iter()
        .map(|visit| visit.lane)
        .collect();
    assert_eq!(
        visited,
        vec![
            Lane::Ideas,
            Lane::Specced,
            Lane::Ready,
            Lane::Working,
            Lane::Review,
            Lane::Qa,
            Lane::ReadyToMerge,
            Lane::Merged,
            Lane::Shipped,
            Lane::Learned,
        ]
    );
    assert_eq!(
        script.push(
            card,
            12,
            EventKind::Deployed {
                env: "again".into(),
            },
        ),
        Err(Rejection::IllegalTransition {
            from: Lane::Learned,
            event: "deployed".into(),
        })
    );
    assert_eq!(script.lane(card), Lane::Learned);
}

fn assert_failures_return_to_working() {
    let mut review = Script::new();
    to_review(&mut review, "review-fail", ModelFamily::Anthropic);
    review.ok(
        "review-fail",
        6,
        EventKind::ReviewVerdict {
            family: ModelFamily::Google,
            passed: false,
            head_sha: "a".into(),
        },
    );
    assert_eq!(review.lane("review-fail"), Lane::Working);

    let mut qa = Script::new();
    to_qa(
        &mut qa,
        "qa-fail",
        ModelFamily::Anthropic,
        ModelFamily::OpenAi,
    );
    qa.ok(
        "qa-fail",
        6,
        EventKind::QaResult {
            passed: false,
            evidence: "qa/fail".into(),
        },
    );
    assert_eq!(qa.lane("qa-fail"), Lane::Working);

    let mut gate = Script::new();
    to_review(&mut gate, "gate-fail", ModelFamily::OpenWeights);
    gate.ok(
        "gate-fail",
        6,
        EventKind::GateResult {
            gate: "tests".into(),
            passed: false,
            evidence: "runs/6".into(),
            advisory: false,
        },
    );
    assert_eq!(gate.lane("gate-fail"), Lane::Working);
    assert_eq!(gate.board.cards["gate-fail"].gate_failures, 1);
}

fn assert_needs_you_resumes_and_sorts() {
    let mut working = Script::new();
    to_working(&mut working, "from-working", ModelFamily::Anthropic);
    working.ok(
        "from-working",
        10,
        EventKind::AgentNeedsInput {
            reason: "permission".into(),
        },
    );
    assert_eq!(working.lane("from-working"), Lane::NeedsYou);
    assert_eq!(working.lane("from-working").label(), "Needs you");
    assert_eq!(
        working.board.cards["from-working"].needs_input.as_deref(),
        Some("permission")
    );
    working.ok("from-working", 11, EventKind::AgentResumed);
    assert_eq!(working.lane("from-working"), Lane::Working);
    assert_eq!(working.board.cards["from-working"].needs_input, None);

    let mut review = Script::new();
    to_review(&mut review, "from-review", ModelFamily::OpenAi);
    review.ok(
        "from-review",
        10,
        EventKind::AgentNeedsInput {
            reason: "question".into(),
        },
    );
    assert_eq!(review.lane("from-review"), Lane::NeedsYou);
    review.ok("from-review", 11, EventKind::AgentResumed);
    assert_eq!(review.lane("from-review"), Lane::Review);

    let mut qa = Script::new();
    to_qa(
        &mut qa,
        "from-qa",
        ModelFamily::Google,
        ModelFamily::Anthropic,
    );
    qa.ok(
        "from-qa",
        10,
        EventKind::AgentNeedsInput {
            reason: "screenshot".into(),
        },
    );
    assert_eq!(qa.lane("from-qa"), Lane::NeedsYou);
    qa.ok("from-qa", 11, EventKind::AgentResumed);
    assert_eq!(qa.lane("from-qa"), Lane::Qa);

    let mut ready = Script::new();
    to_ready(&mut ready, "not-yet");
    assert_eq!(
        ready.push(
            "not-yet",
            10,
            EventKind::AgentNeedsInput {
                reason: "too early".into(),
            },
        ),
        Err(Rejection::IllegalTransition {
            from: Lane::Ready,
            event: "agent_needs_input".into(),
        })
    );
    assert_eq!(ready.lane("not-yet"), Lane::Ready);

    let mut waiting = Script::new();
    to_working(&mut waiting, "early", ModelFamily::Google);
    to_working(&mut waiting, "late", ModelFamily::Google);
    waiting.ok(
        "early",
        10,
        EventKind::AgentNeedsInput { reason: "q".into() },
    );
    waiting.ok(
        "late",
        50,
        EventKind::AgentNeedsInput { reason: "q".into() },
    );
    let lanes = waiting.board.lanes(100);
    let column = lanes.get(&Lane::NeedsYou).expect("Needs you column");
    let ids: Vec<&str> = column.iter().map(|card| card.id.as_str()).collect();
    assert_eq!(ids, vec!["early", "late"]);
}

fn assert_merge_rules() {
    let mut no_ci = Script::new();
    finish_through_qa(&mut no_ci, "no-ci", 100);
    assert_eq!(no_ci.board.cards["no-ci"].ci_passed, None);
    assert_eq!(
        no_ci.push(
            "no-ci",
            10_000,
            EventKind::MergeApproved { by: "tony".into() },
        ),
        Err(Rejection::CiNotGreen)
    );
    assert_eq!(no_ci.lane("no-ci"), Lane::ReadyToMerge);

    let mut no_approval = Script::new();
    finish_through_qa(&mut no_approval, "no-approval", 100);
    no_approval.ok("no-approval", 400, EventKind::CiResult { passed: true });
    assert_eq!(
        no_approval.push("no-approval", 401, EventKind::Merged { sha: "x".into() },),
        Err(Rejection::MergeWithoutApproval)
    );
    assert_eq!(no_approval.lane("no-approval"), Lane::ReadyToMerge);
}

fn assert_dropped_from_any_non_terminal_lane() {
    let mut script = Script::new();

    script.ok(
        "ideas",
        0,
        EventKind::IdeaCaptured {
            title: "ideas".into(),
        },
    );
    assert_eq!(script.lane("ideas"), Lane::Ideas);
    drop_is_terminal(&mut script, "ideas", 20);

    script.ok(
        "specced",
        0,
        EventKind::IdeaCaptured {
            title: "specced".into(),
        },
    );
    script.ok(
        "specced",
        1,
        EventKind::SpecApproved {
            spec_ref: "s".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
    );
    assert_eq!(script.lane("specced"), Lane::Specced);
    drop_is_terminal(&mut script, "specced", 20);

    to_ready(&mut script, "ready");
    drop_is_terminal(&mut script, "ready", 20);

    to_working(&mut script, "working", ModelFamily::Anthropic);
    drop_is_terminal(&mut script, "working", 20);

    to_working(&mut script, "needs", ModelFamily::OpenAi);
    script.ok(
        "needs",
        10,
        EventKind::AgentNeedsInput { reason: "q".into() },
    );
    assert_eq!(script.lane("needs"), Lane::NeedsYou);
    drop_is_terminal(&mut script, "needs", 20);

    to_review(&mut script, "in-review", ModelFamily::Google);
    drop_is_terminal(&mut script, "in-review", 20);

    to_qa(
        &mut script,
        "qa",
        ModelFamily::Anthropic,
        ModelFamily::OpenAi,
    );
    drop_is_terminal(&mut script, "qa", 20);

    finish_through_qa(&mut script, "merge", 100);
    drop_is_terminal(&mut script, "merge", 20_000);

    finish_through_qa(&mut script, "merged", 100);
    script.ok("merged", 400, EventKind::CiResult { passed: true });
    script.ok(
        "merged",
        401,
        EventKind::MergeApproved { by: "tony".into() },
    );
    script.ok("merged", 402, EventKind::Merged { sha: "abc".into() });
    assert_eq!(script.lane("merged"), Lane::Merged);
    drop_is_terminal(&mut script, "merged", 500);

    finish_through_qa(&mut script, "shipped", 100);
    script.ok("shipped", 400, EventKind::CiResult { passed: true });
    script.ok(
        "shipped",
        401,
        EventKind::MergeApproved { by: "tony".into() },
    );
    script.ok("shipped", 402, EventKind::Merged { sha: "abc".into() });
    script.ok("shipped", 403, EventKind::Deployed { env: "prod".into() });
    assert_eq!(script.lane("shipped"), Lane::Shipped);
    drop_is_terminal(&mut script, "shipped", 500);
}

fn assert_blocked_and_ci_are_flags() {
    assert!(
        LANDSCAPE.contains("Blocked and CI-failed are **flags on a card**, not lanes"),
        "BOARD_LANDSCAPE.md should still say blocked and CI-failed are flags"
    );
    for lane in Lane::ALL {
        let label = lane.label().to_ascii_lowercase();
        assert_ne!(label, "blocked");
        assert_ne!(label, "ci failed");
        assert_ne!(label, "ci-failed");
    }

    let mut script = Script::new();
    to_working(&mut script, "blocked", ModelFamily::Google);
    script.ok(
        "blocked",
        10,
        EventKind::Blocked {
            reason: "secrets".into(),
        },
    );
    assert_eq!(script.lane("blocked"), Lane::Working);
    assert_eq!(
        script.board.cards["blocked"].blocked.as_deref(),
        Some("secrets")
    );
    script.ok("blocked", 11, EventKind::Unblocked);
    assert_eq!(script.lane("blocked"), Lane::Working);
    assert_eq!(script.board.cards["blocked"].blocked, None);

    let mut red = Script::new();
    finish_through_qa(&mut red, "red-ci", 100);
    red.ok("red-ci", 10_000, EventKind::CiResult { passed: false });
    assert_eq!(red.board.cards["red-ci"].ci_passed, Some(false));
    assert_eq!(red.lane("red-ci"), Lane::Working);
}

fn expected_factory_lane(machine: &str, state: &str) -> Option<Lane> {
    EXPECTED_FACTORY_LANES
        .iter()
        .find(|(expected_machine, expected_state, _)| {
            *expected_machine == machine && *expected_state == state
        })
        .map(|(_, _, lane)| *lane)
}

fn card_states(export: &serde_json::Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for machine in factory::CARD_MACHINES {
        let states = export["machines"][machine]["states"]
            .as_array()
            .unwrap_or_else(|| panic!("{machine} missing from factory/machines.json"));
        for state in states {
            let state = state
                .as_str()
                .unwrap_or_else(|| panic!("{machine} state is not a string"));
            out.push((machine.to_string(), state.to_string()));
        }
    }
    out
}

fn assert_factory_state_mapping_holds() {
    assert!(
        LANDSCAPE.contains("14 declared state machines"),
        "BOARD_LANDSCAPE.md should still describe the factory export"
    );
    assert!(LANDSCAPE.contains("factory/machines.json"));
    assert_eq!(
        factory::CARD_MACHINES,
        ["ROADMAP", "EXECUTION", "AUTOPILOT", "SHIP", "PROPOSAL"]
    );
    let export: serde_json::Value =
        serde_json::from_str(MACHINES).expect("factory/machines.json parses");
    let source = export["source"].as_str().expect("machines.json source");
    assert!(
        source.contains("software-factory"),
        "factory/machines.json should be the factory export, source was {source}"
    );
    let machines = export["machines"].as_object().expect("machines object");
    assert_eq!(machines.len(), 14);

    let mut spec_pairs = BTreeSet::new();
    for &(machine, state, lane) in EXPECTED_FACTORY_LANES {
        assert!(
            spec_pairs.insert((machine, state)),
            "duplicate spec {machine}.{state}"
        );
        assert_eq!(
            factory::lane_for(machine, state),
            Some(lane),
            "{machine}.{state}"
        );
    }

    let file_states = card_states(&export);
    assert_eq!(file_states.len(), spec_pairs.len());
    for (machine, state) in &file_states {
        let expected = expected_factory_lane(machine, state).unwrap_or_else(|| {
            panic!("{machine}.{state} is in the factory export but has no expected lane")
        });
        assert_eq!(
            factory::lane_for(machine, state),
            Some(expected),
            "{machine}.{state}"
        );
        assert!(
            spec_pairs.contains(&(machine.as_str(), state.as_str())),
            "{machine}.{state} missing from the locked mapping"
        );
    }
    for &(machine, state) in &spec_pairs {
        assert!(
            file_states
                .iter()
                .any(|(file_machine, file_state)| file_machine == machine && file_state == state),
            "{machine}.{state} is locked but missing from factory/machines.json"
        );
    }

    for (machine, body) in machines {
        if factory::CARD_MACHINES.contains(&machine.as_str()) {
            continue;
        }
        let states = body["states"]
            .as_array()
            .unwrap_or_else(|| panic!("{machine} has no states"));
        for state in states {
            let state = state
                .as_str()
                .unwrap_or_else(|| panic!("{machine} state is not a string"));
            assert_eq!(
                factory::lane_for(machine, state),
                None,
                "{machine}.{state} is a badge state, not a lane"
            );
        }
    }
}

#[test]
fn crates_jarvis_board_implements_the_lane_table_in_docs_pack_research_board_landscape_md() {
    let rows = documented_lane_table(LANDSCAPE);
    assert_documented_names(&rows);
    assert_documented_contract(&rows);
    assert_happy_path_crosses_every_lane();
    assert_failures_return_to_working();
    assert_needs_you_resumes_and_sorts();
    assert_merge_rules();
    assert_dropped_from_any_non_terminal_lane();
    assert_blocked_and_ci_are_flags();
    assert_factory_state_mapping_holds();
}

#[test]
fn given_a_review_verdict_from_the_authors_model_family_when_applied_then_the_result_is_rejection_same_family_review_and_the_card_stays_in_review(
) {
    let authors = [
        ModelFamily::Anthropic,
        ModelFamily::OpenAi,
        ModelFamily::Google,
        ModelFamily::OpenWeights,
        ModelFamily::Other("studio".into()),
    ];
    for author in authors {
        let mut script = Script::new();
        to_review(&mut script, "c", author.clone());
        assert_eq!(
            script.board.cards["c"].author_family.as_ref(),
            Some(&author)
        );
        let result = script.push(
            "c",
            10,
            EventKind::ReviewVerdict {
                family: author,
                passed: true,
                head_sha: "abc".into(),
            },
        );
        assert_eq!(result, Err(Rejection::SameFamilyReview));
        assert_eq!(script.lane("c"), Lane::Review);
        assert_eq!(script.lane("c").label(), "In review");
    }
}

#[test]
fn given_a_card_in_ready_to_merge_with_no_ci_result_when_merge_approved_arrives_then_the_result_is_rejection_ci_not_green(
) {
    let mut script = Script::new();
    finish_through_qa(&mut script, "c", 100);
    assert_eq!(script.lane("c"), Lane::ReadyToMerge);
    assert_eq!(script.lane("c").label(), "Ready to merge");
    assert_eq!(script.board.cards["c"].ci_passed, None);
    assert_eq!(
        script.push("c", 10_000, EventKind::MergeApproved { by: "tony".into() },),
        Err(Rejection::CiNotGreen)
    );
    assert_eq!(script.lane("c"), Lane::ReadyToMerge);
    assert_eq!(script.board.cards["c"].ci_passed, None);
    assert_eq!(script.board.cards["c"].merge_approved_by, None);
}

#[test]
fn given_fewer_than_5_completed_visits_per_lane_when_eta_is_requested_then_it_returns_none() {
    #[allow(clippy::assertions_on_constants)]
    {
        assert_eq!(MIN_SAMPLES, 5);
    }
    assert!(LANDSCAPE.contains("fewer than 5 samples per lane"));

    let mut none_yet = Script::new();
    to_working(&mut none_yet, "live", ModelFamily::Anthropic);
    assert_eq!(completed_visits(&none_yet.board, Lane::Working), 0);
    assert_eq!(completed_visits(&none_yet.board, Lane::Review), 0);
    assert_eq!(completed_visits(&none_yet.board, Lane::Qa), 0);
    assert_eq!(
        Estimator::from_board(&none_yet.board).eta(&none_yet.board.cards["live"]),
        None
    );

    let mut few = Script::new();
    for index in 0..4 {
        finish_through_qa(&mut few, &format!("done{index}"), 100 * (index + 1));
    }
    to_working(&mut few, "live", ModelFamily::Anthropic);
    let open = few.board.cards["live"].history.last().expect("open visit");
    assert_eq!(open.lane, Lane::Working);
    assert_eq!(open.left_ms, None);
    assert_eq!(completed_visits(&few.board, Lane::Working), 4);
    assert_eq!(completed_visits(&few.board, Lane::Review), 4);
    assert_eq!(completed_visits(&few.board, Lane::Qa), 4);
    assert_eq!(
        Estimator::from_board(&few.board).eta(&few.board.cards["live"]),
        None
    );

    // One more finished Working visit puts that lane at 5. Review and QA stay at 4.
    to_working(&mut few, "partial", ModelFamily::Anthropic);
    few.ok("partial", 3 + 100, EventKind::AgentFinished);
    assert_eq!(few.lane("partial"), Lane::Review);
    assert_eq!(completed_visits(&few.board, Lane::Working), 5);
    assert_eq!(completed_visits(&few.board, Lane::Review), 4);
    assert_eq!(completed_visits(&few.board, Lane::Qa), 4);
    assert_eq!(
        Estimator::from_board(&few.board).eta(&few.board.cards["live"]),
        None
    );
}

#[test]
fn given_factory_machines_json_exported_from_the_factory_when_every_card_state_in_the_factory_has_a_lane_runs_then_all_roadmap_execution_autopilot_ship_and_proposal_states_map_to_a_lane(
) {
    assert_eq!(
        factory::CARD_MACHINES,
        ["ROADMAP", "EXECUTION", "AUTOPILOT", "SHIP", "PROPOSAL"]
    );
    let export: serde_json::Value =
        serde_json::from_str(MACHINES).expect("factory/machines.json parses");
    let source = export["source"].as_str().expect("machines.json source");
    assert!(
        source.contains("software-factory"),
        "factory/machines.json should be the factory export, source was {source}"
    );

    let mut unplaced = Vec::new();
    let mut placed = 0usize;
    for machine in ["ROADMAP", "EXECUTION", "AUTOPILOT", "SHIP", "PROPOSAL"] {
        let states = export["machines"][machine]["states"]
            .as_array()
            .unwrap_or_else(|| panic!("{machine} missing from factory/machines.json"));
        assert!(!states.is_empty(), "{machine} exported no states");
        for state in states {
            let state = state
                .as_str()
                .unwrap_or_else(|| panic!("{machine} state is not a string"));
            match factory::lane_for(machine, state) {
                Some(lane) => {
                    assert!(
                        Lane::ALL.contains(&lane),
                        "{machine}.{state} mapped to {lane:?}, which is not a board lane"
                    );
                    placed += 1;
                }
                None => unplaced.push(format!("{machine}.{state}")),
            }
        }
    }
    assert!(
        unplaced.is_empty(),
        "factory states with no lane: {unplaced:?}"
    );
    assert_eq!(placed, 6 + 9 + 20 + 3 + 5);
}
