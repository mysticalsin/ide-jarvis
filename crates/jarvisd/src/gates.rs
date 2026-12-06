//! Run a repo's `gates.json` after `agent_finished`.
//!
//! The file is the software factory's shape: a `commands` array of `{id, argv,
//! advisory, install}`. Jarvis runs each argv in the card's worktree. It does
//! not rewrite the factory's gate policy. Other keys (`builtin`, `policy`,
//! `fix`, `serial`) are ignored.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use jarvis_board::NO_GATES_CONFIGURED;
use jarvis_events::EventKind;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct GatesFile {
    #[serde(default)]
    commands: Vec<GateCommand>,
}

#[derive(Debug, Deserialize)]
struct GateCommand {
    id: String,
    argv: Vec<String>,
    #[serde(default)]
    advisory: bool,
    #[serde(default)]
    install: Option<String>,
}

/// Run `worktree/gates.json` when `worktree` is a git checkout.
///
/// A path that is not a checkout yields no events, so a provider line that
/// names a placeholder directory does not invent a gate run. A checkout with
/// no `gates.json` yields one `blocked` event whose reason is
/// [`NO_GATES_CONFIGURED`]; the board shows that text and stays In review.
pub fn run(worktree: &Path, data_dir: &Path, card_id: &str) -> Result<Vec<EventKind>, String> {
    if !is_checkout(worktree) {
        return Ok(Vec::new());
    }
    let gates_path = worktree.join("gates.json");
    if !gates_path.is_file() {
        return Ok(vec![EventKind::Blocked {
            reason: NO_GATES_CONFIGURED.to_owned(),
        }]);
    }
    let text = fs::read_to_string(&gates_path).map_err(|err| err.to_string())?;
    let file: GatesFile = match serde_json::from_str(&text) {
        Ok(file) => file,
        Err(err) => {
            return Ok(vec![EventKind::GateResult {
                gate: "gates.json".into(),
                passed: false,
                evidence: format!("gates.json: {err}"),
                advisory: false,
            }]);
        }
    };
    let evidence_dir = data_dir.join("evidence").join(safe_id(card_id));
    fs::create_dir_all(&evidence_dir).map_err(|err| err.to_string())?;
    let mut events = Vec::with_capacity(file.commands.len());
    for command in file.commands {
        events.push(run_command(&command, worktree, &evidence_dir));
    }
    Ok(events)
}

fn is_checkout(path: &Path) -> bool {
    path.is_dir() && path.join(".git").exists()
}

fn run_command(command: &GateCommand, cwd: &Path, evidence_dir: &Path) -> EventKind {
    let Some(argv0) = command.argv.first() else {
        return missing(command, "");
    };
    let program = program_path(argv0, cwd);
    match Command::new(&program)
        .args(&command.argv[1..])
        .current_dir(cwd)
        .output()
    {
        Err(err) if err.kind() == ErrorKind::NotFound => missing(command, argv0),
        Err(err) => EventKind::GateResult {
            gate: command.id.clone(),
            passed: false,
            evidence: format!("{err}"),
            advisory: command.advisory,
        },
        Ok(output) => {
            let exit = output
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "signal".to_owned());
            let path = evidence_dir.join(format!("{}.log", safe_id(&command.id)));
            let mut body = format!("exit: {exit}\n--- stdout ---\n").into_bytes();
            body.extend_from_slice(&output.stdout);
            if !output.stdout.ends_with(b"\n") {
                body.push(b'\n');
            }
            body.extend_from_slice(b"--- stderr ---\n");
            body.extend_from_slice(&output.stderr);
            if !output.stderr.ends_with(b"\n") {
                body.push(b'\n');
            }
            if let Err(err) = fs::write(&path, &body) {
                return EventKind::GateResult {
                    gate: command.id.clone(),
                    passed: false,
                    evidence: format!("evidence {}: {err}", path.display()),
                    advisory: command.advisory,
                };
            }
            EventKind::GateResult {
                gate: command.id.clone(),
                passed: output.status.success(),
                evidence: path.display().to_string(),
                advisory: command.advisory,
            }
        }
    }
}

fn missing(command: &GateCommand, argv0: &str) -> EventKind {
    let mut evidence = format!("command not found: {argv0}");
    if let Some(hint) = command.install.as_deref().filter(|hint| !hint.is_empty()) {
        evidence.push('\n');
        evidence.push_str(hint);
    }
    EventKind::GateResult {
        gate: command.id.clone(),
        passed: false,
        evidence,
        advisory: command.advisory,
    }
}

fn program_path(argv0: &str, cwd: &Path) -> PathBuf {
    let path = Path::new(argv0);
    if path.is_relative() && argv0.contains('/') {
        cwd.join(path)
    } else {
        PathBuf::from(argv0)
    }
}

fn safe_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("gate");
    }
    out
}
