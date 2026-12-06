//! Acceptance tests for the E3 CodeGraph overlap scaffold.
//!
//! FR-8.1 touched paths and caller overlap, FR-8.2 claim wait and sequence,
//! and the FR-8.6 assign-back stub. The caller graph and the conflict handoff
//! are fixtures labeled MOCK. The log fold does not read the graph.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use jarvis_codegraph::{
    load_conflict_fixture, load_mock_graph, overlap_per_ten_thousand, parse_touched_paths,
    propose_claim, propose_close, propose_conflict, propose_release, propose_start, ClaimPolicy,
    ClaimRequest, CloseRequest, CodeEvent, CodeKind, CodeLog, ConflictReport, LogError,
    ProjectRejection, ProposeError, ReleaseRequest, StartRequest,
};

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn graph() -> jarvis_codegraph::CodeGraph {
    load_mock_graph(&read("graph.json")).expect("mock graph")
}

fn start<'a>(
    card: &'a str,
    spec_ref: &'a str,
    markdown: &'a str,
    policy: ClaimPolicy,
    threshold: u32,
    prefix: &'a str,
    ts: i64,
) -> StartRequest<'a> {
    StartRequest {
        org_id: "amaris",
        project_id: "jarvis",
        card_id: card,
        spec_ref,
        spec_markdown: markdown,
        policy,
        threshold_per_ten_thousand: threshold,
        ts_ms: ts,
        id_prefix: prefix,
    }
}

fn push(log: &mut CodeLog, events: Vec<CodeEvent>) {
    for event in events {
        log.append(event).expect("append");
    }
}

fn claim<'a>(
    card: &'a str,
    paths: &'a [&'a str],
    modules: &'a [&'a str],
    policy: ClaimPolicy,
    prefix: &'a str,
    ts: i64,
) -> ClaimRequest<'a> {
    ClaimRequest {
        org_id: "amaris",
        project_id: "jarvis",
        card_id: card,
        paths,
        modules,
        policy,
        ts_ms: ts,
        id_prefix: prefix,
    }
}

fn story(graph: &jarvis_codegraph::CodeGraph) -> CodeLog {
    let login = read("specs/login.md");
    let session = read("specs/session.md");
    let audit = read("specs/audit.md");
    let billing = read("specs/billing.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            graph,
            &start(
                "c-login",
                "fixtures/specs/login.md",
                &login,
                ClaimPolicy::Sequence,
                0,
                "login",
                1_000,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    {
        let events = propose_start(
            &log,
            graph,
            &start(
                "c-session",
                "fixtures/specs/session.md",
                &session,
                ClaimPolicy::Sequence,
                0,
                "session",
                2_000,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    {
        let events = propose_start(
            &log,
            graph,
            &start(
                "c-audit",
                "fixtures/specs/audit.md",
                &audit,
                ClaimPolicy::Sequence,
                0,
                "audit",
                3_000,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    {
        let events = propose_start(
            &log,
            graph,
            &start(
                "c-billing",
                "fixtures/specs/billing.md",
                &billing,
                ClaimPolicy::Sequence,
                0,
                "billing",
                4_000,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    log
}

#[test]
fn touched_paths_are_read_from_the_spec_section_and_ignore_other_mentions() {
    let paths = parse_touched_paths(&read("specs/login.md")).unwrap();
    assert_eq!(
        paths.into_iter().collect::<Vec<_>>(),
        vec!["src/auth/login.rs".to_string()]
    );

    let missing = "# Hello\nSee src/auth/login.rs\n";
    let err = parse_touched_paths(missing).unwrap_err();
    assert!(err.contains("not found"), "{err}");

    let empty = "## Touched paths\n\n## Next\n";
    let err = parse_touched_paths(empty).unwrap_err();
    assert!(err.contains("empty"), "{err}");

    let parent = "## Touched paths\n- ../secrets.env\n";
    let err = parse_touched_paths(parent).unwrap_err();
    assert!(err.contains("normalized"), "{err}");

    let absolute = "## Touched paths\n- /etc/passwd\n";
    let err = parse_touched_paths(absolute).unwrap_err();
    assert!(err.contains("relative"), "{err}");

    let twice = "## Touched paths\n- src/a.rs\n## Touched paths\n- src/b.rs\n";
    let err = parse_touched_paths(twice).unwrap_err();
    assert!(err.contains("more than once"), "{err}");

    let graph = graph();
    let log = CodeLog::default();
    let err = propose_start(
        &log,
        &graph,
        &start(
            "c",
            "specs/missing.md",
            missing,
            ClaimPolicy::Wait,
            0,
            "bad",
            1,
        ),
    )
    .unwrap_err();
    assert!(matches!(err, ProposeError::Spec(_)));
    assert!(log.events().is_empty());
}

#[test]
fn fr_8_1_overlap_ratio_is_shared_paths_over_expanded_paths() {
    assert_eq!(overlap_per_ten_thousand(1, 2), 5_000);
    assert_eq!(overlap_per_ten_thousand(2, 3), 6_666);
    assert_eq!(overlap_per_ten_thousand(0, 4), 0);
    assert_eq!(overlap_per_ten_thousand(1, 0), 0);

    let graph = graph();
    let login = read("specs/login.md");
    let session = read("specs/session.md");
    let both = "## Touched paths\n- src/auth/login.rs\n- src/auth/session.rs\n";
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    {
        let events = propose_start(
            &log,
            &graph,
            &start(
                "c-session",
                "session.md",
                &session,
                ClaimPolicy::Wait,
                0,
                "s",
                2,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    let events = propose_start(
        &log,
        &graph,
        &start("c-both", "both.md", both, ClaimPolicy::Sequence, 0, "b", 3),
    )
    .unwrap();
    let CodeKind::OverlapPredicted {
        overlaps,
        expanded_paths,
        ..
    } = &events[1].kind
    else {
        panic!("overlap event");
    };
    assert_eq!(expanded_paths.len(), 3);
    let login_peer = overlaps
        .iter()
        .find(|peer| peer.card_id == "c-login")
        .unwrap();
    assert_eq!(login_peer.shared_paths.len(), 2);
    assert_eq!(login_peer.overlap_per_ten_thousand, 6_666);
}

#[test]
fn fr_8_1_when_a_card_is_about_to_start_predict_overlap_from_touched_paths_and_callers_and_warn_past_the_threshold(
) {
    let graph = graph();
    let login = read("specs/login.md");
    let session = read("specs/session.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let events = propose_start(
        &log,
        &graph,
        &start(
            "c-session",
            "session.md",
            &session,
            ClaimPolicy::Wait,
            4_999,
            "s",
            2,
        ),
    )
    .unwrap();
    let CodeKind::OverlapPredicted {
        graph_label,
        overlaps,
        warned,
        threshold_per_ten_thousand,
        ..
    } = &events[1].kind
    else {
        panic!("overlap event");
    };
    assert_eq!(graph_label, "MOCK");
    assert_eq!(*threshold_per_ten_thousand, 4_999);
    assert!(*warned);
    assert_eq!(overlaps.len(), 1);
    assert_eq!(overlaps[0].card_id, "c-login");
    assert_eq!(
        overlaps[0].shared_paths,
        vec!["src/auth/login.rs".to_string()]
    );
    assert_eq!(overlaps[0].overlap_per_ten_thousand, 5_000);
    let touched = parse_touched_paths(&session).unwrap();
    assert!(!touched.contains("src/auth/login.rs"));
}

#[test]
fn fr_8_1_overlap_at_the_threshold_does_not_warn() {
    let graph = graph();
    let login = read("specs/login.md");
    let session = read("specs/session.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start(
                "c-login",
                "login.md",
                &login,
                ClaimPolicy::Wait,
                5_000,
                "l",
                1,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    let events = propose_start(
        &log,
        &graph,
        &start(
            "c-session",
            "session.md",
            &session,
            ClaimPolicy::Wait,
            5_000,
            "s",
            2,
        ),
    )
    .unwrap();
    let CodeKind::OverlapPredicted {
        overlaps, warned, ..
    } = &events[1].kind
    else {
        panic!("overlap event");
    };
    assert!(!warned);
    assert_eq!(overlaps[0].overlap_per_ten_thousand, 5_000);
    push(&mut log, events);
    let line = log
        .replay()
        .mock_lines()
        .into_iter()
        .find(|line| line.contains("c-session"))
        .unwrap();
    assert!(line.starts_with("MOCK overlap:"), "{line}");
    assert!(!line.contains("warning"), "{line}");
}

#[test]
fn fr_8_1_callers_are_one_hop_and_callees_are_not_treated_as_overlap() {
    let graph = graph();
    let login = read("specs/login.md");
    let routes = read("specs/routes.md");
    let billing = read("specs/billing.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let login_card = log.replay().cards["c-login"].clone();
    assert!(login_card.expanded.contains("src/api/routes.rs"));
    assert!(!login_card.expanded.contains("src/app.rs"));
    assert!(!login_card.expanded.contains("src/auth/session.rs"));

    let route_events = propose_start(
        &log,
        &graph,
        &start(
            "c-routes",
            "routes.md",
            &routes,
            ClaimPolicy::Wait,
            0,
            "r",
            2,
        ),
    )
    .unwrap();
    let CodeKind::OverlapPredicted {
        expanded_paths,
        overlaps,
        warned,
        ..
    } = &route_events[1].kind
    else {
        panic!("overlap event");
    };
    assert!(*warned);
    assert!(expanded_paths.contains(&"src/app.rs".to_string()));
    assert!(!expanded_paths.contains(&"src/auth/login.rs".to_string()));
    assert_eq!(
        overlaps[0].shared_paths,
        vec!["src/api/routes.rs".to_string()]
    );
    assert!(matches!(
        route_events[2].kind,
        CodeKind::FilesClaimed { .. }
    ));

    {
        let events = route_events;
        push(&mut log, events);
    };
    let bill = propose_start(
        &log,
        &graph,
        &start(
            "c-billing",
            "billing.md",
            &billing,
            ClaimPolicy::Wait,
            0,
            "b",
            3,
        ),
    )
    .unwrap();
    let CodeKind::OverlapPredicted {
        expanded_paths,
        overlaps,
        warned,
        ..
    } = &bill[1].kind
    else {
        panic!("overlap event");
    };
    assert!(!warned);
    assert!(overlaps.is_empty());
    assert_eq!(expanded_paths, &vec!["src/billing/invoice.rs".to_string()]);
    assert!(!expanded_paths.contains(&"src/billing/tax.rs".to_string()));
}

#[test]
fn fr_8_1_caller_overlap_warns_without_blocking_a_different_file() {
    let graph = graph();
    let login = read("specs/login.md");
    let session = read("specs/session.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let events = propose_start(
        &log,
        &graph,
        &start(
            "c-session",
            "session.md",
            &session,
            ClaimPolicy::Wait,
            0,
            "s",
            2,
        ),
    )
    .unwrap();
    assert!(matches!(
        events[1].kind,
        CodeKind::OverlapPredicted { warned: true, .. }
    ));
    match &events[2].kind {
        CodeKind::FilesClaimed { paths, modules } => {
            assert_eq!(paths, &vec!["src/auth/session.rs".to_string()]);
            assert!(modules.is_empty());
        }
        other => panic!("expected a claim, got {other:?}"),
    }
}

#[test]
fn fr_8_1_prediction_replays_from_the_event_log_without_reading_the_graph() {
    let body = read("replay.jsonl");
    let log = CodeLog::from_jsonl(&body).expect("replay fixture");
    let projection = log.replay();
    assert!(projection.rejected.is_empty(), "{:?}", projection.rejected);
    let again = CodeLog::from_jsonl(&log.to_jsonl()).unwrap().replay();
    assert_eq!(again, projection);

    let login = &projection.cards["c-login"];
    assert!(login.expanded.contains("src/api/routes.rs"));
    assert!(!login.touched.contains("src/api/routes.rs"));
    assert!(!login.expanded.contains("src/app.rs"));
    assert_eq!(login.graph_label.as_deref(), Some("MOCK"));
    assert!(!login.warned);
    assert!(login.hold.paths.contains("src/auth/login.rs"));

    let session = &projection.cards["c-session"];
    assert!(session.warned);
    assert_eq!(session.overlaps[0].card_id, "c-login");
    assert_eq!(session.overlaps[0].overlap_per_ten_thousand, 5_000);
    assert_eq!(
        session.overlaps[0].shared_paths,
        vec!["src/auth/login.rs".to_string()]
    );
    assert!(session.hold.paths.contains("src/auth/session.rs"));

    let audit = &projection.cards["c-audit"];
    assert!(audit.warned);
    assert!(audit.sequenced_after.contains("c-login"));
    assert!(audit.sequenced_paths.contains("src/auth/login.rs"));
    assert!(!audit.hold.paths.contains("src/auth/login.rs"));

    let billing = &projection.cards["c-billing"];
    assert!(!billing.warned);
    assert!(billing.overlaps.is_empty());
    assert_eq!(
        billing.expanded,
        BTreeSet::from(["src/billing/invoice.rs".to_string()])
    );
    assert!(billing.hold.paths.contains("src/billing/invoice.rs"));
    assert!(projection.ready_sequenced("src/auth/login.rs").is_none());

    let lines = projection.mock_lines();
    assert!(
        lines.iter().all(|line| line.starts_with("MOCK ")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|line| line.contains("overlap warning")));
    assert!(lines.iter().any(|line| line.contains("claim sequenced")));
}

#[test]
fn replay_fixture_matches_the_proposer() {
    let body = story(&graph()).to_jsonl();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("replay.jsonl");
    if std::env::var("JARVIS_WRITE_REPLAY").ok().as_deref() == Some("1") {
        fs::write(&path, &body).unwrap();
    }
    let committed = fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(committed, body, "replay fixture drifted from the proposer");
}

#[test]
fn fr_8_2_a_second_card_that_needs_a_claimed_path_waits() {
    let graph = graph();
    let login = read("specs/login.md");
    let audit = read("specs/audit.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let events = propose_start(
        &log,
        &graph,
        &start("c-audit", "audit.md", &audit, ClaimPolicy::Wait, 0, "a", 2),
    )
    .unwrap();
    match &events[2].kind {
        CodeKind::ClaimWaiting {
            holders,
            paths,
            modules,
        } => {
            assert_eq!(holders, &vec!["c-login".to_string()]);
            assert_eq!(paths, &vec!["src/auth/login.rs".to_string()]);
            assert!(modules.is_empty());
        }
        other => panic!("expected a wait, got {other:?}"),
    }
    push(&mut log, events);
    let audit = &log.replay().cards["c-audit"];
    assert!(audit.hold.paths.is_empty());
    assert!(audit.waiting_holders.contains("c-login"));
    let line = log
        .replay()
        .mock_lines()
        .into_iter()
        .find(|line| line.contains("claim waiting"))
        .unwrap();
    assert!(line.starts_with("MOCK "), "{line}");
}

#[test]
fn fr_8_2_a_second_card_that_needs_a_claimed_path_is_sequenced_after_the_first() {
    let graph = graph();
    let login = read("specs/login.md");
    let audit = read("specs/audit.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start(
                "c-login",
                "login.md",
                &login,
                ClaimPolicy::Sequence,
                0,
                "l",
                1,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    let events = propose_start(
        &log,
        &graph,
        &start(
            "c-audit",
            "audit.md",
            &audit,
            ClaimPolicy::Sequence,
            0,
            "a",
            2,
        ),
    )
    .unwrap();
    match &events[2].kind {
        CodeKind::ClaimSequenced { after, paths, .. } => {
            assert_eq!(after, &vec!["c-login".to_string()]);
            assert_eq!(paths, &vec!["src/auth/login.rs".to_string()]);
        }
        other => panic!("expected a sequence, got {other:?}"),
    }
    push(&mut log, events);
    let projection = log.replay();
    assert!(projection.ready_sequenced("src/auth/login.rs").is_none());
    assert_eq!(
        projection.cards["c-audit"].sequenced_after,
        BTreeSet::from(["c-login".to_string()])
    );
}

#[test]
fn fr_8_2_after_the_holder_releases_the_sequenced_card_can_claim() {
    let graph = graph();
    let login = read("specs/login.md");
    let audit = read("specs/audit.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start(
                "c-login",
                "login.md",
                &login,
                ClaimPolicy::Sequence,
                0,
                "l",
                1,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    {
        let events = propose_start(
            &log,
            &graph,
            &start(
                "c-audit",
                "audit.md",
                &audit,
                ClaimPolicy::Sequence,
                0,
                "a",
                2,
            ),
        )
        .unwrap();
        push(&mut log, events);
    };
    let release = propose_release(
        &log,
        &ReleaseRequest {
            org_id: "amaris",
            project_id: "jarvis",
            card_id: "c-login",
            paths: &["src/auth/login.rs"],
            modules: &[],
            ts_ms: 3,
            id: "rel-1",
        },
    )
    .unwrap();
    log.append(release).unwrap();
    assert_eq!(
        log.replay().ready_sequenced("src/auth/login.rs"),
        Some("c-audit")
    );
    let granted = propose_claim(
        &log,
        &claim(
            "c-audit",
            &["src/auth/login.rs"],
            &[],
            ClaimPolicy::Sequence,
            "grant",
            4,
        ),
    )
    .unwrap();
    assert!(matches!(granted[0].kind, CodeKind::FilesClaimed { .. }));
    {
        let events = granted;
        push(&mut log, events);
    };
    let granted_projection = log.replay();
    assert_eq!(
        granted_projection.holders("src/auth/login.rs"),
        vec!["c-audit"]
    );
}

#[test]
fn fr_8_2_closing_the_holder_frees_the_path() {
    let graph = graph();
    let login = read("specs/login.md");
    let audit = read("specs/audit.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-audit", "audit.md", &audit, ClaimPolicy::Wait, 0, "a", 2),
        )
        .unwrap();
        push(&mut log, events);
    };
    let close = propose_close(
        &log,
        &CloseRequest {
            org_id: "amaris",
            project_id: "jarvis",
            card_id: "c-login",
            reason: "dropped",
            ts_ms: 3,
            id: "close-1",
        },
    )
    .unwrap();
    log.append(close).unwrap();
    assert!(log.replay().holders("src/auth/login.rs").is_empty());
    assert!(!log.replay().cards["c-login"].is_open());
    let granted = propose_claim(
        &log,
        &claim(
            "c-audit",
            &["src/auth/login.rs"],
            &[],
            ClaimPolicy::Wait,
            "grant",
            4,
        ),
    )
    .unwrap();
    assert!(matches!(granted[0].kind, CodeKind::FilesClaimed { .. }));
}

#[test]
fn fr_8_2_a_module_claim_covers_paths_inside_the_module() {
    let mut log = CodeLog::default();
    {
        let events = propose_claim(
            &log,
            &claim("c-auth", &[], &["src/auth"], ClaimPolicy::Wait, "mod", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let claimed = log.replay();
    assert_eq!(claimed.holders("src/auth/login.rs"), vec!["c-auth"]);
    assert!(claimed.holders("src/authentication.rs").is_empty());

    let child = "## Touched paths\n- src/auth/login.rs\n";
    let graph = graph();
    let events = propose_start(
        &log,
        &graph,
        &start("c-child", "child.md", child, ClaimPolicy::Wait, 0, "c", 2),
    )
    .unwrap();
    assert!(matches!(events[2].kind, CodeKind::ClaimWaiting { .. }));

    let sibling = "## Touched paths\n- src/authentication.rs\n";
    let events = propose_start(
        &log,
        &graph,
        &start(
            "c-sibling",
            "sibling.md",
            sibling,
            ClaimPolicy::Wait,
            0,
            "sib",
            3,
        ),
    )
    .unwrap();
    assert!(matches!(events[2].kind, CodeKind::FilesClaimed { .. }));

    let parent = propose_claim(
        &log,
        &claim("c-root", &[], &["src"], ClaimPolicy::Wait, "root", 4),
    )
    .unwrap();
    assert!(matches!(parent[0].kind, CodeKind::ClaimWaiting { .. }));
}

#[test]
fn fr_8_2_a_path_claim_does_not_cover_children() {
    let mut log = CodeLog::default();
    {
        let events = propose_claim(
            &log,
            &claim("c-file", &["src/auth"], &[], ClaimPolicy::Wait, "f", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let child = "## Touched paths\n- src/auth/login.rs\n";
    let events = propose_start(
        &log,
        &graph(),
        &start("c-child", "child.md", child, ClaimPolicy::Wait, 0, "c", 2),
    )
    .unwrap();
    assert!(matches!(events[2].kind, CodeKind::FilesClaimed { .. }));
    assert!(log.replay().holders("src/auth/login.rs").is_empty());
}

#[test]
fn fr_8_2_overlapping_pair_is_sequenced_and_a_disjoint_card_claims_immediately() {
    let log = story(&graph());
    let projection = log.replay();
    assert!(projection.cards["c-login"]
        .hold
        .paths
        .contains("src/auth/login.rs"));
    assert!(projection.cards["c-audit"]
        .sequenced_after
        .contains("c-login"));
    assert!(projection.cards["c-audit"].hold.paths.is_empty());
    assert!(projection.cards["c-billing"]
        .hold
        .paths
        .contains("src/billing/invoice.rs"));
    assert!(!projection.cards["c-billing"].warned);
    assert!(projection.rejected.is_empty(), "{:?}", projection.rejected);
}

#[test]
fn fr_8_6_conflict_is_assigned_back_to_the_owning_agent_with_both_diffs_and_the_base() {
    let fixture = load_conflict_fixture(&read("conflict.json")).unwrap();
    let graph = graph();
    let login = read("specs/login.md");
    let mut log = CodeLog::default();
    {
        let events = propose_start(
            &log,
            &graph,
            &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
        )
        .unwrap();
        push(&mut log, events);
    };
    let before = log.clone();
    let missing = propose_conflict(
        &log,
        &ConflictReport {
            org_id: "amaris",
            project_id: "jarvis",
            path: "src/billing/tax.rs",
            base: "a",
            ours: "b",
            theirs: "c",
            ts_ms: 2,
            id: "no-owner",
        },
    )
    .unwrap_err();
    assert!(matches!(missing, ProposeError::NoOwner { .. }));
    assert_eq!(log, before);

    let event = propose_conflict(
        &log,
        &ConflictReport {
            org_id: "amaris",
            project_id: "jarvis",
            path: &fixture.path,
            base: &fixture.base,
            ours: &fixture.ours,
            theirs: &fixture.theirs,
            ts_ms: 3,
            id: "conflict-1",
        },
    )
    .unwrap();
    assert_eq!(event.card_id, "c-login");
    match &event.kind {
        CodeKind::ConflictAssigned {
            path,
            base,
            ours,
            theirs,
            label,
            return_lane,
        } => {
            assert_eq!(path, &fixture.path);
            assert_eq!(base, &fixture.base);
            assert_eq!(ours, &fixture.ours);
            assert_eq!(theirs, &fixture.theirs);
            assert_eq!(label, "MOCK");
            assert_eq!(return_lane, "working");
        }
        other => panic!("expected a conflict assignment, got {other:?}"),
    }
    let json = serde_json::to_string(&event).unwrap();
    assert!(!json.contains("resolved"), "{json}");
    log.append(event).unwrap();
    let projection = log.replay();
    assert!(projection.rejected.is_empty(), "{:?}", projection.rejected);
    let card = &projection.cards["c-login"];
    assert!(card.hold.paths.contains("src/auth/login.rs"));
    assert_eq!(card.conflicts.len(), 1);
    assert_eq!(card.conflicts[0].base, fixture.base);
    assert_eq!(card.conflicts[0].ours, fixture.ours);
    assert_eq!(card.conflicts[0].theirs, fixture.theirs);
    assert_eq!(card.conflicts[0].return_lane, "working");
    let line = projection
        .mock_lines()
        .into_iter()
        .find(|line| line.contains("assigned back"))
        .unwrap();
    assert!(
        line.starts_with("MOCK conflict assigned back to c-login"),
        "{line}"
    );
    assert!(line.contains("return lane working"), "{line}");

    {
        let events = propose_claim(
            &log,
            &claim("c-mod", &[], &["src/billing"], ClaimPolicy::Wait, "mod", 4),
        )
        .unwrap();
        push(&mut log, events);
    };
    let module_event = propose_conflict(
        &log,
        &ConflictReport {
            org_id: "amaris",
            project_id: "jarvis",
            path: "src/billing/invoice.rs",
            base: "base",
            ours: "ours",
            theirs: "theirs",
            ts_ms: 5,
            id: "conflict-mod",
        },
    )
    .unwrap();
    assert_eq!(module_event.card_id, "c-mod");
}

#[test]
fn conflict_assign_back_is_a_mock_stub_and_does_not_invent_a_resolution() {
    let mut bad = serde_json::json!({
        "id": "bad",
        "seq": 1,
        "ts_ms": 1,
        "org_id": "amaris",
        "project_id": "jarvis",
        "card_id": "c-login",
        "kind": {
            "type": "spec_touched_paths_recorded",
            "spec_ref": "s",
            "paths": ["src/auth/login.rs"]
        }
    });
    let mut log = CodeLog::from_jsonl(&format!("{bad}\n")).unwrap();
    bad["id"] = serde_json::json!("bad-2");
    bad["seq"] = serde_json::json!(2);
    bad["kind"] = serde_json::json!({
        "type": "files_claimed",
        "paths": ["src/auth/login.rs"],
        "modules": []
    });
    log.append(serde_json::from_value(bad).unwrap()).unwrap();
    let mut forged = log.events()[1].clone();
    forged.id = "forged".into();
    forged.seq = 3;
    forged.kind = CodeKind::ConflictAssigned {
        path: "src/auth/login.rs".into(),
        base: "b".into(),
        ours: "o".into(),
        theirs: "t".into(),
        label: "resolved".into(),
        return_lane: "working".into(),
    };
    log.append(forged).unwrap();
    let projection = log.replay();
    assert_eq!(
        projection.rejected,
        vec![("forged".into(), ProjectRejection::MockLabelRequired)]
    );
    assert!(projection.cards["c-login"].conflicts.is_empty());
}

#[test]
fn a_graph_or_conflict_fixture_without_mock_is_refused() {
    let err = load_mock_graph(r#"{"label":"live","note":"MOCK","edges":[]}"#).unwrap_err();
    assert!(err.contains("MOCK"), "{err}");
    let err = load_mock_graph(r#"{"label":"MOCK","note":"live index","edges":[]}"#).unwrap_err();
    assert!(err.contains("MOCK"), "{err}");
    let err = load_conflict_fixture(
        r#"{"label":"live","note":"MOCK","path":"src/a.rs","base":"","ours":"","theirs":""}"#,
    )
    .unwrap_err();
    assert!(err.contains("MOCK"), "{err}");
}

#[test]
fn duplicate_card_seq_is_rejected_and_the_stored_event_is_unchanged() {
    let graph = graph();
    let login = read("specs/login.md");
    let mut log = CodeLog::default();
    let events = propose_start(
        &log,
        &graph,
        &start("c-login", "login.md", &login, ClaimPolicy::Wait, 0, "l", 1),
    )
    .unwrap();
    let first = events[0].clone();
    log.append(first.clone()).unwrap();
    let before = log.clone();
    let err = log.append(first.clone()).unwrap_err();
    assert!(matches!(err, LogError::DuplicateId { .. }));
    assert_eq!(log, before);

    let mut same_seq = first.clone();
    same_seq.id = "other".into();
    let err = log.append(same_seq).unwrap_err();
    assert!(matches!(
        err,
        LogError::OutOfOrder {
            seq: 1,
            last: 1,
            ..
        }
    ));
    assert_eq!(log, before);
}

#[test]
fn code_log_malformed_line_is_reported_with_its_number() {
    let err = CodeLog::from_jsonl("\n{not json}\n").unwrap_err();
    assert!(err.starts_with("line 2"), "{err}");
}

#[test]
fn replay_rejects_a_second_claim_on_a_held_path_and_keeps_the_first_owner() {
    let raw = r#"{"id":"a","seq":1,"ts_ms":1,"org_id":"amaris","project_id":"jarvis","card_id":"c-a","kind":{"type":"files_claimed","paths":["src/auth/login.rs"],"modules":[]}}
{"id":"b","seq":1,"ts_ms":2,"org_id":"amaris","project_id":"jarvis","card_id":"c-b","kind":{"type":"files_claimed","paths":["src/auth/login.rs"],"modules":[]}}
"#;
    let projection = CodeLog::from_jsonl(raw).unwrap().replay();
    assert_eq!(projection.holders("src/auth/login.rs"), vec!["c-a"]);
    assert!(matches!(
        projection.rejected.as_slice(),
        [(_, ProjectRejection::ClaimHeld { .. })]
    ));
    assert!(!projection.cards.contains_key("c-b"));
}
