//! In-process container supervisor.
//!
//! The mock engine writes records, an env file, and an egress policy. It does
//! not start `docker` or `runsc`. The Docker engine validates the plan and
//! then refuses, so a missing daemon cannot be reported as a running container.

use super::{
    fidelity_for, mock_log, prepare, recorded_egress, resolve_secrets, workspace_id,
    CardDisposition, ContainerSpec, ContainerState, ContainerSupervisor, ContainerWorkspace,
    EgressClass, EngineMode, Prepared, Reaped, ResourceUsage, UsageOutcome,
    CONTAINER_PROVIDER_KIND, DEFAULT_RETENTION_MS,
};
use crate::WorkspaceError;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
struct LiveContainer {
    logs: String,
}

/// Container supervisor for one data directory.
#[derive(Debug)]
pub struct ContainerProvider {
    data_dir: PathBuf,
    engine: EngineMode,
    retention_ms: u64,
    live: BTreeMap<String, LiveContainer>,
}

impl ContainerProvider {
    /// Mock engine. Records are labeled `MOCK` and no container is started.
    #[must_use]
    pub fn mock(data_dir: impl Into<PathBuf>) -> Self {
        Self::new(data_dir, EngineMode::Mock)
    }

    /// Docker engine. [`Self::ensure`] builds the plan and does not execute it.
    #[must_use]
    pub fn docker(data_dir: impl Into<PathBuf>) -> Self {
        Self::new(data_dir, EngineMode::Docker)
    }

    fn new(data_dir: impl Into<PathBuf>, engine: EngineMode) -> Self {
        Self {
            data_dir: data_dir.into(),
            engine,
            retention_ms: DEFAULT_RETENTION_MS,
            live: BTreeMap::new(),
        }
    }

    /// How long a merged or dropped workspace waits before [`Self::reap`].
    #[must_use]
    pub fn with_retention(mut self, retention_ms: u64) -> Self {
        self.retention_ms = retention_ms;
        self
    }

    #[must_use]
    pub fn retention_ms(&self) -> u64 {
        self.retention_ms
    }

    #[must_use]
    pub fn record_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("container-records")
            .join(repo_id)
            .join(format!("{card_id}.json"))
    }

    #[must_use]
    pub fn egress_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("container-egress")
            .join(repo_id)
            .join(format!("{card_id}.json"))
    }

    /// Allowlist rules written beside [`Self::egress_path`]. No proxy is started.
    #[must_use]
    pub fn egress_rules_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("container-egress")
            .join(repo_id)
            .join(format!("{card_id}.rules"))
    }

    #[must_use]
    pub fn secret_env_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("container-secrets")
            .join(repo_id)
            .join(format!("{card_id}.env"))
    }

    #[must_use]
    pub fn archive_dir(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("container-archives")
            .join(repo_id)
            .join(card_id)
    }

    /// Creates the workspace, or returns the one already recorded for the card.
    ///
    /// A paused workspace is returned still paused. A second call does not
    /// inject secrets that are absent from the stored manifest.
    pub fn ensure(
        &mut self,
        spec: &ContainerSpec,
        secrets: &dyn super::SecretSource,
    ) -> Result<ContainerWorkspace, WorkspaceError> {
        let prepared = prepare(spec, self.engine)?;
        if let Some(existing) = self.load_card(&spec.repo_id, &spec.card_id)? {
            if !same_plan(&existing, &prepared) {
                return Err(WorkspaceError::invalid(format!(
                    "workspace {} is recorded with a different container plan",
                    existing.id
                )));
            }
            return self.ensure_existing(existing);
        }

        let pairs = resolve_secrets(&prepared.secret_names, secrets)?;
        self.accept_engine(&prepared)?;
        let workspace = new_workspace(spec, &prepared);
        self.write_workspace(&workspace, Some(&pairs))?;
        self.live.insert(
            workspace.id.clone(),
            LiveContainer {
                logs: mock_log(&workspace.id, workspace.runtime),
            },
        );
        Ok(workspace)
    }

    pub fn stop(&mut self, id: &str) -> Result<ContainerWorkspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
        match workspace.state {
            ContainerState::Stopped => Ok(workspace),
            ContainerState::Running => {
                workspace.state = ContainerState::Stopped;
                self.append_log(&workspace, "MOCK stopped\n");
                self.save_record(&workspace)?;
                Ok(workspace)
            }
            ContainerState::Paused => Err(WorkspaceError::invalid(format!(
                "workspace {id} is paused on a budget and is waiting for a human"
            ))),
            ContainerState::AwaitingDestroy => Err(WorkspaceError::invalid(format!(
                "workspace {id} is awaiting destroy"
            ))),
        }
    }

    pub fn reset(
        &mut self,
        id: &str,
        secrets: &dyn super::SecretSource,
    ) -> Result<ContainerWorkspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
        match workspace.state {
            ContainerState::Paused => {
                return Err(WorkspaceError::invalid(format!(
                    "workspace {id} is paused on a budget and is waiting for a human"
                )));
            }
            ContainerState::AwaitingDestroy => {
                return Err(WorkspaceError::invalid(format!(
                    "workspace {id} is awaiting destroy"
                )));
            }
            ContainerState::Running | ContainerState::Stopped => {}
        }
        let pairs = resolve_secrets(&workspace.injected_secrets, secrets)?;
        workspace.state = ContainerState::Running;
        workspace.blocked_budgets.clear();
        workspace.blocked_reason = None;
        self.write_env(&workspace, &pairs)?;
        if workspace.fidelity.engine == EngineMode::Mock {
            self.live.insert(
                workspace.id.clone(),
                LiveContainer {
                    logs: mock_log(&workspace.id, workspace.runtime),
                },
            );
        }
        self.save_record(&workspace)?;
        Ok(workspace)
    }

    pub fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError> {
        let workspace = self.find(id)?;
        self.remove_workspace_files(&workspace)?;
        self.live.remove(&workspace.id);
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<ContainerWorkspace>, WorkspaceError> {
        let root = self.data_dir.join("container-records");
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut workspaces = Vec::new();
        for repo_entry in fs::read_dir(&root).map_err(|source| WorkspaceError::io(&root, source))? {
            let repo_entry = repo_entry.map_err(|source| WorkspaceError::io(&root, source))?;
            let repo_dir = repo_entry.path();
            if !repo_dir.is_dir() {
                continue;
            }
            for file_entry in
                fs::read_dir(&repo_dir).map_err(|source| WorkspaceError::io(&repo_dir, source))?
            {
                let file_entry =
                    file_entry.map_err(|source| WorkspaceError::io(&repo_dir, source))?;
                let path = file_entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                workspaces.push(self.read_record(&path)?);
            }
        }
        workspaces.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(workspaces)
    }

    /// Pauses the workspace when a sample exceeds CPU, memory, or time.
    ///
    /// The returned reason is the `blocked` payload. Nothing is appended to
    /// the event log.
    pub fn observe_usage(
        &mut self,
        id: &str,
        usage: ResourceUsage,
    ) -> Result<UsageOutcome, WorkspaceError> {
        let workspace = self.find(id)?;
        match workspace.state {
            ContainerState::Paused => Ok(UsageOutcome::Paused {
                blocked_reason: workspace.blocked_reason.clone().unwrap_or_default(),
                budgets: workspace.blocked_budgets.clone(),
                workspace,
            }),
            ContainerState::Running => {
                let budgets = super::budgets_exceeded(&workspace.budget, &usage);
                if budgets.is_empty() {
                    return Ok(UsageOutcome::WithinBudget(workspace));
                }
                let reason = super::blocked_reason(&budgets);
                let mut workspace = workspace;
                workspace.state = ContainerState::Paused;
                workspace.blocked_budgets = budgets.clone();
                workspace.blocked_reason = Some(reason.clone());
                self.append_log(&workspace, &format!("MOCK paused: {reason}\n"));
                self.save_record(&workspace)?;
                Ok(UsageOutcome::Paused {
                    workspace,
                    budgets,
                    blocked_reason: reason,
                })
            }
            ContainerState::Stopped | ContainerState::AwaitingDestroy => Err(
                WorkspaceError::invalid(format!("workspace {id} is not running")),
            ),
        }
    }

    /// Clears a budget pause. This is the human action. It does not write an event.
    pub fn resume(&mut self, id: &str) -> Result<ContainerWorkspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
        if workspace.state != ContainerState::Paused {
            return Err(WorkspaceError::invalid(format!(
                "workspace {id} is not paused"
            )));
        }
        workspace.state = ContainerState::Running;
        workspace.blocked_budgets.clear();
        workspace.blocked_reason = None;
        self.append_log(&workspace, "MOCK resumed\n");
        self.save_record(&workspace)?;
        Ok(workspace)
    }

    /// True when `host:port` is in the model gateway, a package registry, or a git host.
    pub fn egress_allows(&self, id: &str, host: &str, port: u16) -> Result<bool, WorkspaceError> {
        let workspace = self.find(id)?;
        let class = super::classify_egress(&workspace.egress, host, port)?;
        Ok(class != EgressClass::Denied)
    }

    /// Live mock log. Secret values are not written here.
    pub fn logs(&self, id: &str) -> Result<String, WorkspaceError> {
        let workspace = self.find(id)?;
        if workspace.fidelity.engine != EngineMode::Mock {
            return Err(WorkspaceError::invalid(format!(
                "workspace {id} has no container logs"
            )));
        }
        match self.live.get(&workspace.id) {
            Some(live) => Ok(live.logs.clone()),
            None => Ok(format!(
                "{}(supervisor restarted; no live log)\n",
                mock_log(&workspace.id, workspace.runtime)
            )),
        }
    }

    /// Archives logs and marks the workspace for destroy after the retention period.
    ///
    /// The secret env file is removed here. The archive keeps logs and the
    /// egress policy, not secret values.
    pub fn archive_for_disposal(
        &mut self,
        id: &str,
        disposition: CardDisposition,
        now_ms: u64,
    ) -> Result<ContainerWorkspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
        if workspace.state == ContainerState::AwaitingDestroy {
            return Ok(workspace);
        }
        self.append_log(&workspace, "MOCK archived\n");
        let logs = self.logs(&workspace.id)?;
        workspace.state = ContainerState::AwaitingDestroy;
        workspace.disposition = Some(disposition);
        workspace.destroy_after_ms = Some(now_ms.saturating_add(self.retention_ms));
        workspace.archive_path = Some(self.archive_dir(&workspace.repo_id, &workspace.card_id));
        self.write_archive(&workspace, &logs)?;
        self.save_record(&workspace)?;
        self.delete_env(&workspace)?;
        Ok(workspace)
    }

    /// Destroys workspaces whose retention deadline has arrived. Archives stay.
    pub fn reap(&mut self, now_ms: u64) -> Result<Vec<Reaped>, WorkspaceError> {
        let mut reaped = Vec::new();
        for workspace in self.list()? {
            if workspace.state != ContainerState::AwaitingDestroy {
                continue;
            }
            let Some(due) = workspace.destroy_after_ms else {
                continue;
            };
            if due > now_ms {
                continue;
            }
            let archive_path = workspace.archive_path.clone().ok_or_else(|| {
                WorkspaceError::invalid(format!(
                    "workspace {} is awaiting destroy without an archive",
                    workspace.id
                ))
            })?;
            self.remove_workspace_files(&workspace)?;
            self.live.remove(&workspace.id);
            reaped.push(Reaped {
                id: workspace.id,
                archive_path,
            });
        }
        reaped.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(reaped)
    }

    fn ensure_existing(
        &mut self,
        mut workspace: ContainerWorkspace,
    ) -> Result<ContainerWorkspace, WorkspaceError> {
        if workspace.state == ContainerState::Stopped {
            workspace.state = ContainerState::Running;
            self.append_log(&workspace, "MOCK started\n");
            self.save_record(&workspace)?;
        }
        Ok(workspace)
    }

    fn accept_engine(&self, prepared: &Prepared) -> Result<(), WorkspaceError> {
        match prepared.engine {
            EngineMode::Mock => Ok(()),
            EngineMode::Docker => Err(WorkspaceError::invalid(format!(
                "docker was not executed: plan for {} was not started",
                prepared.plan.name
            ))),
        }
    }

    fn write_workspace(
        &self,
        workspace: &ContainerWorkspace,
        secrets: Option<&[(String, String)]>,
    ) -> Result<(), WorkspaceError> {
        if let Err(err) = self.write_workspace_files(workspace, secrets) {
            let _ = self.remove_workspace_files(workspace);
            return Err(err);
        }
        Ok(())
    }

    fn write_workspace_files(
        &self,
        workspace: &ContainerWorkspace,
        secrets: Option<&[(String, String)]>,
    ) -> Result<(), WorkspaceError> {
        self.write_egress(workspace)?;
        if let Some(pairs) = secrets {
            self.write_env(workspace, pairs)?;
        }
        self.save_record(workspace)
    }

    fn write_egress(&self, workspace: &ContainerWorkspace) -> Result<(), WorkspaceError> {
        let recorded = recorded_egress(&workspace.egress);
        let rules_path = self.egress_rules_path(&workspace.repo_id, &workspace.card_id);
        write_text(&rules_path, &recorded.rules)?;
        let path = self.egress_path(&workspace.repo_id, &workspace.card_id);
        write_json(&path, &recorded)
    }

    fn write_env(
        &self,
        workspace: &ContainerWorkspace,
        pairs: &[(String, String)],
    ) -> Result<(), WorkspaceError> {
        let path = self.secret_env_path(&workspace.repo_id, &workspace.card_id);
        if let Some(parent) = path.parent() {
            ensure_private_dir(parent)?;
            if let Some(root) = parent.parent() {
                ensure_private_dir(root)?;
            }
        }
        let body = super::encode_env_file(pairs)?;
        let tmp = path.with_extension("env.tmp");
        fs::write(&tmp, body).map_err(|source| WorkspaceError::io(&tmp, source))?;
        set_mode(&tmp, 0o600)?;
        fs::rename(&tmp, &path).map_err(|source| WorkspaceError::io(&path, source))?;
        Ok(())
    }

    fn write_archive(
        &self,
        workspace: &ContainerWorkspace,
        logs: &str,
    ) -> Result<(), WorkspaceError> {
        let dest = workspace.archive_path.clone().ok_or_else(|| {
            WorkspaceError::invalid(format!("workspace {} has no archive path", workspace.id))
        })?;
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|source| WorkspaceError::io(&dest, source))?;
        }
        fs::create_dir_all(&dest).map_err(|source| WorkspaceError::io(&dest, source))?;
        let logs_path = dest.join("logs.txt");
        fs::write(&logs_path, logs).map_err(|source| WorkspaceError::io(&logs_path, source))?;
        let recorded = recorded_egress(&workspace.egress);
        write_text(&dest.join("egress.rules"), &recorded.rules)?;
        write_json(&dest.join("egress.json"), &recorded)?;
        write_json(&dest.join("record.json"), workspace)?;
        Ok(())
    }

    fn save_record(&self, workspace: &ContainerWorkspace) -> Result<(), WorkspaceError> {
        let path = self.record_path(&workspace.repo_id, &workspace.card_id);
        write_json(&path, workspace)
    }

    fn delete_env(&self, workspace: &ContainerWorkspace) -> Result<(), WorkspaceError> {
        let path = self.secret_env_path(&workspace.repo_id, &workspace.card_id);
        if path.exists() {
            fs::remove_file(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        }
        Ok(())
    }

    fn remove_workspace_files(&self, workspace: &ContainerWorkspace) -> Result<(), WorkspaceError> {
        for path in [
            self.record_path(&workspace.repo_id, &workspace.card_id),
            self.egress_path(&workspace.repo_id, &workspace.card_id),
            self.egress_rules_path(&workspace.repo_id, &workspace.card_id),
            self.secret_env_path(&workspace.repo_id, &workspace.card_id),
        ] {
            if path.exists() {
                fs::remove_file(&path).map_err(|source| WorkspaceError::io(&path, source))?;
            }
        }
        Ok(())
    }

    fn load_card(
        &self,
        repo_id: &str,
        card_id: &str,
    ) -> Result<Option<ContainerWorkspace>, WorkspaceError> {
        let path = self.record_path(repo_id, card_id);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(self.read_record(&path)?))
    }

    fn read_record(&self, path: &Path) -> Result<ContainerWorkspace, WorkspaceError> {
        let raw = fs::read_to_string(path).map_err(|source| WorkspaceError::io(path, source))?;
        let workspace: ContainerWorkspace = serde_json::from_str(&raw).map_err(|err| {
            WorkspaceError::invalid(format!(
                "record {} is not a container workspace: {err}",
                path.display()
            ))
        })?;
        if workspace.kind != CONTAINER_PROVIDER_KIND {
            return Err(WorkspaceError::invalid(format!(
                "record {} is kind {}, not a container",
                path.display(),
                workspace.kind
            )));
        }
        Ok(workspace)
    }

    fn find(&self, id: &str) -> Result<ContainerWorkspace, WorkspaceError> {
        self.list()?
            .into_iter()
            .find(|workspace| workspace.id == id)
            .ok_or_else(|| WorkspaceError::NotFound { id: id.to_string() })
    }

    fn append_log(&mut self, workspace: &ContainerWorkspace, line: &str) {
        if workspace.fidelity.engine != EngineMode::Mock {
            return;
        }
        let entry = self
            .live
            .entry(workspace.id.clone())
            .or_insert_with(|| LiveContainer {
                logs: mock_log(&workspace.id, workspace.runtime),
            });
        entry.logs.push_str(line);
    }
}

impl ContainerSupervisor for ContainerProvider {
    fn ensure(
        &mut self,
        spec: &ContainerSpec,
        secrets: &dyn super::SecretSource,
    ) -> Result<ContainerWorkspace, WorkspaceError> {
        ContainerProvider::ensure(self, spec, secrets)
    }

    fn stop(&mut self, id: &str) -> Result<ContainerWorkspace, WorkspaceError> {
        ContainerProvider::stop(self, id)
    }

    fn reset(
        &mut self,
        id: &str,
        secrets: &dyn super::SecretSource,
    ) -> Result<ContainerWorkspace, WorkspaceError> {
        ContainerProvider::reset(self, id, secrets)
    }

    fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError> {
        ContainerProvider::destroy(self, id)
    }

    fn list(&self) -> Result<Vec<ContainerWorkspace>, WorkspaceError> {
        ContainerProvider::list(self)
    }
}

fn new_workspace(spec: &ContainerSpec, prepared: &Prepared) -> ContainerWorkspace {
    ContainerWorkspace {
        id: workspace_id(prepared.engine, &spec.repo_id, &spec.card_id),
        kind: CONTAINER_PROVIDER_KIND.to_string(),
        card_id: spec.card_id.clone(),
        repo_id: spec.repo_id.clone(),
        slug: spec.slug.clone(),
        branch: prepared.branch.clone(),
        base_commit: spec.base_commit.clone(),
        image: spec.image.clone(),
        runtime: spec.runtime,
        state: ContainerState::Running,
        egress: prepared.egress.clone(),
        injected_secrets: prepared.secret_names.clone(),
        budget: spec.budget,
        blocked_budgets: Vec::new(),
        blocked_reason: None,
        disposition: None,
        destroy_after_ms: None,
        archive_path: None,
        created_at_ms: spec.now_ms,
        fidelity: fidelity_for(prepared.engine),
    }
}

fn same_plan(existing: &ContainerWorkspace, prepared: &Prepared) -> bool {
    existing.fidelity.engine == prepared.engine
        && existing.image == prepared.plan.image
        && existing.runtime == prepared.plan.runtime
        && existing.injected_secrets == prepared.secret_names
        && existing.egress == prepared.egress
        && existing.budget == prepared.budget
        && existing.base_commit == prepared.base_commit
        && existing.branch == prepared.branch
}

fn write_text(path: &Path, body: &str) -> Result<(), WorkspaceError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, body).map_err(|source| WorkspaceError::io(&tmp, source))?;
    fs::rename(&tmp, path).map_err(|source| WorkspaceError::io(path, source))?;
    Ok(())
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), WorkspaceError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
    }
    let mut body = serde_json::to_vec_pretty(value).map_err(|err| {
        WorkspaceError::invalid(format!("could not serialise {}: {err}", path.display()))
    })?;
    body.push(b'\n');
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, body).map_err(|source| WorkspaceError::io(&tmp, source))?;
    fs::rename(&tmp, path).map_err(|source| WorkspaceError::io(path, source))?;
    Ok(())
}

fn ensure_private_dir(path: &Path) -> Result<(), WorkspaceError> {
    fs::create_dir_all(path).map_err(|source| WorkspaceError::io(path, source))?;
    set_mode(path, 0o700)
}

fn set_mode(path: &Path, mode: u32) -> Result<(), WorkspaceError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|source| WorkspaceError::io(path, source))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}
