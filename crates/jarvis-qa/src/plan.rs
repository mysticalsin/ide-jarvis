//! Read a project's `gates.json` into isolated steps.
//!
//! The file shape matches the factory format US-018 already runs: a
//! `commands` array of `{id, argv}`. An optional `stage` names one
//! [`QaStage`]. A missing stage is planned as [`QaStage::Unit`] until a
//! Stage 2 story assigns stages. This module does not execute argv.

use serde::Deserialize;

use crate::QaStage;

/// One gate command, planned as its own step with its own argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QaStep {
    pub id: String,
    pub argv: Vec<String>,
    pub stage: QaStage,
}

/// The steps a QA run will observe, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QaPlan {
    pub steps: Vec<QaStep>,
}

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
    stage: Option<String>,
}

/// Parse `gates.json` text into one step per command.
pub fn plan_from_gates_json(text: &str) -> Result<QaPlan, String> {
    let file: GatesFile = serde_json::from_str(text).map_err(|err| err.to_string())?;
    let mut seen = std::collections::BTreeSet::new();
    let mut steps = Vec::with_capacity(file.commands.len());
    for command in file.commands {
        let id = command.id;
        if id.trim().is_empty() {
            return Err("gate id is empty".to_owned());
        }
        if !seen.insert(id.clone()) {
            return Err(format!("duplicate gate id: {id}"));
        }
        let stage = match command.stage.as_deref() {
            None => QaStage::Unit,
            Some(raw) => QaStage::parse(raw)?,
        };
        steps.push(QaStep {
            id,
            argv: command.argv,
            stage,
        });
    }
    Ok(QaPlan { steps })
}
