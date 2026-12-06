//! Git diff against a base commit, using the workspace git runner.

use jarvis_workspace::{diff_against_base, DiffLineKind, DiffStatus};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn git_diff_against_the_base_commit_lists_added_removed_and_untracked_lines() {
    let root = std::env::temp_dir().join(format!("jarvis-review-diff-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let repo = root.join("repo");
    let base = init_repo(&repo);

    fs::write(repo.join("README"), "changed\n").unwrap();
    fs::write(repo.join("notes.txt"), "review me\n").unwrap();
    fs::write(repo.join("blob.bin"), [0u8, 1, 2, 255]).unwrap();

    let diff = diff_against_base(&repo, &base).expect("git diff");
    assert_eq!(diff.base_commit, base);
    assert_eq!(diff.head_sha, base, "uncommitted edits do not move HEAD");

    let readme = diff
        .files
        .iter()
        .find(|file| file.path == "README")
        .expect("README");
    assert_eq!(readme.status, DiffStatus::Modified);
    let readme_lines = &readme.hunks[0].lines;
    assert!(readme_lines
        .iter()
        .any(|line| line.kind == DiffLineKind::Del && line.text == "base"));
    assert!(readme_lines
        .iter()
        .any(|line| line.kind == DiffLineKind::Add && line.text == "changed"));

    let notes = diff
        .files
        .iter()
        .find(|file| file.path == "notes.txt")
        .expect("untracked notes");
    assert_eq!(notes.status, DiffStatus::Added);
    assert!(notes.hunks[0]
        .lines
        .iter()
        .any(|line| line.kind == DiffLineKind::Add && line.text == "review me"));

    let blob = diff
        .files
        .iter()
        .find(|file| file.path == "blob.bin")
        .expect("binary");
    assert_eq!(blob.status, DiffStatus::Binary);
    assert!(blob.hunks.is_empty());

    let _ = fs::remove_dir_all(&root);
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
    let base = git(path, &["rev-parse", "HEAD"]);
    assert_eq!(base.len(), 40);
    base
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
