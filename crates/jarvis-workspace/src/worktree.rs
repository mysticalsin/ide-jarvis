//! Git worktree per card.
//!
//! `ensure` puts the card at `<data>/worktrees/<repo_id>/<card_id>` on
//! `jarvis/<card_id>-<slug>`, created from the requested base commit.
//! When that branch name is already on a remote, the suffix `-2`, then `-3`,
//! and so on is used, and the chosen name is what gets recorded.
//!
//! Create and cleanup are recorded in `<data>/worktree-lifecycle.jsonl`.
//! Those lines are provider observations. This module does not append board events.
//! The worktree is a real git worktree, so the observation's `mock` field is false
//! and it carries no MOCK label.
//!
//! When a card is merged or dropped, `archive_for_disposal` copies head, status,
//! and diffstat, then `reap` removes the worktree and branch after
//! [`WORKTREE_RETENTION_MS`] (24 hours) unless a shorter retention was set.
//! `cleanup` prunes git registrations whose directories are gone and removes
//! unrecorded worktrees under `<data>/worktrees`.

use crate::git;
use crate::{Workspace, WorkspaceError, WorkspaceProvider, WorkspaceSpec, WorkspaceState};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Default wait before a merged or dropped worktree is removed. 24 hours.
pub const WORKTREE_RETENTION_MS: u64 = 24 * 60 * 60 * 1000;

/// Why a worktree is waiting out its retention clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeDisposition {
    Merged,
    Dropped,
}

/// Create and cleanup observation. Not a board envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeLifecycleEvent {
    pub seq: u64,
    pub action: WorktreeLifecycleAction,
    pub workspace_id: String,
    pub card_id: String,
    pub repo_id: String,
    pub branch: String,
    /// Always false. This provider runs git.
    pub mock: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeLifecycleAction {
    Created,
    Attached,
    Archived,
    Reaped,
    Destroyed,
    Pruned,
}

/// A merged or dropped worktree removed by [`WorktreeProvider::reap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReapedWorktree {
    pub id: String,
    pub archive_path: PathBuf,
}

/// What [`WorktreeProvider::cleanup`] removed for one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeCleanup {
    /// Records whose directories were already gone. The branch was deleted.
    pub pruned_records: Vec<String>,
    /// Worktrees under `<data>/worktrees` that had no record.
    pub removed_unrecorded: Vec<PathBuf>,
}

/// Local git-worktree supervisor. Records live under `<data>/records`.
#[derive(Debug, Clone)]
pub struct WorktreeProvider {
    data_dir: PathBuf,
    retention_ms: u64,
}

impl WorktreeProvider {
    /// `data_dir` is the `<data>` root. Worktrees are created under `<data>/worktrees`.
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            retention_ms: WORKTREE_RETENTION_MS,
        }
    }

    /// Retention used by [`Self::archive_for_disposal`]. The default is 24 hours.
    #[must_use]
    pub fn with_retention(mut self, retention_ms: u64) -> Self {
        self.retention_ms = retention_ms;
        self
    }

    #[must_use]
    pub fn retention_ms(&self) -> u64 {
        self.retention_ms
    }

    /// Create and cleanup observations, oldest first.
    pub fn lifecycle(&self) -> Result<Vec<WorktreeLifecycleEvent>, WorkspaceError> {
        let path = self.lifecycle_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        parse_lifecycle(&raw)
    }

    /// Copy head, status, and diffstat, then keep the worktree until retention elapses.
    ///
    /// A second call for a workspace that is already waiting returns that record
    /// and does not move `destroy_after_ms`.
    pub fn archive_for_disposal(
        &mut self,
        id: &str,
        disposition: WorktreeDisposition,
        now_ms: u64,
    ) -> Result<Workspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
        if workspace.state == WorkspaceState::AwaitingDestroy {
            return Ok(workspace);
        }
        let (head, status, diffstat) = capture_artifacts(&workspace)?;
        workspace.state = WorkspaceState::AwaitingDestroy;
        workspace.disposition = Some(disposition);
        workspace.destroy_after_ms = Some(now_ms.saturating_add(self.retention_ms));
        workspace.archive_path = Some(self.archive_dir(&workspace.repo_id, &workspace.card_id));
        self.write_archive(&workspace, &head, &status, &diffstat)?;
        self.save(&workspace)?;
        self.append_lifecycle(&workspace, WorktreeLifecycleAction::Archived)?;
        Ok(workspace)
    }

    /// Remove worktrees whose retention deadline has arrived. Archives stay.
    pub fn reap(&mut self, now_ms: u64) -> Result<Vec<ReapedWorktree>, WorkspaceError> {
        let mut reaped = Vec::new();
        for workspace in self.list()? {
            if workspace.state != WorkspaceState::AwaitingDestroy {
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
            self.remove_worktree(&workspace)?;
            self.delete_record(&workspace)?;
            self.append_lifecycle(&workspace, WorktreeLifecycleAction::Reaped)?;
            reaped.push(ReapedWorktree {
                id: workspace.id,
                archive_path,
            });
        }
        reaped.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(reaped)
    }

    /// Prune git worktree metadata for `repo_path` and drop unmanaged card directories.
    ///
    /// A record that is waiting out retention is left in place, including its branch.
    /// A record whose directory is already gone, and that is not waiting, is deleted
    /// together with its branch. A worktree registered under `<data>/worktrees` with
    /// no record is removed.
    pub fn cleanup(&mut self, repo_path: &Path) -> Result<WorktreeCleanup, WorkspaceError> {
        git::stdout(repo_path, &["worktree", "prune"])?;
        let mut pruned_records = Vec::new();
        for workspace in self.list()? {
            if !repo_matches(&workspace.repo_path, repo_path) {
                continue;
            }
            if workspace.path.exists() || workspace.state == WorkspaceState::AwaitingDestroy {
                continue;
            }
            self.remove_worktree(&workspace)?;
            self.delete_record(&workspace)?;
            self.append_lifecycle(&workspace, WorktreeLifecycleAction::Pruned)?;
            pruned_records.push(workspace.id);
        }

        let mut removed_unrecorded = Vec::new();
        let listed = list_worktrees(repo_path)?;
        for item in &listed {
            if !self.is_managed(&item.path) || self.record_for_path(&item.path)?.is_some() {
                continue;
            }
            let path = git::utf8_path(&item.path)?;
            git::stdout(repo_path, &["worktree", "remove", "--force", &path])?;
            if let Some(branch) = &item.branch {
                if is_card_branch(branch) && !branch_checked_out(repo_path, branch)? {
                    git::stdout(repo_path, &["branch", "-D", branch])?;
                }
            }
            removed_unrecorded.push(item.path.clone());
        }
        git::stdout(repo_path, &["worktree", "prune"])?;

        for dir in self.managed_card_dirs()? {
            if !dir.exists() || self.record_for_path(&dir)?.is_some() {
                continue;
            }
            if removed_unrecorded.iter().any(|path| path == &dir) {
                continue;
            }
            fs::remove_dir_all(&dir).map_err(|source| WorkspaceError::io(&dir, source))?;
            removed_unrecorded.push(dir);
        }

        pruned_records.sort();
        removed_unrecorded.sort();
        Ok(WorktreeCleanup {
            pruned_records,
            removed_unrecorded,
        })
    }

    fn worktree_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir.join("worktrees").join(repo_id).join(card_id)
    }

    fn record_path(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("records")
            .join(repo_id)
            .join(format!("{card_id}.json"))
    }

    fn load(&self, repo_id: &str, card_id: &str) -> Result<Option<Workspace>, WorkspaceError> {
        let path = self.record_path(repo_id, card_id);
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        let workspace = serde_json::from_str(&raw).map_err(|err| {
            WorkspaceError::invalid(format!(
                "record {} is not a workspace: {err}",
                path.display()
            ))
        })?;
        Ok(Some(workspace))
    }

    fn save(&self, workspace: &Workspace) -> Result<(), WorkspaceError> {
        let path = self.record_path(&workspace.repo_id, &workspace.card_id);
        let parent = path.parent().ok_or_else(|| {
            WorkspaceError::invalid(format!("record path {} has no parent", path.display()))
        })?;
        fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
        let mut body = serde_json::to_vec_pretty(workspace).map_err(|err| {
            WorkspaceError::invalid(format!(
                "could not serialise workspace {}: {err}",
                workspace.id
            ))
        })?;
        body.push(b'\n');
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, &body).map_err(|source| WorkspaceError::io(&tmp, source))?;
        fs::rename(&tmp, &path).map_err(|source| WorkspaceError::io(&path, source))?;
        Ok(())
    }

    fn delete_record(&self, workspace: &Workspace) -> Result<(), WorkspaceError> {
        let path = self.record_path(&workspace.repo_id, &workspace.card_id);
        if path.exists() {
            fs::remove_file(&path).map_err(|source| WorkspaceError::io(&path, source))?;
        }
        Ok(())
    }

    fn find(&self, id: &str) -> Result<Workspace, WorkspaceError> {
        self.list()?
            .into_iter()
            .find(|workspace| workspace.id == id)
            .ok_or_else(|| WorkspaceError::NotFound { id: id.to_string() })
    }

    /// The workspace for `card_id` when exactly one repo has recorded it.
    ///
    /// The same card id may exist under two repo ids. Returning either tree
    /// would let a diff or inspector read the other card's files.
    pub fn unique_for_card(&self, card_id: &str) -> Result<Option<Workspace>, WorkspaceError> {
        let matches: Vec<Workspace> = self
            .list()?
            .into_iter()
            .filter(|workspace| workspace.card_id == card_id)
            .collect();
        match matches.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(only.clone())),
            _ => Err(WorkspaceError::AmbiguousCard {
                card_id: card_id.to_string(),
            }),
        }
    }

    fn lifecycle_path(&self) -> PathBuf {
        self.data_dir.join("worktree-lifecycle.jsonl")
    }

    fn archive_dir(&self, repo_id: &str, card_id: &str) -> PathBuf {
        self.data_dir
            .join("worktree-archives")
            .join(repo_id)
            .join(card_id)
    }

    fn is_managed(&self, path: &Path) -> bool {
        let root = self.data_dir.join("worktrees");
        if path.starts_with(&root) {
            return true;
        }
        match (path.canonicalize(), root.canonicalize()) {
            (Ok(path), Ok(root)) => path.starts_with(root),
            _ => false,
        }
    }

    fn record_for_path(&self, path: &Path) -> Result<Option<Workspace>, WorkspaceError> {
        for workspace in self.list()? {
            if same_path(&workspace.path, path) {
                return Ok(Some(workspace));
            }
        }
        Ok(None)
    }

    fn managed_card_dirs(&self) -> Result<Vec<PathBuf>, WorkspaceError> {
        let root = self.data_dir.join("worktrees");
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for repo_entry in fs::read_dir(&root).map_err(|source| WorkspaceError::io(&root, source))? {
            let repo_entry = repo_entry.map_err(|source| WorkspaceError::io(&root, source))?;
            let repo_dir = repo_entry.path();
            if !repo_dir.is_dir() {
                continue;
            }
            for card_entry in
                fs::read_dir(&repo_dir).map_err(|source| WorkspaceError::io(&repo_dir, source))?
            {
                let card_entry =
                    card_entry.map_err(|source| WorkspaceError::io(&repo_dir, source))?;
                let path = card_entry.path();
                if path.is_dir() {
                    found.push(path);
                }
            }
        }
        Ok(found)
    }

    fn remove_worktree(&self, workspace: &Workspace) -> Result<(), WorkspaceError> {
        if workspace.path.exists() {
            let path = git::utf8_path(&workspace.path)?;
            git::stdout(
                &workspace.repo_path,
                &["worktree", "remove", "--force", &path],
            )?;
        }
        git::stdout(&workspace.repo_path, &["worktree", "prune"])?;
        if local_branch_exists(&workspace.repo_path, &workspace.branch)? {
            git::stdout(&workspace.repo_path, &["branch", "-D", &workspace.branch])?;
        }
        Ok(())
    }

    fn write_archive(
        &self,
        workspace: &Workspace,
        head: &str,
        status: &str,
        diffstat: &str,
    ) -> Result<(), WorkspaceError> {
        let dest = workspace.archive_path.clone().ok_or_else(|| {
            WorkspaceError::invalid(format!("workspace {} has no archive path", workspace.id))
        })?;
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|source| WorkspaceError::io(&dest, source))?;
        }
        fs::create_dir_all(&dest).map_err(|source| WorkspaceError::io(&dest, source))?;
        write_text(&dest.join("head.txt"), head)?;
        write_text(&dest.join("status.txt"), status)?;
        write_text(&dest.join("diffstat.txt"), diffstat)?;
        let record = dest.join("record.json");
        let mut body = serde_json::to_vec_pretty(workspace).map_err(|err| {
            WorkspaceError::invalid(format!(
                "could not serialise archive for {}: {err}",
                workspace.id
            ))
        })?;
        body.push(b'\n');
        fs::write(&record, body).map_err(|source| WorkspaceError::io(&record, source))?;
        Ok(())
    }

    fn append_lifecycle(
        &self,
        workspace: &Workspace,
        action: WorktreeLifecycleAction,
    ) -> Result<WorktreeLifecycleEvent, WorkspaceError> {
        let existing = self.lifecycle()?;
        let seq = match existing.last() {
            Some(last) => last
                .seq
                .checked_add(1)
                .ok_or_else(|| WorkspaceError::invalid("lifecycle sequence overflow"))?,
            None => 1,
        };
        let event = WorktreeLifecycleEvent {
            seq,
            action,
            workspace_id: workspace.id.clone(),
            card_id: workspace.card_id.clone(),
            repo_id: workspace.repo_id.clone(),
            branch: workspace.branch.clone(),
            mock: false,
        };
        let path = self.lifecycle_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
        }
        let line = serde_json::to_string(&event).map_err(|err| {
            WorkspaceError::invalid(format!("could not serialise lifecycle event: {err}"))
        })?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| WorkspaceError::io(&path, source))?;
        writeln!(file, "{line}").map_err(|source| WorkspaceError::io(&path, source))?;
        Ok(event)
    }
}

impl WorkspaceProvider for WorktreeProvider {
    fn ensure(&mut self, spec: &WorkspaceSpec) -> Result<Workspace, WorkspaceError> {
        validate_spec(spec)?;
        let path = self.worktree_path(&spec.repo_id, &spec.card_id);

        if let Some(existing) = self.load(&spec.repo_id, &spec.card_id)? {
            if existing.state == WorkspaceState::AwaitingDestroy {
                if existing.path == path && worktree_matches(&existing)? {
                    return Ok(existing);
                }
                return Err(WorkspaceError::invalid(format!(
                    "workspace {} is awaiting destroy and the worktree at {} is not on branch {}",
                    existing.id,
                    existing.path.display(),
                    existing.branch
                )));
            }
            if existing.path == path && worktree_matches(&existing)? {
                let mut workspace = existing;
                workspace.state = WorkspaceState::Running;
                self.save(&workspace)?;
                self.append_lifecycle(&workspace, WorktreeLifecycleAction::Attached)?;
                return Ok(workspace);
            }
            return Err(WorkspaceError::invalid(format!(
                "workspace {} is recorded but the worktree at {} is not on branch {}",
                existing.id,
                existing.path.display(),
                existing.branch
            )));
        }

        if path.exists() {
            return Err(WorkspaceError::invalid(format!(
                "worktree path {} already exists",
                path.display()
            )));
        }

        let base = resolve_commit(&spec.repo_path, &spec.base_commit)?;
        let branch = allocate_branch(&spec.repo_path, &spec.card_id, &spec.slug)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| WorkspaceError::io(parent, source))?;
        }
        create_worktree(&spec.repo_path, &branch, &path, &base)?;

        let workspace = Workspace {
            id: format!("{}/{}", spec.repo_id, spec.card_id),
            card_id: spec.card_id.clone(),
            repo_id: spec.repo_id.clone(),
            slug: spec.slug.clone(),
            path: path.clone(),
            branch: branch.clone(),
            base_commit: base,
            repo_path: spec.repo_path.clone(),
            state: WorkspaceState::Running,
            disposition: None,
            destroy_after_ms: None,
            archive_path: None,
            provider: None,
            mock: false,
            label: None,
        };
        if let Err(err) = self.save(&workspace) {
            rollback_worktree(&spec.repo_path, &branch, &path);
            return Err(err);
        }
        self.append_lifecycle(&workspace, WorktreeLifecycleAction::Created)?;
        Ok(workspace)
    }

    fn stop(&mut self, id: &str) -> Result<Workspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
        if workspace.state == WorkspaceState::AwaitingDestroy {
            return Err(WorkspaceError::invalid(format!(
                "workspace {} is awaiting destroy",
                workspace.id
            )));
        }
        if !workspace.path.exists() {
            return Err(WorkspaceError::invalid(format!(
                "workspace {} has no worktree at {}",
                workspace.id,
                workspace.path.display()
            )));
        }
        workspace.state = WorkspaceState::Stopped;
        self.save(&workspace)?;
        Ok(workspace)
    }

    fn reset(&mut self, id: &str) -> Result<Workspace, WorkspaceError> {
        let workspace = self.find(id)?;
        if workspace.state == WorkspaceState::AwaitingDestroy {
            return Err(WorkspaceError::invalid(format!(
                "workspace {} is awaiting destroy",
                workspace.id
            )));
        }
        git::stdout(
            &workspace.path,
            &["reset", "--hard", &workspace.base_commit],
        )?;
        git::stdout(&workspace.path, &["clean", "-fd"])?;
        Ok(workspace)
    }

    fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError> {
        let workspace = self.find(id)?;
        self.remove_worktree(&workspace)?;
        self.delete_record(&workspace)?;
        self.append_lifecycle(&workspace, WorktreeLifecycleAction::Destroyed)?;
        Ok(())
    }

    fn list(&self) -> Result<Vec<Workspace>, WorkspaceError> {
        let root = self.data_dir.join("records");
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
                let raw = fs::read_to_string(&path)
                    .map_err(|source| WorkspaceError::io(&path, source))?;
                let workspace: Workspace = serde_json::from_str(&raw).map_err(|err| {
                    WorkspaceError::invalid(format!(
                        "record {} is not a workspace: {err}",
                        path.display()
                    ))
                })?;
                workspaces.push(workspace);
            }
        }
        workspaces.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(workspaces)
    }
}

fn validate_spec(spec: &WorkspaceSpec) -> Result<(), WorkspaceError> {
    require_segment("card_id", &spec.card_id)?;
    require_segment("slug", &spec.slug)?;
    require_segment("repo_id", &spec.repo_id)?;
    if spec.base_commit.is_empty() || spec.base_commit.chars().any(char::is_whitespace) {
        return Err(WorkspaceError::invalid(
            "base_commit must be a non-empty rev with no whitespace",
        ));
    }
    if !spec.repo_path.is_dir() {
        return Err(WorkspaceError::invalid(format!(
            "repo {} is not a directory",
            spec.repo_path.display()
        )));
    }
    let branch = preferred_branch(&spec.card_id, &spec.slug);
    if !git::exited_zero(None, &["check-ref-format", &format!("refs/heads/{branch}")])? {
        return Err(WorkspaceError::invalid(format!(
            "branch `{branch}` is not a valid git ref"
        )));
    }
    Ok(())
}

fn require_segment(kind: &str, value: &str) -> Result<(), WorkspaceError> {
    let forbidden = ['/', '\\', '\0', ' ', '\n', '\r', '\t'];
    let ok = !value.is_empty()
        && value != "."
        && value != ".."
        && !value.chars().any(|ch| forbidden.contains(&ch));
    if ok {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(format!(
            "{kind} `{value}` cannot be used in a workspace path or branch"
        )))
    }
}

fn preferred_branch(card_id: &str, slug: &str) -> String {
    format!("jarvis/{card_id}-{slug}")
}

fn resolve_commit(repo: &Path, rev: &str) -> Result<String, WorkspaceError> {
    let spec = format!("{rev}^{{commit}}");
    let sha = git::stdout(repo, &["rev-parse", "--verify", &spec])?;
    if sha.len() == 40 && sha.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(sha)
    } else {
        Err(WorkspaceError::invalid(format!(
            "base commit `{rev}` did not resolve to a commit"
        )))
    }
}

fn allocate_branch(repo: &Path, card_id: &str, slug: &str) -> Result<String, WorkspaceError> {
    let base = preferred_branch(card_id, slug);
    if !branch_taken(repo, &base)? {
        return Ok(base);
    }
    for suffix in 2..10_000 {
        let candidate = format!("{base}-{suffix}");
        if !branch_taken(repo, &candidate)? {
            return Ok(candidate);
        }
    }
    Err(WorkspaceError::invalid(format!(
        "no free branch name for {base}"
    )))
}

fn branch_taken(repo: &Path, branch: &str) -> Result<bool, WorkspaceError> {
    Ok(local_branch_exists(repo, branch)? || remote_branch_exists(repo, branch)?)
}

fn local_branch_exists(repo: &Path, branch: &str) -> Result<bool, WorkspaceError> {
    let reference = format!("refs/heads/{branch}");
    git::exited_zero(Some(repo), &["show-ref", "--verify", "--quiet", &reference])
}

fn remote_branch_exists(repo: &Path, branch: &str) -> Result<bool, WorkspaceError> {
    let remotes = git::stdout(repo, &["remote"])?;
    let want = format!("refs/heads/{branch}");
    for remote in remotes.split_whitespace() {
        let listed = git::stdout(repo, &["ls-remote", "--heads", remote, &want])?;
        if listed.lines().any(|line| ref_line_is(line, &want)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ref_line_is(line: &str, want: &str) -> bool {
    let mut parts = line.split_whitespace();
    let Some(_sha) = parts.next() else {
        return false;
    };
    let Some(reference) = parts.next() else {
        return false;
    };
    reference == want && parts.next().is_none()
}

fn create_worktree(
    repo: &Path,
    branch: &str,
    path: &Path,
    base: &str,
) -> Result<(), WorkspaceError> {
    let path_str = git::utf8_path(path)?;
    git::stdout(repo, &["worktree", "add", "-b", branch, &path_str, base])?;
    let head = git::stdout(path, &["rev-parse", "HEAD"])?;
    if head == base {
        return Ok(());
    }
    let _ = git::stdout(repo, &["worktree", "remove", "--force", &path_str]);
    let _ = git::stdout(repo, &["branch", "-D", branch]);
    Err(WorkspaceError::invalid(format!(
        "worktree HEAD {head} is not base commit {base}"
    )))
}

fn worktree_matches(workspace: &Workspace) -> Result<bool, WorkspaceError> {
    if !workspace.path.join(".git").exists() {
        return Ok(false);
    }
    let inside = git::stdout(&workspace.path, &["rev-parse", "--is-inside-work-tree"])?;
    if inside != "true" {
        return Ok(false);
    }
    let branch = git::stdout(&workspace.path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    Ok(branch == workspace.branch)
}

fn capture_artifacts(workspace: &Workspace) -> Result<(String, String, String), WorkspaceError> {
    if !workspace.path.exists() {
        let missing = "worktree missing\n".to_string();
        return Ok((missing.clone(), missing.clone(), missing));
    }
    let head = git::stdout(&workspace.path, &["rev-parse", "HEAD"])?;
    let status = git::stdout(&workspace.path, &["status", "--porcelain"])?;
    let diffstat = git::stdout(&workspace.path, &["diff", "--stat", &workspace.base_commit])?;
    Ok((
        format!("{head}\n"),
        text_or_clean(&status),
        text_or_clean(&diffstat),
    ))
}

fn text_or_clean(text: &str) -> String {
    if text.is_empty() {
        "clean\n".to_string()
    } else {
        format!("{text}\n")
    }
}

fn rollback_worktree(repo: &Path, branch: &str, path: &Path) {
    if path.exists() {
        if let Ok(path_str) = git::utf8_path(path) {
            let _ = git::stdout(repo, &["worktree", "remove", "--force", &path_str]);
        }
    }
    let _ = git::stdout(repo, &["worktree", "prune"]);
    if let Ok(true) = local_branch_exists(repo, branch) {
        let _ = git::stdout(repo, &["branch", "-D", branch]);
    }
}

fn write_text(path: &Path, body: &str) -> Result<(), WorkspaceError> {
    fs::write(path, body).map_err(|source| WorkspaceError::io(path, source))
}

fn parse_lifecycle(raw: &str) -> Result<Vec<WorktreeLifecycleEvent>, WorkspaceError> {
    let mut events: Vec<WorktreeLifecycleEvent> = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let event: WorktreeLifecycleEvent = serde_json::from_str(line).map_err(|err| {
            WorkspaceError::invalid(format!("lifecycle line {}: {err}", index + 1))
        })?;
        if let Some(previous) = events.last() {
            if event.seq <= previous.seq {
                return Err(WorkspaceError::invalid(format!(
                    "lifecycle line {} has seq {} which does not increase",
                    index + 1,
                    event.seq
                )));
            }
        }
        events.push(event);
    }
    Ok(events)
}

fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn repo_matches(recorded: &Path, asked: &Path) -> bool {
    same_path(recorded, asked)
}

struct ListedWorktree {
    path: PathBuf,
    branch: Option<String>,
}

fn list_worktrees(repo: &Path) -> Result<Vec<ListedWorktree>, WorkspaceError> {
    let raw = git::stdout(repo, &["worktree", "list", "--porcelain"])?;
    let mut listed = Vec::new();
    let mut path = None;
    let mut branch = None;
    for line in raw.lines() {
        if line.is_empty() {
            push_listed(&mut listed, &mut path, &mut branch);
            continue;
        }
        if let Some(rest) = line.strip_prefix("worktree ") {
            push_listed(&mut listed, &mut path, &mut branch);
            path = Some(PathBuf::from(rest));
        } else if let Some(rest) = line.strip_prefix("branch ") {
            branch = rest.strip_prefix("refs/heads/").map(str::to_string);
        }
    }
    push_listed(&mut listed, &mut path, &mut branch);
    Ok(listed)
}

fn push_listed(
    listed: &mut Vec<ListedWorktree>,
    path: &mut Option<PathBuf>,
    branch: &mut Option<String>,
) {
    if let Some(path) = path.take() {
        listed.push(ListedWorktree {
            path,
            branch: branch.take(),
        });
    }
}

fn is_card_branch(branch: &str) -> bool {
    branch.starts_with("jarvis/")
}

fn branch_checked_out(repo: &Path, branch: &str) -> Result<bool, WorkspaceError> {
    Ok(list_worktrees(repo)?
        .iter()
        .any(|item| item.branch.as_deref() == Some(branch)))
}
