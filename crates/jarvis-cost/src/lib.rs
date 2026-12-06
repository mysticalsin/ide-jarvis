//! Cost and token projection for the HUD (FR-13.3).
//!
//! The event contract does not carry tokens or a price. This crate keeps a
//! separate append-only usage ledger. Every line and the HUD document are
//! labeled [`LABEL`]. [`CostHud::measured`] stays false: nothing here is a
//! provider bill. An empty ledger has empty scopes, which the screen shows as
//! "not measured". Amounts appear only as the sum of lines the caller stored.
//!
//! Adapters do not write this ledger. A later gateway maps provider usage
//! through [`Ledger::append`]. This crate does not append to the event log.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// On-screen and on-disk label for this scaffold. A live meter is not connected.
pub const LABEL: &str = "MOCK";

/// Directory under the daemon data dir. One JSONL file per project.
pub const LEDGER_DIR: &str = "cost";

/// Shown with the HUD. It names the stub so a figure is not read as a bill.
pub const HUD_NOTE: &str = "MOCK. No live meter is connected. Figures appear only from usage lines labeled MOCK, and they are not a provider bill.";

const SCOPES: [&str; 5] = ["call", "card", "agent", "project", "day"];

/// One model call stored by jarvisd. `cost_micros` is an integer so the fold
/// does not round a float into a different price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageLine {
    pub label: String,
    pub call_id: String,
    pub card_id: String,
    pub agent_id: String,
    pub project_id: String,
    pub org_id: String,
    pub day: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
}

/// HUD document. `label` is [`LABEL`]. `measured` is false in this scaffold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostHud {
    pub label: String,
    pub measured: bool,
    pub note: String,
    pub scopes: Scopes,
}

/// Totals for the five FR-13.3 scopes. Empty means the screen says "not measured".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scopes {
    pub call: Vec<ScopeRow>,
    pub card: Vec<ScopeRow>,
    pub agent: Vec<ScopeRow>,
    pub project: Vec<ScopeRow>,
    pub day: Vec<ScopeRow>,
}

/// One grouped total. `label` is [`LABEL`] on every row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeRow {
    pub key: String,
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub label: String,
}

/// Why a line or a ledger was refused. A refusal stores nothing and projects nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CostError {
    Label { found: String },
    Id { field: &'static str },
    Day { found: String },
    Project { expected: String, found: String },
    Org { expected: String, found: String },
    DuplicateCall { call_id: String },
    Overflow,
    Io(String),
    Line { number: usize, reason: String },
}

impl std::fmt::Display for CostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CostError::Label { found } => {
                write!(f, "usage line label must be {LABEL}, found {found}")
            }
            CostError::Id { field } => write!(f, "usage line {field} is empty or unsafe"),
            CostError::Day { found } => {
                write!(f, "usage line day must be YYYY-MM-DD, found {found}")
            }
            CostError::Project { expected, found } => {
                write!(f, "usage line project_id {found} does not match {expected}")
            }
            CostError::Org { expected, found } => {
                write!(f, "usage line org_id {found} does not match {expected}")
            }
            CostError::DuplicateCall { call_id } => {
                write!(f, "usage line call_id {call_id} is already stored")
            }
            CostError::Overflow => write!(f, "usage totals overflowed"),
            CostError::Io(message) => write!(f, "usage ledger: {message}"),
            CostError::Line { number, reason } => {
                write!(f, "usage ledger line {number}: {reason}")
            }
        }
    }
}

impl std::error::Error for CostError {}

/// Append-only JSONL of [`UsageLine`] for one project.
#[derive(Debug, Clone)]
pub struct Ledger {
    project_id: String,
    path: PathBuf,
}

impl Ledger {
    /// Point at `data_dir/cost/{project_id}.jsonl`. Does not create the file.
    pub fn open(data_dir: &Path, project_id: &str) -> Result<Self, CostError> {
        if !valid_id(project_id) {
            return Err(CostError::Id {
                field: "project_id",
            });
        }
        Ok(Self {
            project_id: project_id.to_owned(),
            path: data_dir
                .join(LEDGER_DIR)
                .join(format!("{project_id}.jsonl")),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read every line. A missing file is an empty ledger. One bad line refuses the file.
    pub fn read(&self) -> Result<Vec<UsageLine>, CostError> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&self.path).map_err(|err| CostError::Io(err.to_string()))?;
        let mut lines = Vec::new();
        let mut seen = BTreeSet::new();
        let mut org: Option<String> = None;
        for (index, line) in BufReader::new(file).lines().enumerate() {
            let raw = line.map_err(|err| CostError::Io(err.to_string()))?;
            if raw.trim().is_empty() {
                continue;
            }
            let number = index + 1;
            let parsed: UsageLine = serde_json::from_str(&raw).map_err(|err| CostError::Line {
                number,
                reason: err.to_string(),
            })?;
            validate(&parsed, &self.project_id).map_err(|err| CostError::Line {
                number,
                reason: err.to_string(),
            })?;
            if !seen.insert(parsed.call_id.clone()) {
                return Err(CostError::Line {
                    number,
                    reason: CostError::DuplicateCall {
                        call_id: parsed.call_id.clone(),
                    }
                    .to_string(),
                });
            }
            match &org {
                Some(expected) if expected != &parsed.org_id => {
                    return Err(CostError::Line {
                        number,
                        reason: CostError::Org {
                            expected: expected.clone(),
                            found: parsed.org_id.clone(),
                        }
                        .to_string(),
                    });
                }
                None => org = Some(parsed.org_id.clone()),
                Some(_) => {}
            }
            lines.push(parsed);
        }
        Ok(lines)
    }

    /// Append one line labeled [`LABEL`]. Refuses a live label, a foreign project, or a repeated call.
    pub fn append(&self, line: &UsageLine) -> Result<(), CostError> {
        validate(line, &self.project_id)?;
        let existing = self.read()?;
        if let Some(first) = existing.first() {
            if first.org_id != line.org_id {
                return Err(CostError::Org {
                    expected: first.org_id.clone(),
                    found: line.org_id.clone(),
                });
            }
        }
        if existing.iter().any(|stored| stored.call_id == line.call_id) {
            return Err(CostError::DuplicateCall {
                call_id: line.call_id.clone(),
            });
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| CostError::Io(err.to_string()))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|err| CostError::Io(err.to_string()))?;
        let mut encoded =
            serde_json::to_string(line).map_err(|err| CostError::Io(err.to_string()))?;
        encoded.push('\n');
        file.write_all(encoded.as_bytes())
            .map_err(|err| CostError::Io(err.to_string()))?;
        Ok(())
    }
}

/// Fold lines into the five scopes. `measured` is false. Rows are sorted by key.
pub fn project(project_id: &str, lines: &[UsageLine]) -> Result<CostHud, CostError> {
    if !valid_id(project_id) {
        return Err(CostError::Id {
            field: "project_id",
        });
    }
    let mut call = BTreeMap::new();
    let mut card = BTreeMap::new();
    let mut agent = BTreeMap::new();
    let mut day = BTreeMap::new();
    let mut project_acc = Acc::default();
    let mut seen = BTreeSet::new();
    let mut org: Option<&str> = None;
    for line in lines {
        validate(line, project_id)?;
        if !seen.insert(line.call_id.clone()) {
            return Err(CostError::DuplicateCall {
                call_id: line.call_id.clone(),
            });
        }
        if let Some(expected) = org {
            if expected != line.org_id {
                return Err(CostError::Org {
                    expected: expected.to_owned(),
                    found: line.org_id.clone(),
                });
            }
        } else {
            org = Some(line.org_id.as_str());
        }
        add(&mut call, line.call_id.clone(), line)?;
        add(&mut card, line.card_id.clone(), line)?;
        add(&mut agent, line.agent_id.clone(), line)?;
        add(&mut day, line.day.clone(), line)?;
        project_acc.add(line)?;
    }
    let project_rows = if lines.is_empty() {
        Vec::new()
    } else {
        vec![project_acc.row(project_id.to_owned())]
    };
    Ok(CostHud {
        label: LABEL.to_owned(),
        measured: false,
        note: HUD_NOTE.to_owned(),
        scopes: Scopes {
            call: rows(call),
            card: rows(card),
            agent: rows(agent),
            project: project_rows,
            day: rows(day),
        },
    })
}

/// Scope names the HUD always lists, including when each list is empty.
pub fn scope_names() -> &'static [&'static str] {
    &SCOPES
}

fn validate(line: &UsageLine, project_id: &str) -> Result<(), CostError> {
    if line.label != LABEL {
        return Err(CostError::Label {
            found: line.label.clone(),
        });
    }
    for (field, value) in [
        ("call_id", line.call_id.as_str()),
        ("card_id", line.card_id.as_str()),
        ("agent_id", line.agent_id.as_str()),
        ("project_id", line.project_id.as_str()),
        ("org_id", line.org_id.as_str()),
    ] {
        if !valid_id(value) {
            return Err(CostError::Id { field });
        }
    }
    if line.project_id != project_id {
        return Err(CostError::Project {
            expected: project_id.to_owned(),
            found: line.project_id.clone(),
        });
    }
    if !valid_day(&line.day) {
        return Err(CostError::Day {
            found: line.day.clone(),
        });
    }
    Ok(())
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
}

fn valid_day(day: &str) -> bool {
    let bytes = day.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(year) = day[0..4].parse::<u16>() else {
        return false;
    };
    let Ok(month) = day[5..7].parse::<u8>() else {
        return false;
    };
    let Ok(dom) = day[8..10].parse::<u8>() else {
        return false;
    };
    (2000..10000).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&dom)
}

#[derive(Default, Clone)]
struct Acc {
    calls: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
}

impl Acc {
    fn add(&mut self, line: &UsageLine) -> Result<(), CostError> {
        self.calls = self.calls.checked_add(1).ok_or(CostError::Overflow)?;
        self.input_tokens = self
            .input_tokens
            .checked_add(line.input_tokens)
            .ok_or(CostError::Overflow)?;
        self.output_tokens = self
            .output_tokens
            .checked_add(line.output_tokens)
            .ok_or(CostError::Overflow)?;
        self.cost_micros = self
            .cost_micros
            .checked_add(line.cost_micros)
            .ok_or(CostError::Overflow)?;
        Ok(())
    }

    fn row(&self, key: String) -> ScopeRow {
        ScopeRow {
            key,
            calls: self.calls,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            cost_micros: self.cost_micros,
            label: LABEL.to_owned(),
        }
    }
}

fn add(map: &mut BTreeMap<String, Acc>, key: String, line: &UsageLine) -> Result<(), CostError> {
    map.entry(key).or_default().add(line)
}

fn rows(map: BTreeMap<String, Acc>) -> Vec<ScopeRow> {
    map.into_iter().map(|(key, acc)| acc.row(key)).collect()
}
