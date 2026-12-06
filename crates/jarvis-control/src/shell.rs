//! Where a shell is allowed to run.
//!
//! This records a placement. It does not spawn a process. Agent placements
//! must be the card workspace or a directory inside it. The filesystem root
//! is never a card workspace.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::ControlError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellOwner {
    Agent,
    Human,
}

#[derive(Debug, Clone)]
pub struct ShellRequest {
    pub owner: ShellOwner,
    pub card_id: String,
    pub cwd: PathBuf,
    pub workspace_root: PathBuf,
}

/// A placement that was allowed. `spawned` is always false: this crate does
/// not start a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellRecord {
    pub owner: ShellOwner,
    pub card_id: String,
    pub cwd: String,
    pub workspace_root: String,
    pub allowed: bool,
    pub spawned: bool,
}

pub(crate) fn authorize(request: &ShellRequest) -> Result<ShellRecord, ControlError> {
    match request.owner {
        ShellOwner::Agent => authorize_agent(request),
        ShellOwner::Human => authorize_human(request),
    }
}

fn authorize_agent(request: &ShellRequest) -> Result<ShellRecord, ControlError> {
    let workspace = std::fs::canonicalize(&request.workspace_root)
        .map_err(|_| ControlError::HostShellForbidden)?;
    if is_filesystem_root(&workspace) {
        return Err(ControlError::HostShellForbidden);
    }
    let cwd = std::fs::canonicalize(&request.cwd).map_err(|_| ControlError::HostShellForbidden)?;
    if !cwd.starts_with(&workspace) {
        return Err(ControlError::HostShellForbidden);
    }
    Ok(record(ShellOwner::Agent, request, &cwd, &workspace))
}

fn authorize_human(request: &ShellRequest) -> Result<ShellRecord, ControlError> {
    let cwd = std::fs::canonicalize(&request.cwd)
        .map_err(|err| ControlError::invalid(format!("cwd does not exist: {err}")))?;
    let workspace = std::fs::canonicalize(&request.workspace_root)
        .unwrap_or_else(|_| request.workspace_root.clone());
    Ok(record(ShellOwner::Human, request, &cwd, &workspace))
}

fn record(owner: ShellOwner, request: &ShellRequest, cwd: &Path, workspace: &Path) -> ShellRecord {
    ShellRecord {
        owner,
        card_id: request.card_id.clone(),
        cwd: cwd.display().to_string(),
        workspace_root: workspace.display().to_string(),
        allowed: true,
        spawned: false,
    }
}

fn is_filesystem_root(path: &Path) -> bool {
    path == Path::new("/")
}

pub(crate) fn normalize_stored(records: &mut Vec<ShellRecord>) {
    records.retain(|record| record.allowed);
    for record in records {
        record.spawned = false;
        record.allowed = true;
    }
}
