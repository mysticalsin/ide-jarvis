//! FR-13.3 acceptance. Each test names the criterion it checks.
//!
//! Figures in these tests are the lines the test stored. The fold does not
//! invent a token count or a price. `measured` stays false and every label is MOCK.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_cost::{project, scope_names, CostError, CostHud, Ledger, UsageLine, HUD_NOTE, LABEL};

fn temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "jarvis-cost-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&path).expect("temp dir");
    path
}

fn line(
    call_id: &str,
    card_id: &str,
    agent_id: &str,
    day: &str,
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
) -> UsageLine {
    UsageLine {
        label: LABEL.to_owned(),
        call_id: call_id.to_owned(),
        card_id: card_id.to_owned(),
        agent_id: agent_id.to_owned(),
        project_id: "jarvis".to_owned(),
        org_id: "amaris".to_owned(),
        day: day.to_owned(),
        input_tokens,
        output_tokens,
        cost_micros,
    }
}

/// An empty ledger is labeled MOCK, unmeasured, and has no figures for any scope.
#[test]
fn fr_13_3_empty_ledger_is_mock_and_unmeasured() {
    let dir = temp_dir("empty");
    let ledger = Ledger::open(&dir, "jarvis").unwrap();
    let lines = ledger.read().unwrap();
    assert!(lines.is_empty());
    let hud = project("jarvis", &lines).unwrap();
    assert_eq!(hud.label, LABEL);
    assert!(!hud.measured);
    assert!(hud.note.contains(LABEL));
    assert_eq!(hud.note, HUD_NOTE);
    assert_eq!(scope_names(), &["call", "card", "agent", "project", "day"]);
    assert!(hud.scopes.call.is_empty());
    assert!(hud.scopes.card.is_empty());
    assert!(hud.scopes.agent.is_empty());
    assert!(hud.scopes.project.is_empty());
    assert!(hud.scopes.day.is_empty());
    let encoded = serde_json::to_string(&hud).unwrap();
    assert!(encoded.contains("\"measured\":false"));
    assert!(!encoded.contains("\"measured\":true"));
}

/// Stored lines sum per call, card, agent, project, and day. Replay matches.
#[test]
fn fr_13_3_sums_tokens_and_cost_per_call_card_agent_project_and_day() {
    let dir = temp_dir("sum");
    let ledger = Ledger::open(&dir, "jarvis").unwrap();
    ledger
        .append(&line("call-a", "pty-pool", "devon", "2026-12-06", 3, 1, 7))
        .unwrap();
    ledger
        .append(&line("call-b", "pty-pool", "vera", "2026-12-06", 5, 2, 11))
        .unwrap();
    ledger
        .append(&line("call-c", "auth-fix", "devon", "2026-12-05", 8, 1, 4))
        .unwrap();

    let lines = ledger.read().unwrap();
    let hud = project("jarvis", &lines).unwrap();
    let again = project("jarvis", &ledger.read().unwrap()).unwrap();
    assert_eq!(hud, again);
    assert_eq!(
        serde_json::to_string(&hud).unwrap(),
        serde_json::to_string(&again).unwrap()
    );
    assert!(!hud.measured);
    assert_eq!(hud.label, LABEL);

    assert_eq!(hud.scopes.call.len(), 3);
    assert_eq!(hud.scopes.call[0].key, "call-a");
    assert_eq!(hud.scopes.call[0].input_tokens, 3);
    assert_eq!(hud.scopes.call[0].output_tokens, 1);
    assert_eq!(hud.scopes.call[0].cost_micros, 7);
    assert_eq!(hud.scopes.call[0].calls, 1);
    assert_eq!(hud.scopes.call[0].label, LABEL);

    let card = hud
        .scopes
        .card
        .iter()
        .find(|row| row.key == "pty-pool")
        .unwrap();
    assert_eq!(card.calls, 2);
    assert_eq!(card.input_tokens, 8);
    assert_eq!(card.output_tokens, 3);
    assert_eq!(card.cost_micros, 18);
    assert_eq!(card.label, LABEL);

    let devon = hud
        .scopes
        .agent
        .iter()
        .find(|row| row.key == "devon")
        .unwrap();
    assert_eq!(devon.calls, 2);
    assert_eq!(devon.input_tokens, 11);
    assert_eq!(devon.output_tokens, 2);
    assert_eq!(devon.cost_micros, 11);

    assert_eq!(hud.scopes.project.len(), 1);
    assert_eq!(hud.scopes.project[0].key, "jarvis");
    assert_eq!(hud.scopes.project[0].calls, 3);
    assert_eq!(hud.scopes.project[0].input_tokens, 16);
    assert_eq!(hud.scopes.project[0].output_tokens, 4);
    assert_eq!(hud.scopes.project[0].cost_micros, 22);
    assert_eq!(hud.scopes.project[0].label, LABEL);

    let today = hud
        .scopes
        .day
        .iter()
        .find(|row| row.key == "2026-12-06")
        .unwrap();
    assert_eq!(today.calls, 2);
    assert_eq!(today.cost_micros, 18);
    let yesterday = hud
        .scopes
        .day
        .iter()
        .find(|row| row.key == "2026-12-05")
        .unwrap();
    assert_eq!(yesterday.calls, 1);
    assert_eq!(yesterday.input_tokens, 8);
}

/// A line that is not labeled MOCK is not stored and is not projected.
#[test]
fn fr_13_3_refuses_a_line_that_is_not_labeled_mock() {
    let dir = temp_dir("label");
    let ledger = Ledger::open(&dir, "jarvis").unwrap();
    let mut live = line("call-live", "pty-pool", "devon", "2026-12-06", 100, 50, 999);
    live.label = "live".to_owned();
    let err = ledger.append(&live).unwrap_err();
    assert_eq!(
        err,
        CostError::Label {
            found: "live".to_owned()
        }
    );
    assert!(!ledger.path().exists());
    let hud = project("jarvis", &[]).unwrap();
    assert!(hud.scopes.project.is_empty());

    fs::create_dir_all(ledger.path().parent().unwrap()).unwrap();
    fs::write(
        ledger.path(),
        "{\"label\":\"live\",\"call_id\":\"call-live\",\"card_id\":\"pty-pool\",\"agent_id\":\"devon\",\"project_id\":\"jarvis\",\"org_id\":\"amaris\",\"day\":\"2026-12-06\",\"input_tokens\":100,\"output_tokens\":50,\"cost_micros\":999}\n",
    )
    .unwrap();
    let err = ledger.read().unwrap_err();
    let CostError::Line { number, reason } = err else {
        panic!("expected a line error");
    };
    assert_eq!(number, 1);
    assert!(reason.contains(LABEL), "{reason}");
}

/// The same call id is not added twice, so a replay cannot double a figure.
#[test]
fn fr_13_3_refuses_a_duplicate_call() {
    let dir = temp_dir("dup");
    let ledger = Ledger::open(&dir, "jarvis").unwrap();
    let first = line("call-a", "pty-pool", "devon", "2026-12-06", 3, 1, 7);
    ledger.append(&first).unwrap();
    let err = ledger.append(&first).unwrap_err();
    assert_eq!(
        err,
        CostError::DuplicateCall {
            call_id: "call-a".to_owned()
        }
    );
    let hud = project("jarvis", &ledger.read().unwrap()).unwrap();
    assert_eq!(hud.scopes.call.len(), 1);
    assert_eq!(hud.scopes.project[0].cost_micros, 7);
}

/// A line for another project is refused, and a mixed org is refused.
#[test]
fn fr_13_3_refuses_a_foreign_project_or_org() {
    let dir = temp_dir("scope");
    let ledger = Ledger::open(&dir, "jarvis").unwrap();
    let mut other = line("call-a", "pty-pool", "devon", "2026-12-06", 1, 1, 1);
    other.project_id = "other".to_owned();
    let err = ledger.append(&other).unwrap_err();
    assert!(matches!(err, CostError::Project { .. }), "{err}");

    ledger
        .append(&line("call-a", "pty-pool", "devon", "2026-12-06", 1, 1, 1))
        .unwrap();
    let mut other_org = line("call-b", "pty-pool", "devon", "2026-12-06", 1, 1, 1);
    other_org.org_id = "other-org".to_owned();
    let err = ledger.append(&other_org).unwrap_err();
    assert!(matches!(err, CostError::Org { .. }), "{err}");
    assert_eq!(ledger.read().unwrap().len(), 1);
}

/// The HUD document from a projection round-trips and stays unmeasured.
#[test]
fn fr_13_3_hud_document_stays_mock_after_round_trip() {
    let hud = project(
        "jarvis",
        &[line("call-a", "pty-pool", "devon", "2026-12-06", 2, 2, 2)],
    )
    .unwrap();
    let encoded = serde_json::to_string(&hud).unwrap();
    let parsed: CostHud = serde_json::from_str(&encoded).unwrap();
    assert_eq!(parsed, hud);
    assert_eq!(parsed.label, LABEL);
    assert!(!parsed.measured);
}
