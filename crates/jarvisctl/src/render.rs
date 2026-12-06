//! Text and JSON projections of an event log.
//!
//! `board` text is the lane projection operators compare line by line.
//! `replay` prints one line per event and then that same board.

use std::fs;
use std::path::Path;

use jarvis_board::{Board, Estimator, Lane, Rejection};
use jarvis_events::{Envelope, EventKind};
use serde::Serialize;

use crate::cli::{Action, Run};

/// Load a log and render the requested projection.
pub fn run(invocation: &Run) -> Result<String, String> {
    let raw = fs::read_to_string(Path::new(&invocation.log_path))
        .map_err(|err| format!("cannot read {}: {err}", invocation.log_path))?;
    let events = jarvis_events::parse_jsonl(&raw).map_err(|err| format!("bad event log: {err}"))?;
    let now = invocation
        .now_ms
        .unwrap_or_else(|| events.iter().map(|event| event.ts_ms).max().unwrap_or(0));
    let (board, steps) = project(&events);
    let text = match invocation.action {
        Action::Board if invocation.json => json_board(&board),
        Action::Board => render_board(&board, now),
        Action::Replay if invocation.json => json_replay(&board, &steps),
        Action::Replay => render_replay(events.len(), &steps, &board, now),
    };
    Ok(text)
}

struct Step {
    id: String,
    seq: u64,
    ts_ms: i64,
    card_id: String,
    kind: String,
    accepted: bool,
    lane: Option<Lane>,
    reason: Option<Rejection>,
}

/// Apply every event in file order. Rejections stay on the board for audit.
fn project(events: &[Envelope]) -> (Board, Vec<Step>) {
    let mut board = Board::default();
    let mut steps = Vec::with_capacity(events.len());
    for event in events {
        let kind = kind_name(&event.kind);
        let base = Step {
            id: event.id.clone(),
            seq: event.seq,
            ts_ms: event.ts_ms,
            card_id: event.corr.card_id.clone(),
            kind,
            accepted: false,
            lane: None,
            reason: None,
        };
        match board.apply(event) {
            Ok(()) => {
                let lane = board.cards.get(&event.corr.card_id).map(|card| card.lane);
                steps.push(Step {
                    accepted: true,
                    lane,
                    ..base
                });
            }
            Err(reason) => {
                let lane = board.cards.get(&event.corr.card_id).map(|card| card.lane);
                board.rejected.push((event.id.clone(), reason.clone()));
                steps.push(Step {
                    accepted: false,
                    lane,
                    reason: Some(reason),
                    ..base
                });
            }
        }
    }
    (board, steps)
}

fn kind_name(kind: &EventKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .as_ref()
        .and_then(|value| value.get("type"))
        .and_then(|kind| kind.as_str())
        .unwrap_or("unknown")
        .to_owned()
}

fn render_replay(count: usize, steps: &[Step], board: &Board, now: i64) -> String {
    let mut out = String::new();
    push_line(&mut out, &format!("replay {count} events"));
    out.push('\n');
    for step in steps {
        push_line(&mut out, &format_step(step));
    }
    if !steps.is_empty() {
        out.push('\n');
    }
    out.push_str(&render_board(board, now));
    out
}

fn format_step(step: &Step) -> String {
    let mut line = format!(
        "{} seq {} ts {} card {} {}",
        step.id, step.seq, step.ts_ms, step.card_id, step.kind
    );
    if step.accepted {
        line.push_str(" accepted");
    } else {
        let reason = step
            .reason
            .as_ref()
            .map(|reason| format!("{reason:?}"))
            .unwrap_or_else(|| "rejected".to_owned());
        line.push_str(&format!(" rejected {reason}"));
    }
    if let Some(lane) = step.lane {
        line.push_str(&format!(" lane {}", lane.label()));
    }
    line
}

fn json_board(board: &Board) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(board).expect("board serialises")
    )
}

fn json_replay(board: &Board, steps: &[Step]) -> String {
    let steps: Vec<StepJson<'_>> = steps.iter().map(StepJson::from).collect();
    let doc = ReplayJson {
        events: steps.len(),
        steps,
        board,
    };
    format!(
        "{}\n",
        serde_json::to_string_pretty(&doc).expect("replay serialises")
    )
}

#[derive(Serialize)]
struct ReplayJson<'a> {
    events: usize,
    steps: Vec<StepJson<'a>>,
    board: &'a Board,
}

#[derive(Serialize)]
struct StepJson<'a> {
    id: &'a str,
    seq: u64,
    ts_ms: i64,
    card_id: &'a str,
    kind: &'a str,
    result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    lane: Option<Lane>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a Rejection>,
}

impl<'a> From<&'a Step> for StepJson<'a> {
    fn from(step: &'a Step) -> Self {
        StepJson {
            id: &step.id,
            seq: step.seq,
            ts_ms: step.ts_ms,
            card_id: &step.card_id,
            kind: &step.kind,
            result: if step.accepted {
                "accepted"
            } else {
                "rejected"
            },
            lane: step.lane,
            reason: step.reason.as_ref(),
        }
    }
}

/// Lane text. Kept line-compatible with the scaffold sample projection.
fn render_board(board: &Board, now: i64) -> String {
    let est = Estimator::from_board(board);
    let lanes = board.lanes(now);
    let mut out = String::new();
    for lane in Lane::ALL {
        let cards = lanes.get(&lane).cloned().unwrap_or_default();
        push_line(&mut out, &format!("{} ({})", lane.label(), cards.len()));
        for card in cards {
            let mut line = format!(
                "  {:<14} {:<10}",
                card.id,
                card.agent_id.as_deref().unwrap_or("-")
            );
            line += &format!(" in lane {}", fmt_ms(card.in_lane_ms(now)));
            if let Some(reason) = &card.needs_input {
                line += &format!(" | waiting on you: {reason}");
            }
            if let Some(reason) = &card.blocked {
                line += &format!(" | BLOCKED: {reason}");
            }
            if card.gate_failures > 0 {
                line += &format!(" | gate failures {}", card.gate_failures);
            }
            if let Some(note) = &card.gates_note {
                line += &format!(" | {note}");
            }
            match est.eta(card) {
                Some(eta) => {
                    line += &format!(
                        " | ETA p50 {} p80 {} (n={})",
                        fmt_ms(eta.p50_ms),
                        fmt_ms(eta.p80_ms),
                        eta.samples
                    );
                }
                None if matches!(card.lane, Lane::Working | Lane::Review | Lane::Qa) => {
                    line += " | ETA: not enough history";
                }
                None => {}
            }
            push_line(&mut out, &line);
        }
    }
    let archived = board.archive();
    if !archived.is_empty() {
        push_line(&mut out, &format!("Archive ({})", archived.len()));
        for card in archived {
            push_line(
                &mut out,
                &format!(
                    "  {:<14} {:<10} lane {} | {}",
                    card.id,
                    card.agent_id.as_deref().unwrap_or("-"),
                    card.lane.label(),
                    card.archive_reason.as_deref().unwrap_or("")
                ),
            );
        }
    }
    push_line(&mut out, "\nMerge intelligence");
    for (id, intel) in board.intel() {
        if board.cards.get(&id).is_some_and(|card| card.archived) {
            continue;
        }
        push_line(&mut out, &jarvis_board::format_intel_line(&id, &intel));
    }
    if !board.rejected.is_empty() {
        push_line(
            &mut out,
            &format!("\nRejected events ({}):", board.rejected.len()),
        );
        for (id, why) in &board.rejected {
            push_line(&mut out, &format!("  {id}: {why:?}"));
        }
    }
    out
}

fn push_line(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

fn fmt_ms(ms: i64) -> String {
    let seconds = ms / 1000;
    if seconds < 90 {
        format!("{seconds}s")
    } else if seconds < 5400 {
        format!("{}m", seconds / 60)
    } else {
        format!("{:.1}h", seconds as f64 / 3600.0)
    }
}
