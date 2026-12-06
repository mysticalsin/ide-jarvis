//! `jarvisctl board <events.jsonl> [--now <ms>] [--json]`
//! Replays an event log and prints the board. Same projection the UI uses.

use jarvis_board::{Board, Estimator, Lane};
use std::{env, fs, process::ExitCode};

fn fmt_ms(ms: i64) -> String {
    let s = ms / 1000;
    if s < 90 {
        format!("{s}s")
    } else if s < 5400 {
        format!("{}m", s / 60)
    } else {
        format!("{:.1}h", s as f64 / 3600.0)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 || args[1] != "board" {
        eprintln!("usage: jarvisctl board <events.jsonl> [--now <ms>] [--json]");
        return ExitCode::from(2);
    }
    let raw = match fs::read_to_string(&args[2]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {}: {e}", args[2]);
            return ExitCode::from(1);
        }
    };
    let events = match jarvis_events::parse_jsonl(&raw) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("bad event log: {e}");
            return ExitCode::from(1);
        }
    };
    let now = args
        .iter()
        .position(|a| a == "--now")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| events.iter().map(|e| e.ts_ms).max().unwrap_or(0));
    let mut board = Board::default();
    board.apply_all(&events);
    if args.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&board).expect("board serialises")
        );
        return ExitCode::SUCCESS;
    }
    let est = Estimator::from_board(&board);
    let lanes = board.lanes(now);
    for lane in Lane::ALL {
        let cards = lanes.get(&lane).cloned().unwrap_or_default();
        println!("{} ({})", lane.label(), cards.len());
        for c in cards {
            let mut line = format!(
                "  {:<14} {:<10}",
                c.id,
                c.agent_id.as_deref().unwrap_or("-")
            );
            line += &format!(" in lane {}", fmt_ms(c.in_lane_ms(now)));
            if let Some(r) = &c.needs_input {
                line += &format!(" | waiting on you: {r}");
            }
            if let Some(r) = &c.blocked {
                line += &format!(" | BLOCKED: {r}");
            }
            if c.gate_failures > 0 {
                line += &format!(" | gate failures {}", c.gate_failures);
            }
            if let Some(note) = &c.gates_note {
                line += &format!(" | {note}");
            }
            match est.eta(c) {
                Some(e) => {
                    line += &format!(
                        " | ETA p50 {} p80 {} (n={})",
                        fmt_ms(e.p50_ms),
                        fmt_ms(e.p80_ms),
                        e.samples
                    )
                }
                None if matches!(c.lane, Lane::Working | Lane::Review | Lane::Qa) => {
                    line += " | ETA: not enough history"
                }
                None => {}
            }
            println!("{line}");
        }
    }
    println!("\nMerge intelligence");
    for (id, intel) in board.intel() {
        println!("{}", jarvis_board::format_intel_line(&id, &intel));
    }
    if !board.rejected.is_empty() {
        println!("\nRejected events ({}):", board.rejected.len());
        for (id, why) in &board.rejected {
            println!("  {id}: {why:?}");
        }
    }
    ExitCode::SUCCESS
}
