//! Git worktree per card.
//!
//! `ensure` puts the card at `<data>/worktrees/<repo_id>/<card_id>` on
//! `jarvis/<card_id>-<slug>`, created from the requested base commit.
//! When that branch name is already on a remote, the suffix `-2`, then `-3`,
//! and so on is used, and the chosen name is what gets recorded.

use crate::git;
use crate::{Workspace, WorkspaceError, WorkspaceProvider, WorkspaceSpec, WorkspaceState};
use std::fs;
use std::path::{Path, PathBuf};

/// Local git-worktree supervisor. Records live under `<data>/records`.
#[derive(Debug, Clone)]
pub struct WorktreeProvider {
    data_dir: PathBuf,
}

impl WorktreeProvider {
    /// `data_dir` is the `<data>` root. Worktrees are created under `<data>/worktrees`.
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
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
}

impl WorkspaceProvider for WorktreeProvider {
    fn ensure(&mut self, spec: &WorkspaceSpec) -> Result<Workspace, WorkspaceError> {
        validate_spec(spec)?;
        let path = self.worktree_path(&spec.repo_id, &spec.card_id);

        if let Some(existing) = self.load(&spec.repo_id, &spec.card_id)? {
            if existing.path == path && worktree_matches(&existing)? {
                let mut workspace = existing;
                workspace.state = WorkspaceState::Running;
                self.save(&workspace)?;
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
            path,
            branch,
            base_commit: base,
            repo_path: spec.repo_path.clone(),
            state: WorkspaceState::Running,
            provider: None,
            mock: false,
            label: None,
        };
        self.save(&workspace)?;
        Ok(workspace)
    }

    fn stop(&mut self, id: &str) -> Result<Workspace, WorkspaceError> {
        let mut workspace = self.find(id)?;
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
        git::stdout(
            &workspace.path,
            &["reset", "--hard", &workspace.base_commit],
        )?;
        git::stdout(&workspace.path, &["clean", "-fd"])?;
        Ok(workspace)
    }

    fn destroy(&mut self, id: &str) -> Result<(), WorkspaceError> {
        let workspace = self.find(id)?;
        if workspace.path.exists() {
            let path = git::utf8_path(&workspace.path)?;
            git::stdout(
                &workspace.repo_path,
                &["worktree", "remove", "--force", &path],
            )?;
        }
        if local_branch_exists(&workspace.repo_path, &workspace.branch)? {
            git::stdout(&workspace.repo_path, &["branch", "-D", &workspace.branch])?;
        }
        self.delete_record(&workspace)?;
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
