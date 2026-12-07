//! Worktree create and cleanup. Each test names its criterion.
//!
//! Repositories are real temporary git repos. Lifecycle lines are provider
//! observations, not board events. `mock` is false and the log has no MOCK label.

use jarvis_workspace::{
    WorkspaceProvider, WorkspaceSpec, WorkspaceState, WorktreeDisposition, WorktreeLifecycleAction,
    WorktreeProvider, WORKTREE_RETENTION_MS,
};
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
        let path = std::env::temp_dir().join(format!("jarvis-wt-life-{}-{n}", std::process::id()));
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

fn branch_exists(repo: &Path, branch: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .status()
        .unwrap()
        .success()
}

fn worktree_count(repo: &Path) -> usize {
    git(repo, &["worktree", "list", "--porcelain"])
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count()
}

#[test]
fn fr_7_2_ensure_records_a_created_lifecycle_event_for_a_real_git_worktree() {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut provider = WorktreeProvider::new(root.data());
    let created = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .expect("ensure");

    assert_eq!(created.state, WorkspaceState::Running);
    assert!(!created.mock);
    assert_eq!(created.label, None);
    assert_eq!(git_rev_parse(&created.path, &["HEAD"]), base);
    assert_eq!(worktree_count(&repo), 2, "main checkout plus one card");

    let events = provider.lifecycle().expect("lifecycle");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].seq, 1);
    assert_eq!(events[0].action, WorktreeLifecycleAction::Created);
    assert_eq!(events[0].workspace_id, "R/c42");
    assert_eq!(events[0].branch, "jarvis/c42-fix-login");
    assert!(!events[0].mock);

    let second = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .expect("attach");
    assert_eq!(second.path, created.path);
    assert_eq!(second.branch, created.branch);
    assert_eq!(
        worktree_count(&repo),
        2,
        "attach does not create a second worktree"
    );
    let events = provider.lifecycle().expect("lifecycle after attach");
    assert_eq!(events[1].action, WorktreeLifecycleAction::Attached);
    assert_eq!(events[1].seq, 2);

    let raw = fs::read_to_string(root.data().join("worktree-lifecycle.jsonl")).unwrap();
    assert!(!raw.contains("MOCK"), "{raw}");
}

#[test]
fn when_recording_the_new_worktree_fails_ensure_removes_the_worktree_and_the_branch() {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    fs::create_dir_all(root.data()).unwrap();
    fs::write(root.data().join("records"), "not a directory\n").unwrap();

    let mut provider = WorktreeProvider::new(root.data());
    let err = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .expect_err("save must fail");
    let message = err.to_string();
    assert!(
        message.contains("records"),
        "error names the blocked record path: {message}"
    );

    let card = root.data().join("worktrees").join("R").join("c42");
    assert!(!card.exists(), "failed create removed the worktree");
    assert!(
        !branch_exists(&repo, "jarvis/c42-fix-login"),
        "failed create removed the branch"
    );
    assert_eq!(worktree_count(&repo), 1, "only the main checkout remains");
    assert_eq!(git_rev_parse(&repo, &["refs/heads/main"]), base);
    assert!(provider.lifecycle().expect("lifecycle").is_empty());
}

#[test]
fn fr_7_6_merged_or_dropped_archives_head_status_and_diffstat_then_destroys_the_worktree_after_retention(
) {
    assert_eq!(WORKTREE_RETENTION_MS, 86_400_000);

    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut defaults = WorktreeProvider::new(root.data().join("default"));
    assert_eq!(defaults.retention_ms(), WORKTREE_RETENTION_MS);
    let sample = defaults
        .ensure(&spec(&repo, &base, "sample", "hold", "R"))
        .unwrap();
    let archived_default = defaults
        .archive_for_disposal(&sample.id, WorktreeDisposition::Merged, 1_000)
        .unwrap();
    assert_eq!(
        archived_default.destroy_after_ms,
        Some(1_000 + WORKTREE_RETENTION_MS)
    );
    assert!(defaults
        .reap(1_000 + WORKTREE_RETENTION_MS - 1)
        .unwrap()
        .is_empty());
    assert!(sample.path.exists(), "retention keeps the worktree");

    let mut provider = WorktreeProvider::new(root.data().join("short")).with_retention(1_000);
    let merged = provider
        .ensure(&spec(&repo, &base, "merged", "ship", "R"))
        .unwrap();
    let dropped = provider
        .ensure(&spec(&repo, &base, "dropped", "abandon", "R"))
        .unwrap();
    let running = provider
        .ensure(&spec(&repo, &base, "running", "stay", "R"))
        .unwrap();
    fs::write(merged.path.join("README"), "merged change\n").unwrap();
    fs::write(dropped.path.join("README"), "dropped change\n").unwrap();
    let merged_head = git_rev_parse(&merged.path, &["HEAD"]);
    let dropped_head = git_rev_parse(&dropped.path, &["HEAD"]);

    let merged = provider
        .archive_for_disposal(&merged.id, WorktreeDisposition::Merged, 5_000)
        .unwrap();
    let dropped = provider
        .archive_for_disposal(&dropped.id, WorktreeDisposition::Dropped, 5_000)
        .unwrap();
    assert_eq!(merged.state, WorkspaceState::AwaitingDestroy);
    assert_eq!(dropped.state, WorkspaceState::AwaitingDestroy);
    assert_eq!(merged.disposition, Some(WorktreeDisposition::Merged));
    assert_eq!(dropped.disposition, Some(WorktreeDisposition::Dropped));
    assert_eq!(merged.destroy_after_ms, Some(6_000));
    assert_eq!(dropped.destroy_after_ms, Some(6_000));
    assert!(merged.path.exists());
    assert!(dropped.path.exists());

    for (card, head) in [("merged", &merged_head), ("dropped", &dropped_head)] {
        let dir = provider
            .list()
            .unwrap()
            .into_iter()
            .find(|workspace| workspace.card_id == card)
            .unwrap()
            .archive_path
            .unwrap();
        let tree = fs::read_to_string(dir.join("head.txt")).unwrap()
            + &fs::read_to_string(dir.join("status.txt")).unwrap()
            + &fs::read_to_string(dir.join("diffstat.txt")).unwrap()
            + &fs::read_to_string(dir.join("record.json")).unwrap();
        assert!(!tree.contains("MOCK"), "{tree}");
        assert_eq!(
            fs::read_to_string(dir.join("head.txt")).unwrap().trim(),
            head.as_str()
        );
        assert!(
            fs::read_to_string(dir.join("status.txt"))
                .unwrap()
                .contains("README"),
            "status names the dirty file"
        );
        assert!(
            fs::read_to_string(dir.join("diffstat.txt"))
                .unwrap()
                .contains("README"),
            "diffstat names the dirty file"
        );
        assert!(dir.join("record.json").is_file());
    }

    let again = provider
        .archive_for_disposal(&merged.id, WorktreeDisposition::Dropped, 9_000)
        .unwrap();
    assert_eq!(again.destroy_after_ms, Some(6_000));
    assert_eq!(again.disposition, Some(WorktreeDisposition::Merged));

    assert!(provider.reap(5_999).unwrap().is_empty());
    assert_eq!(provider.list().unwrap().len(), 3);
    assert!(merged.path.exists());

    let reaped = provider.reap(6_000).unwrap();
    let ids: Vec<_> = reaped.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["R/dropped", "R/merged"]);
    assert!(!merged.path.exists());
    assert!(!dropped.path.exists());
    assert!(!branch_exists(&repo, "jarvis/merged-ship"));
    assert!(!branch_exists(&repo, "jarvis/dropped-abandon"));
    assert!(running.path.is_dir());
    assert!(branch_exists(&repo, "jarvis/running-stay"));
    for item in &reaped {
        assert!(item.archive_path.join("head.txt").is_file());
        assert!(item.archive_path.join("diffstat.txt").is_file());
    }
    let left = provider.list().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, running.id);
    assert_eq!(left[0].state, WorkspaceState::Running);

    let actions: Vec<_> = provider
        .lifecycle()
        .unwrap()
        .into_iter()
        .map(|event| event.action)
        .collect();
    assert!(actions.contains(&WorktreeLifecycleAction::Created));
    assert!(actions.contains(&WorktreeLifecycleAction::Archived));
    assert!(actions.contains(&WorktreeLifecycleAction::Reaped));
    let raw =
        fs::read_to_string(root.data().join("short").join("worktree-lifecycle.jsonl")).unwrap();
    assert!(!raw.contains("MOCK"), "{raw}");
    assert!(raw.contains("\"mock\":false"), "{raw}");
}

#[test]
fn ensure_on_an_archived_worktree_does_not_resurrect_it_or_reset_the_retention_clock() {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut provider = WorktreeProvider::new(root.data()).with_retention(1_000);
    let created = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .unwrap();
    let archived = provider
        .archive_for_disposal(&created.id, WorktreeDisposition::Merged, 5_000)
        .unwrap();
    let again = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .unwrap();
    assert_eq!(again.state, WorkspaceState::AwaitingDestroy);
    assert_eq!(again.destroy_after_ms, archived.destroy_after_ms);
    assert_eq!(again.disposition, Some(WorktreeDisposition::Merged));
    assert_eq!(worktree_count(&repo), 2);
    let archived_events = provider
        .lifecycle()
        .unwrap()
        .into_iter()
        .filter(|event| event.action == WorktreeLifecycleAction::Archived)
        .count();
    assert_eq!(archived_events, 1);
    let err = provider.stop(&created.id).expect_err("stop");
    assert!(err.to_string().contains("awaiting destroy"), "{err}");
    let err = provider.reset(&created.id).expect_err("reset");
    assert!(err.to_string().contains("awaiting destroy"), "{err}");
}

#[test]
fn cleanup_prunes_a_deleted_worktree_registration_and_removes_unrecorded_worktrees_under_the_data_dir(
) {
    let root = TempRoot::new();
    let repo = root.repo();
    let base = init_repo(&repo);
    let mut provider = WorktreeProvider::new(root.data());
    let created = provider
        .ensure(&spec(&repo, &base, "c42", "fix-login", "R"))
        .unwrap();
    fs::remove_dir_all(&created.path).unwrap();
    let listed = git(&repo, &["worktree", "list", "--porcelain"]);
    assert!(
        listed.contains(created.path.to_str().unwrap()),
        "git still registers the missing worktree before cleanup:\n{listed}"
    );

    let kept = provider
        .ensure(&spec(&repo, &base, "keep", "stay", "R"))
        .unwrap();
    let kept_archived = provider
        .archive_for_disposal(&kept.id, WorktreeDisposition::Dropped, 1)
        .unwrap();
    fs::remove_dir_all(&kept.path).unwrap();

    let ghost = root.data().join("worktrees").join("R").join("ghost");
    fs::create_dir_all(ghost.parent().unwrap()).unwrap();
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "jarvis/ghost-orphan",
            ghost.to_str().unwrap(),
            &base,
        ],
    );

    let report = provider.cleanup(&repo).unwrap();
    assert_eq!(report.pruned_records, vec![created.id.clone()]);
    assert!(
        report
            .removed_unrecorded
            .iter()
            .any(|path| path.ends_with("ghost")),
        "{:?}",
        report.removed_unrecorded
    );
    assert!(!created.path.exists());
    assert!(!branch_exists(&repo, "jarvis/c42-fix-login"));
    assert!(!ghost.exists());
    assert!(!branch_exists(&repo, "jarvis/ghost-orphan"));
    assert!(
        branch_exists(&repo, &kept_archived.branch),
        "a dropped worktree keeps its branch until reap"
    );
    let left = provider.list().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, kept.id);
    assert_eq!(left[0].state, WorkspaceState::AwaitingDestroy);
    let after = git(&repo, &["worktree", "list", "--porcelain"]);
    assert!(
        !after.contains(created.path.to_str().unwrap()),
        "cleanup pruned the missing registration:\n{after}"
    );
    assert!(
        !after.contains(ghost.to_str().unwrap()),
        "cleanup removed the unrecorded worktree:\n{after}"
    );
}

#[test]
fn archive_of_an_unknown_workspace_is_not_found() {
    let root = TempRoot::new();
    let mut provider = WorktreeProvider::new(root.data());
    let err = provider
        .archive_for_disposal("R/missing", WorktreeDisposition::Merged, 1)
        .expect_err("missing");
    assert!(err.to_string().contains("not found"), "{err}");
}
