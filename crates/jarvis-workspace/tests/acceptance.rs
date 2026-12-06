//! Acceptance tests for US-007. Each test name states its criterion.
//!
//! Repositories here are real temporary git repos. `git rev-parse` is run by
//! the test, not taken from the provider's return value.

use jarvis_workspace::{WorkspaceProvider, WorkspaceSpec, WorkspaceState, WorktreeProvider};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("jarvis-ws-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn repo(&self) -> PathBuf {
        self.path.join("repo")
    }

    fn data(&self) -> PathBuf {
        self.path.join("data")
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Jarvis Test")
        .env("GIT_AUTHOR_EMAIL", "jarvis-test@example.com")
        .env("GIT_COMMITTER_NAME", "Jarvis Test")
        .env("GIT_COMMITTER_EMAIL", "jarvis-test@example.com")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|err| panic!("failed to run git {args:?}: {err}"));
    assert!(
        output.status.success(),
        "git -C {} {args:?} failed: {}",
        cwd.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn git_rev_parse(cwd: &Path, args: &[&str]) -> String {
    let mut full = vec!["rev-parse"];
    full.extend_from_slice(args);
    git(cwd, &full)
}

fn init_repo(path: &Path) -> String {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-b", "main"]);
    git(path, &["config", "--local", "user.name", "Jarvis Test"]);
    git(
        path,
        &["config", "--local", "user.email", "jarvis-test@example.com"],
    );
    git(path, &["config", "--local", "commit.gpgsign", "false"]);
    fs::write(path.join("README"), "base\n").unwrap();
    git(path, &["add", "README"]);
    git(path, &["commit", "-m", "base"]);
    let base = git_rev_parse(path, &["HEAD"]);
    assert_eq!(base.len(), 40, "base commit from git rev-parse");
    base
}

fn spec(repo: &Path, base: &str, card_id: &str, slug: &str, repo_id: &str) -> WorkspaceSpec {
    WorkspaceSpec {
        card_id: card_id.to_string(),
        slug: slug.to_string(),
        repo_id: repo_id.to_string(),
        repo_path: repo.to_path_buf(),
        base_commit: base.to_string(),
    }
}

#[test]
fn new_crate_jarvis_workspace_with_trait_workspace_provider_ensure_stop_reset_destroy_list_and_worktree_provider_implementation(
) {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut provider = WorktreeProvider::new(root.data());
    let provider: &mut dyn WorkspaceProvider = &mut provider;
    let spec = spec(&repo, &base, "c-trait", "provider-shape", "shape");

    let created = provider.ensure(&spec).expect("ensure");
    assert_eq!(created.state, WorkspaceState::Running);
    assert_eq!(provider.list().expect("list"), vec![created.clone()]);

    let readme = created.path.join("README");
    let original = fs::read_to_string(&readme).unwrap();
    fs::write(&readme, "changed\n").unwrap();
    fs::write(created.path.join("untracked.txt"), "nope\n").unwrap();
    let reset = provider.reset(&created.id).expect("reset");
    assert_eq!(reset.base_commit, base);
    assert_eq!(fs::read_to_string(&readme).unwrap(), original);
    assert!(!created.path.join("untracked.txt").exists());
    assert_eq!(git_rev_parse(&created.path, &["HEAD"]), base);

    let stopped = provider.stop(&created.id).expect("stop");
    assert_eq!(stopped.state, WorkspaceState::Stopped);
    assert!(created.path.is_dir());
    assert_eq!(
        provider.list().expect("list after stop")[0].state,
        WorkspaceState::Stopped
    );

    provider.destroy(&created.id).expect("destroy");
    assert!(!created.path.exists());
    assert!(provider.list().expect("list after destroy").is_empty());
    let branch = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            "refs/heads/jarvis/c-trait-provider-shape",
        ])
        .status()
        .unwrap();
    assert!(!branch.success(), "destroy removes the card branch");
    assert_eq!(git_rev_parse(&repo, &["refs/heads/main"]), base);
}

#[test]
fn given_card_c42_with_slug_fix_login_on_repo_r_at_base_commit_b_when_ensure_runs_then_a_worktree_exists_at_data_worktrees_r_c42_on_branch_jarvis_c42_fix_login_whose_parent_commit_is_b(
) {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut provider = WorktreeProvider::new(root.data());
    let workspace = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .expect("ensure");

    let expected = root.data().join("worktrees").join("R").join("c42");
    assert_eq!(workspace.path, expected);
    assert!(expected.is_dir(), "worktree directory exists");
    let gitdir = fs::read_to_string(expected.join(".git")).expect("linked worktree .git file");
    assert!(
        gitdir.starts_with("gitdir:"),
        "path is a linked git worktree, not a copy: {gitdir}"
    );

    assert_eq!(workspace.branch, "jarvis/c42-fix-login");
    assert_eq!(
        git_rev_parse(&expected, &["--abbrev-ref", "HEAD"]),
        "jarvis/c42-fix-login"
    );

    // Prove the parent commit with git rev-parse. The branch is created at B,
    // so the worktree HEAD and the branch ref both resolve to B.
    let parent_commit = git_rev_parse(&expected, &["HEAD"]);
    assert_eq!(parent_commit, base, "git rev-parse HEAD is base commit B");
    assert_eq!(
        git_rev_parse(&repo, &["refs/heads/jarvis/c42-fix-login"]),
        base,
        "git rev-parse of the branch ref is base commit B"
    );
    assert_eq!(workspace.base_commit, base);
}

#[test]
fn given_ensure_runs_twice_then_the_second_call_returns_the_same_workspace_without_error() {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut provider = WorktreeProvider::new(root.data());
    let spec = spec(&repo, &base, "c42", "fix-login", "R");

    let first = provider.ensure(&spec).expect("first ensure");
    let second = provider.ensure(&spec).expect("second ensure");

    assert_eq!(second, first);
    assert_eq!(second.path, first.path);
    assert_eq!(second.branch, first.branch);
    assert_eq!(second.base_commit, first.base_commit);
    let listed = git(&repo, &["worktree", "list", "--porcelain"]);
    let worktrees = listed
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count();
    assert_eq!(
        worktrees, 2,
        "main checkout plus one card worktree:\n{listed}"
    );
}

#[test]
fn given_the_branch_name_already_exists_on_the_remote_when_ensure_runs_then_it_appends_2_and_records_the_final_name(
) {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let remote = root.path.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "-b", "main"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().expect("utf-8")],
    );
    git(
        &repo,
        &["push", "origin", "HEAD:refs/heads/jarvis/c42-fix-login"],
    );
    let remote_refs = git(
        &repo,
        &[
            "ls-remote",
            "--heads",
            "origin",
            "refs/heads/jarvis/c42-fix-login",
        ],
    );
    assert!(
        remote_refs.contains("refs/heads/jarvis/c42-fix-login"),
        "colliding branch was pushed before ensure: {remote_refs}"
    );

    let mut provider = WorktreeProvider::new(root.data());
    let workspace = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .expect("ensure");

    assert_eq!(workspace.branch, "jarvis/c42-fix-login-2");
    assert_eq!(
        git_rev_parse(&workspace.path, &["--abbrev-ref", "HEAD"]),
        "jarvis/c42-fix-login-2"
    );
    assert_eq!(git_rev_parse(&workspace.path, &["HEAD"]), base);

    let recorded = WorktreeProvider::new(root.data())
        .list()
        .expect("recorded workspaces");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].branch, "jarvis/c42-fix-login-2");
    assert_eq!(recorded[0], workspace);
}
