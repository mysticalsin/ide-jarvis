//! One workspace per board card.
//!
//! `WorkspaceProvider` is the supervisor contract: `ensure`, `stop`, `reset`,
//! `destroy`, and `list`. `WorktreeProvider` implements it with a git worktree
//! and a branch per card. Git is invoked through `std::process::Command`.

mod git;
mod worktree;

pub use worktree::WorktreeProvider;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Request to provision the workspace for one card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSpec {
    pub card_id: String,
    pub slug: String,
    /// Path segment under `<data>/worktrees/`. This is the repo's id, not its filesystem name.
    pub repo_id: String,
    /// Git working tree (or the main checkout) the worktree is attached to.
    pub repo_path: PathBuf,
    /// Commit the card's branch is created from. Any rev `git rev-parse` accepts.
    pub base_commit: String,
}

/// A card's workspace as the provider last recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub card_id: String,
    pub repo_id: String,
    pub slug: String,
    pub path: PathBuf,
    /// Branch actually checked out. May differ from `jarvis/<card>-<slug>` when that name was taken.
    pub branch: String,
    /// Full commit the branch was created from.
    pub base_commit: String,
    pub repo_path: PathBuf,
    pub state: WorkspaceState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceState {
    Running,
    Stopped,
}

/// Supervisor for card workspaces.
///
/// `ensure` creates the workspace or returns the one already recorded for that
/// card. `stop` marks it idle without deleting files. `reset` returns the tree
/// to the base commit. `destroy` removes it. `list` returns what is still recorded.
pub trait WorkspaceProvider {
    fn ensure(&mut self, spec: &WorkspaceSpec) -> Result<Workspace, WorkspaceError>;
    fn stop(&mut self, id: &str) -> Result<Workspace, WorkspaceError>;
    fn reset(&mut self, id: &str) -> Result<Workspace, WorkspaceError>;
    fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError>;
    fn list(&self) -> Result<Vec<Workspace>, WorkspaceError>;
}

#[derive(Debug)]
pub enum WorkspaceError {
    Git {
        args: String,
        stderr: String,
    },
    Io {
        path: String,
        source: std::io::Error,
    },
    NotFound {
        id: String,
    },
    Invalid {
        message: String,
    },
}

impl WorkspaceError {
    pub(crate) fn io(path: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            source,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Git { args, stderr } => write!(f, "git {args} failed: {stderr}"),
            Self::Io { path, source } => write!(f, "io error at {path}: {source}"),
            Self::NotFound { id } => write!(f, "workspace {id} not found"),
            Self::Invalid { message } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for WorkspaceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
