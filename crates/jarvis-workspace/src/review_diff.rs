//! Read-only diff of a card worktree against its base commit.
//!
//! This uses the crate's existing `git` command runner. It does not call a
//! forge API and it does not write events.

use crate::git;
use crate::WorkspaceError;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

/// Working tree compared with `base_commit`, plus untracked files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDiff {
    pub base_commit: String,
    pub head_sha: String,
    pub files: Vec<DiffFile>,
}

/// One path in the diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFile {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: DiffStatus,
    pub hunks: Vec<DiffHunk>,
}

/// How the path changed relative to the base commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStatus {
    Added,
    Modified,
    Deleted,
    Binary,
}

/// One `@@` hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

/// One line inside a hunk. The sign is `kind`; `text` has no leading `+`, `-`, or space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

/// Unified-diff line kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffLineKind {
    Add,
    Del,
    Context,
}

/// `git diff` of `worktree` against `base_commit`, including untracked files.
///
/// Tracked changes come from `git diff --no-ext-diff --no-color --no-renames`.
/// Untracked paths come from `git ls-files --others --exclude-standard`.
/// The shared git runner trims trailing whitespace on the command output.
pub fn diff_against_base(worktree: &Path, base_commit: &str) -> Result<ReviewDiff, WorkspaceError> {
    let head_sha = git::stdout(worktree, &["rev-parse", "HEAD"])?;
    let patch = git::stdout(
        worktree,
        &[
            "diff",
            "--no-ext-diff",
            "--no-color",
            "--no-renames",
            base_commit,
        ],
    )?;
    let untracked = git::stdout(
        worktree,
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )?;
    let mut files = parse_unified_diff(&patch);
    for name in untracked.split('\0').filter(|name| !name.is_empty()) {
        if !safe_relative(name) || files.iter().any(|file| file.path == name) {
            continue;
        }
        files.push(untracked_file(worktree, name));
    }
    Ok(ReviewDiff {
        base_commit: base_commit.to_owned(),
        head_sha,
        files,
    })
}

fn safe_relative(name: &str) -> bool {
    let path = Path::new(name);
    !name.is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn untracked_file(worktree: &Path, name: &str) -> DiffFile {
    let path = worktree.join(name);
    let bytes = std::fs::read(&path).unwrap_or_default();
    if bytes.contains(&0) {
        return DiffFile {
            path: name.to_owned(),
            old_path: None,
            status: DiffStatus::Binary,
            hunks: Vec::new(),
        };
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return DiffFile {
            path: name.to_owned(),
            old_path: None,
            status: DiffStatus::Binary,
            hunks: Vec::new(),
        };
    };
    let body = text.strip_suffix('\n').unwrap_or(text);
    let lines = if text.is_empty() {
        Vec::new()
    } else {
        body.split('\n')
            .map(|text| DiffLine {
                kind: DiffLineKind::Add,
                text: text.to_owned(),
            })
            .collect()
    };
    let hunks = if lines.is_empty() {
        Vec::new()
    } else {
        vec![DiffHunk {
            header: format!("@@ -0,0 +1,{} @@", lines.len()),
            lines,
        }]
    };
    DiffFile {
        path: name.to_owned(),
        old_path: None,
        status: DiffStatus::Added,
        hunks,
    }
}

pub(crate) fn parse_unified_diff(patch: &str) -> Vec<DiffFile> {
    if patch.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = patch
        .trim_end_matches(['\n', '\r'])
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter(|line| !line.is_empty())
        .collect();
    let mut files = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if !lines[index].starts_with("diff --git ") {
            index += 1;
            continue;
        }
        let Some((old_path, new_path)) = parse_diff_git_header(lines[index]) else {
            index += 1;
            continue;
        };
        index += 1;
        let preamble_start = index;
        while index < lines.len()
            && !lines[index].starts_with("diff --git ")
            && !lines[index].starts_with("@@")
        {
            index += 1;
        }
        let preamble = &lines[preamble_start..index];
        let (status, path, old_path) = classify(preamble, &old_path, &new_path);
        let mut hunks = Vec::new();
        while index < lines.len() && !lines[index].starts_with("diff --git ") {
            if let Some(header) = lines[index].strip_prefix("@@") {
                let header = format!("@@{header}");
                index += 1;
                let mut hunk_lines = Vec::new();
                while index < lines.len()
                    && !lines[index].starts_with("diff --git ")
                    && !lines[index].starts_with("@@")
                {
                    if let Some(line) = classify_line(lines[index]) {
                        hunk_lines.push(line);
                    }
                    index += 1;
                }
                hunks.push(DiffHunk {
                    header,
                    lines: hunk_lines,
                });
            } else {
                index += 1;
            }
        }
        if status == DiffStatus::Binary {
            hunks.clear();
        }
        files.push(DiffFile {
            path,
            old_path,
            status,
            hunks,
        });
    }
    files
}

fn classify(
    preamble: &[&str],
    old_path: &str,
    new_path: &str,
) -> (DiffStatus, String, Option<String>) {
    let binary = preamble
        .iter()
        .any(|line| line.starts_with("Binary files ") || line.starts_with("GIT binary patch"));
    if binary {
        return (DiffStatus::Binary, display_path(new_path, old_path), None);
    }
    let added = preamble
        .iter()
        .any(|line| line.starts_with("new file mode"))
        || preamble.contains(&"--- /dev/null");
    if added {
        return (DiffStatus::Added, display_path(new_path, old_path), None);
    }
    let deleted = preamble
        .iter()
        .any(|line| line.starts_with("deleted file mode"))
        || preamble.contains(&"+++ /dev/null");
    if deleted {
        return (DiffStatus::Deleted, display_path(old_path, new_path), None);
    }
    let old = if old_path != new_path && old_path != "/dev/null" {
        Some(old_path.to_owned())
    } else {
        None
    };
    (DiffStatus::Modified, display_path(new_path, old_path), old)
}

fn display_path(preferred: &str, fallback: &str) -> String {
    let path = if preferred.is_empty() || preferred == "/dev/null" {
        fallback
    } else {
        preferred
    };
    path.strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(path)
        .to_owned()
}

fn classify_line(line: &str) -> Option<DiffLine> {
    if line.starts_with('\\') {
        return None;
    }
    if let Some(text) = line.strip_prefix('+') {
        return Some(DiffLine {
            kind: DiffLineKind::Add,
            text: text.to_owned(),
        });
    }
    if let Some(text) = line.strip_prefix('-') {
        return Some(DiffLine {
            kind: DiffLineKind::Del,
            text: text.to_owned(),
        });
    }
    if let Some(text) = line.strip_prefix(' ') {
        return Some(DiffLine {
            kind: DiffLineKind::Context,
            text: text.to_owned(),
        });
    }
    None
}

fn parse_diff_git_header(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("diff --git ")?;
    let (left, rest) = take_token(rest)?;
    let (right, _) = take_token(rest.trim_start())?;
    Some((strip_side(&left), strip_side(&right)))
}

fn strip_side(token: &str) -> String {
    token
        .strip_prefix("a/")
        .or_else(|| token.strip_prefix("b/"))
        .unwrap_or(token)
        .to_owned()
}

fn take_token(input: &str) -> Option<(String, &str)> {
    if input.is_empty() {
        return None;
    }
    if let Some(rest) = input.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    other => out.push(other),
                }
            } else if ch == '"' {
                return Some((out, chars.as_str()));
            } else {
                out.push(ch);
            }
        }
        return None;
    }
    let end = input.find(' ').unwrap_or(input.len());
    if end == 0 {
        return None;
    }
    Some((input[..end].to_owned(), &input[end..]))
}

#[cfg(test)]
mod tests {
    use super::{parse_unified_diff, DiffLineKind, DiffStatus};

    #[test]
    fn unified_diff_lists_added_and_removed_lines_and_skips_the_no_newline_marker() {
        let patch = "\
diff --git a/README b/README
index 111..222 100644
--- a/README
+++ b/README
@@ -1,2 +1,2 @@
 keep
-base
+changed
\\ No newline at end of file
";
        let files = parse_unified_diff(patch);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "README");
        assert_eq!(files[0].status, DiffStatus::Modified);
        let lines = &files[0].hunks[0].lines;
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines
            .iter()
            .any(|line| line.kind == DiffLineKind::Del && line.text == "base"));
        assert!(lines
            .iter()
            .any(|line| line.kind == DiffLineKind::Add && line.text == "changed"));
        assert!(lines.iter().all(|line| !line.text.contains("No newline")));
    }

    #[test]
    fn a_binary_diff_has_no_hunk_lines() {
        let patch = "\
diff --git a/blob.bin b/blob.bin
index 111..222 100644
Binary files a/blob.bin and b/blob.bin differ
";
        let files = parse_unified_diff(patch);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].status, DiffStatus::Binary);
        assert!(files[0].hunks.is_empty());
    }

    #[test]
    fn a_new_file_and_a_deleted_file_are_classified_from_the_git_headers() {
        let patch = "\
diff --git a/new.txt b/new.txt
new file mode 100644
--- /dev/null
+++ b/new.txt
@@ -0,0 +1 @@
+hello
diff --git a/old.txt b/old.txt
deleted file mode 100644
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-gone
";
        let files = parse_unified_diff(patch);
        assert_eq!(files[0].status, DiffStatus::Added);
        assert_eq!(files[0].path, "new.txt");
        assert_eq!(files[0].hunks[0].lines[0].text, "hello");
        assert_eq!(files[1].status, DiffStatus::Deleted);
        assert_eq!(files[1].path, "old.txt");
        assert_eq!(files[1].hunks[0].lines[0].kind, DiffLineKind::Del);
    }
}
