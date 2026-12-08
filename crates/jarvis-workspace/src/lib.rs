//! One workspace per board card.
//!
//! `WorkspaceProvider` is the supervisor contract: `ensure`, `stop`, `reset`,
//! `destroy`, and `list`. `WorktreeProvider` implements it with a git worktree
//! and a branch per card. Git is invoked through `std::process::Command`.
//! `AppleVzProvider` is the local-Mac Linux guest stub. It does not link
//! Virtualization.framework and does not append board events.
//! `ContainerProvider` is the container supervisor: OCI `runc`, or gVisor
//! `runsc` when the spec asks for it. It is not the microVM provider.
//! Egress rules are recorded and denied by default. `FileSecretSource` injects
//! only named private files. Neither starts a proxy or reads the process environment.

mod apple_vz;
mod container;
mod git;
mod project_vm;
mod worktree;

pub use apple_vz::{
    linux_guest_host_supported, virtualization_framework_status, AppleVzAction, AppleVzBackend,
    AppleVzLifecycleEvent, AppleVzProvider, FrameworkGoldenSnapshot, FrameworkStatus,
    GoldenSnapshotHook, GoldenSnapshotRequest, GoldenSnapshotRestore, MockGoldenSnapshot,
    SnapshotReadinessTarget, APPLE_VZ_PROVIDER, GOLDEN_SNAPSHOT_READY_TARGET_MS, GUEST_OS_LINUX,
    MOCK_LABEL,
};
pub use container::{
    blocked_reason, budgets_exceeded, classify_egress, container_plan, docker_network_create_args,
    docker_run_args, redact_secret_values, render_egress_rules, AllowedEndpoint, BudgetKind,
    CardDisposition, CardManifest, ContainerPlan, ContainerProvider, ContainerRuntime,
    ContainerSpec, ContainerState, ContainerSupervisor, ContainerWorkspace, EgressClass,
    EgressEnforcement, EgressPolicy, EngineMode, Fidelity, FileSecretSource, GrantSecretSource,
    MapSecretSource, Reaped, RecordedEgress, ResourceBudget, ResourceUsage, SecretSource,
    UsageOutcome, CONTAINER_PROVIDER_KIND, DEFAULT_RETENTION_MS,
};
pub use project_vm::{
    evaluate_egress, find_strands_box_bin, generate_strands_box_policy, generate_strands_box_toml,
    probe_strands_box_details, resolve_strands_box_dir, validate_strands_box_name,
    EgressCheckResult, EgressMode, ProjectVmRecord, ProjectVmStartSpec, ProjectVmState,
    ProjectVmSupervisor, StrandsBoxConfigSpec, StrandsBoxProbe, StrandsBoxSecretRef, VmBackendKind,
    VmExecOutput, VmRuntimeProbe, VmShellCommand, VmSnapshot, VmStream,
};
pub use worktree::{
    ReapedWorktree, WorktreeCleanup, WorktreeDisposition, WorktreeLifecycleAction,
    WorktreeLifecycleEvent, WorktreeProvider, WORKTREE_RETENTION_MS,
};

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
    /// Set when a merged or dropped worktree is waiting out its retention period.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<WorktreeDisposition>,
    /// Wall-clock milliseconds when [`WorktreeProvider::reap`] may remove the worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destroy_after_ms: Option<u64>,
    /// Archived head, status, and diffstat. Kept after the worktree directory is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_path: Option<PathBuf>,
    /// Provider id when this workspace is not a git worktree. Absent on worktree records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// `true` when a MOCK backend recorded the workspace and no guest ran.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mock: bool,
    /// Visible label. MOCK workspaces set this to `MOCK`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceState {
    Running,
    Stopped,
    /// Head, status, and diffstat are archived. The worktree stays until retention elapses.
    AwaitingDestroy,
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
    /// The same card id is recorded for more than one repo. Callers must not
    /// pick a tree, because that would open another card's files.
    AmbiguousCard {
        card_id: String,
    },
    Invalid {
        message: String,
    },
    /// The real hypervisor cannot run. Nothing was started.
    Unavailable {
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

    pub(crate) fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable {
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
            Self::AmbiguousCard { card_id } => {
                write!(f, "card {card_id} is recorded for more than one repo")
            }
            Self::Invalid { message } | Self::Unavailable { message } => write!(f, "{message}"),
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
