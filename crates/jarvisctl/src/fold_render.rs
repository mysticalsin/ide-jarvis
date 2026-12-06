//! Text and JSON for one replay. JSON uses struct order and sorted maps.

use jarvis_board::Lane;
use serde::Serialize;

use crate::project::{CardProjection, ProjectProjection, ReplayDocument};

pub fn render_json(doc: &ReplayDocument) -> String {
    pretty(doc)
}

pub fn render_canvas_json(doc: &ReplayDocument) -> String {
    let projects: Vec<serde_json::Value> = doc
        .projects
        .iter()
        .map(|project| {
            serde_json::json!({
                "project_id": project.project_id,
                "canvas": project.canvas,
            })
        })
        .collect();
    let value = serde_json::json!({
        "source": doc.source,
        "order": doc.order,
        "now_ms": doc.now_ms,
        "projects": projects,
    });
    pretty(&value)
}

pub fn render_board(doc: &ReplayDocument) -> String {
    if doc.projects.is_empty() {
        return empty_log(doc);
    }
    let mut out = String::new();
    let several = doc.projects.len() > 1;
    for (index, project) in doc.projects.iter().enumerate() {
        if several {
            if index > 0 {
                out.push('\n');
            }
            writeln(&mut out, format_args!("Project {}", project.project_id));
        }
        write_board(&mut out, project);
    }
    out
}

pub fn render_canvas(doc: &ReplayDocument) -> String {
    if doc.projects.is_empty() {
        return empty_log(doc);
    }
    let mut out = String::new();
    let several = doc.projects.len() > 1;
    for (index, project) in doc.projects.iter().enumerate() {
        if several {
            if index > 0 {
                out.push('\n');
            }
            writeln(&mut out, format_args!("Project {}", project.project_id));
        }
        for stage in &project.canvas.stages {
            writeln(
                &mut out,
                format_args!(
                    "{} ({}) {} {}",
                    stage.label,
                    snake(&stage.id),
                    snake(&stage.state),
                    fmt_ms(stage.elapsed_ms)
                ),
            );
            for card in &stage.cards {
                writeln(
                    &mut out,
                    format_args!(
                        "  {} {} {}",
                        card.id,
                        snake(&card.state),
                        fmt_ms(card.elapsed_ms)
                    ),
                );
            }
        }
        writeln(&mut out, format_args!("source: {}", project.canvas.source));
        writeln(&mut out, format_args!("order: {}", doc.order));
    }
    out
}

fn write_board(out: &mut String, project: &ProjectProjection) {
    for lane in &project.lanes {
        writeln(out, format_args!("{} ({})", lane.label, lane.cards.len()));
        for card in &lane.cards {
            writeln(out, format_args!("{}", card_line(lane.lane, card)));
        }
    }
    writeln(out, format_args!("\nMerge intelligence"));
    for (id, intel) in &project.merge_intel {
        writeln(
            out,
            format_args!("{}", jarvis_board::format_intel_line(id, intel)),
        );
    }
    if !project.rejected.is_empty() {
        writeln(
            out,
            format_args!("\nRejected events ({}):", project.rejected.len()),
        );
        for rejected in &project.rejected {
            writeln(
                out,
                format_args!("  {}: {:?}", rejected.event_id, rejected.reason),
            );
        }
    }
}

fn card_line(lane: Lane, card: &CardProjection) -> String {
    let mut line = format!(
        "  {:<14} {:<10}",
        card.id,
        card.agent_id.as_deref().unwrap_or("-")
    );
    line.push_str(&format!(" in lane {}", fmt_ms(card.in_lane_ms)));
    if let Some(reason) = &card.needs_input {
        line.push_str(&format!(" | waiting on you: {reason}"));
    }
    if let Some(reason) = &card.blocked {
        line.push_str(&format!(" | BLOCKED: {reason}"));
    }
    if card.gate_failures > 0 {
        line.push_str(&format!(" | gate failures {}", card.gate_failures));
    }
    if let Some(note) = &card.gates_note {
        line.push_str(&format!(" | {note}"));
    }
    match &card.eta {
        Some(eta) => line.push_str(&format!(
            " | ETA p50 {} p80 {} (n={})",
            fmt_ms(eta.p50_ms),
            fmt_ms(eta.p80_ms),
            eta.samples
        )),
        None if matches!(lane, Lane::Working | Lane::Review | Lane::Qa) => {
            line.push_str(" | ETA: not enough history");
        }
        None => {}
    }
    line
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

fn empty_log(doc: &ReplayDocument) -> String {
    format!(
        "source: {}\norder: {}\n(no events)\n",
        doc.source, doc.order
    )
}

fn pretty(value: &impl Serialize) -> String {
    let mut body = serde_json::to_string_pretty(value).expect("projection serialises");
    body.push('\n');
    body
}

fn snake(value: &impl Serialize) -> String {
    match serde_json::to_value(value).expect("label serialises") {
        serde_json::Value::String(text) => text,
        other => other.to_string(),
    }
}

fn writeln(out: &mut String, args: std::fmt::Arguments<'_>) {
    use std::fmt::Write;
    let _ = out.write_fmt(args);
    out.push('\n');
}
