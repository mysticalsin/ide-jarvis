//! Replay a Jarvis event log into the board, the factory canvas, and merge intel.
//!
//! `jarvisd` does not store lanes. A restart reads each card in ascending card
//! id and applies that card's events in ascending `seq`. This crate uses that
//! same order for a JSONL file or for `events.sqlite`. Two replays of one log
//! print the same bytes. The command only reads.

#![forbid(unsafe_code)]

mod fold_render;
mod load;
mod project;

use std::path::PathBuf;

pub use fold_render::{render_board, render_canvas, render_canvas_json, render_json};
pub use load::load_events;
pub use project::{project_events, CardProjection, ProjectProjection, ReplayDocument};

const USAGE: &str = "usage: jarvisctl <board|canvas|replay> <events.jsonl|events.sqlite> [--project <id>] [--now <ms>] [--json]\n";

#[derive(Debug)]
pub enum ReplayError {
    Read { path: String, detail: String },
    Parse(String),
    Store(String),
    NotAnEventLog(String),
    DuplicateSeq { card_id: String, seq: u64 },
    DuplicateId(String),
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReplayError::Read { path, detail } => write!(f, "cannot read {path}: {detail}"),
            ReplayError::Parse(detail) => write!(f, "bad event log: {detail}"),
            ReplayError::Store(detail) => write!(f, "bad event log: {detail}"),
            ReplayError::NotAnEventLog(path) => write!(f, "not a jarvis event log: {path}"),
            ReplayError::DuplicateSeq { card_id, seq } => {
                write!(f, "duplicate event for card_id {card_id} seq {seq}")
            }
            ReplayError::DuplicateId(id) => write!(f, "duplicate event id {id}"),
        }
    }
}

impl std::error::Error for ReplayError {}

#[derive(Debug)]
pub enum RunError {
    Usage(String),
    Failed(ReplayError),
}

#[derive(Clone, Copy)]
enum Command {
    Board,
    Canvas,
    Replay,
}

struct Opts {
    command: Command,
    path: PathBuf,
    project: Option<String>,
    now_ms: Option<i64>,
    json: bool,
}

/// Run the CLI. `args` is everything after the program name.
pub fn run<I, S>(args: I) -> Result<String, RunError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_owned())
        .collect();
    let opts = parse(&args).map_err(RunError::Usage)?;
    let events = load_events(&opts.path).map_err(RunError::Failed)?;
    let now_ms = opts.now_ms.unwrap_or_else(|| default_now(&events));
    let doc = project_events(&events, now_ms, opts.project.as_deref()).map_err(RunError::Failed)?;
    let text = match opts.command {
        Command::Board if opts.json => render_json(&doc),
        Command::Board => render_board(&doc),
        Command::Canvas if opts.json => render_canvas_json(&doc),
        Command::Canvas => render_canvas(&doc),
        Command::Replay => render_json(&doc),
    };
    Ok(text)
}

fn default_now(events: &[jarvis_events::Envelope]) -> i64 {
    events.iter().map(|event| event.ts_ms).max().unwrap_or(0)
}

fn parse(args: &[String]) -> Result<Opts, String> {
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Err(USAGE.to_owned());
    }
    let command = match args[0].as_str() {
        "board" => Command::Board,
        "canvas" => Command::Canvas,
        "replay" => Command::Replay,
        _ => return Err(USAGE.to_owned()),
    };
    let mut path = None;
    let mut project = None;
    let mut now_ms = None;
    let mut json = false;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => json = true,
            "--now" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    return Err(format!("bad --now\n{USAGE}"));
                };
                let Ok(parsed) = value.parse::<i64>() else {
                    return Err(format!("bad --now: {value}\n{USAGE}"));
                };
                now_ms = Some(parsed);
            }
            "--project" => {
                index += 1;
                let Some(value) = args.get(index).filter(|value| !value.starts_with('-')) else {
                    return Err(format!("bad --project\n{USAGE}"));
                };
                project = Some(value.clone());
            }
            other if other.starts_with('-') => return Err(USAGE.to_owned()),
            other => {
                if path.is_some() {
                    return Err(USAGE.to_owned());
                }
                path = Some(PathBuf::from(other));
            }
        }
        index += 1;
    }
    let Some(path) = path else {
        return Err(USAGE.to_owned());
    };
    Ok(Opts {
        command,
        path,
        project,
        now_ms,
        json,
    })
}
