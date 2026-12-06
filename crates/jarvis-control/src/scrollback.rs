//! Searchable scrollback kept on disk.
//!
//! Lines older than the room's retention are removed on the next retain or
//! search. The default retention is seven days. Search is a case-insensitive
//! substring match and returns at most [`SEARCH_CAP`] lines.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::ControlError;

/// Lines returned from one search. Older matches stay counted in `matched`.
pub const SEARCH_CAP: usize = 500;

/// Seven days, in seconds. This is the Control Room default.
pub const DEFAULT_RETENTION_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredLine {
    session_id: String,
    ts_ms: i64,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    pub ts_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchPage {
    pub retention_secs: u64,
    pub matched: usize,
    pub truncated: bool,
    pub lines: Vec<SearchHit>,
}

pub(crate) struct Scrollback {
    path: PathBuf,
    lines: Vec<StoredLine>,
}

impl Scrollback {
    pub(crate) fn open(path: PathBuf) -> Result<Self, ControlError> {
        let lines = load_lines(&path)?;
        Ok(Self { path, lines })
    }

    pub(crate) fn retain(
        &mut self,
        session_id: &str,
        text: &str,
        ts_ms: i64,
        now_ms: i64,
        retention: Duration,
    ) -> Result<(), ControlError> {
        if text.is_empty() || text.len() > 8192 || text.chars().any(char::is_control) {
            return Err(ControlError::invalid(
                "scrollback line must be 1-8192 characters without control characters",
            ));
        }
        self.purge(now_ms, retention)?;
        if !fresh(ts_ms, now_ms, retention) {
            return Ok(());
        }
        let line = StoredLine {
            session_id: session_id.to_owned(),
            ts_ms,
            text: text.to_owned(),
        };
        append_line(&self.path, &line)?;
        self.lines.push(line);
        Ok(())
    }

    pub(crate) fn search(
        &mut self,
        session_id: &str,
        query: &str,
        now_ms: i64,
        retention: Duration,
    ) -> Result<SearchPage, ControlError> {
        self.purge(now_ms, retention)?;
        let needle = query.to_lowercase();
        let matched: Vec<&StoredLine> = self
            .lines
            .iter()
            .filter(|line| line.session_id == session_id)
            .filter(|line| needle.is_empty() || line.text.to_lowercase().contains(&needle))
            .collect();
        let truncated = matched.len() > SEARCH_CAP;
        let lines = matched
            .iter()
            .take(SEARCH_CAP)
            .map(|line| SearchHit {
                ts_ms: line.ts_ms,
                text: line.text.clone(),
            })
            .collect();
        Ok(SearchPage {
            retention_secs: retention.as_secs(),
            matched: matched.len(),
            truncated,
            lines,
        })
    }

    fn purge(&mut self, now_ms: i64, retention: Duration) -> Result<(), ControlError> {
        let before = self.lines.len();
        self.lines
            .retain(|line| fresh(line.ts_ms, now_ms, retention));
        if self.lines.len() != before {
            rewrite_lines(&self.path, &self.lines)?;
        }
        Ok(())
    }
}

fn fresh(ts_ms: i64, now_ms: i64, retention: Duration) -> bool {
    let window = i64::try_from(retention.as_millis()).unwrap_or(i64::MAX);
    now_ms.saturating_sub(ts_ms) <= window
}

fn load_lines(path: &Path) -> Result<Vec<StoredLine>, ControlError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path).map_err(|err| ControlError::io(path, err))?;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parsed = serde_json::from_str(line).map_err(|err| {
            ControlError::invalid(format!("scrollback.jsonl line {}: {err}", index + 1))
        })?;
        lines.push(parsed);
    }
    Ok(lines)
}

fn append_line(path: &Path, line: &StoredLine) -> Result<(), ControlError> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|err| ControlError::io(path, err))?;
    let encoded = serde_json::to_string(line)
        .map_err(|err| ControlError::invalid(format!("scrollback line: {err}")))?;
    writeln!(file, "{encoded}").map_err(|err| ControlError::io(path, err))?;
    Ok(())
}

fn rewrite_lines(path: &Path, lines: &[StoredLine]) -> Result<(), ControlError> {
    let mut body = String::new();
    for line in lines {
        let encoded = serde_json::to_string(line)
            .map_err(|err| ControlError::invalid(format!("scrollback line: {err}")))?;
        body.push_str(&encoded);
        body.push('\n');
    }
    crate::write_atomic(path, body.as_bytes())
}
