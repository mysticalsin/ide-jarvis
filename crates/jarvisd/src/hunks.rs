//! Structured hunks from a unified diff `git` already produced.
//!
//! RUST_AND_SPEED.md allows a Rust differ only after a benchmark in this repo
//! shows the gain. No such benchmark exists, so this module does not compute
//! a diff. It splits the unified text into files and hunks for FR-1.4.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffFile {
    pub path: String,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffHunk {
    pub id: String,
    pub header: String,
    pub body: String,
}

/// Split `text` into files. Hunk ids are `{path}#{n}` starting at 1.
pub(crate) fn parse_unified_diff(text: &str) -> Vec<DiffFile> {
    let mut files: Vec<DiffFile> = Vec::new();
    let mut current: Option<DiffFile> = None;
    let mut hunk: Option<DiffHunk> = None;
    let mut index = 0u32;

    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if let Some(path) = path_from_header(trimmed) {
            flush_hunk(&mut hunk, &mut current);
            if let Some(file) = current.take() {
                files.push(finish_file(file));
            }
            index = 0;
            current = Some(DiffFile {
                path,
                hunks: Vec::new(),
            });
            continue;
        }
        if trimmed.starts_with("@@") {
            flush_hunk(&mut hunk, &mut current);
            index += 1;
            let path = current
                .as_ref()
                .map(|file| file.path.as_str())
                .unwrap_or("unknown");
            hunk = Some(DiffHunk {
                id: format!("{path}#{index}"),
                header: trimmed.to_owned(),
                body: String::new(),
            });
            continue;
        }
        if let Some(open) = hunk.as_mut() {
            if is_hunk_line(trimmed) {
                open.body.push_str(line);
            }
        }
    }
    flush_hunk(&mut hunk, &mut current);
    if let Some(file) = current.take() {
        files.push(finish_file(file));
    }
    files
}

fn flush_hunk(hunk: &mut Option<DiffHunk>, current: &mut Option<DiffFile>) {
    if let Some(open) = hunk.take() {
        if let Some(file) = current.as_mut() {
            file.hunks.push(open);
        }
    }
}

/// A file header with no `@@` hunk (a binary note, for example) is still one
/// reviewable hunk so accept / reject / comment have a target.
fn finish_file(mut file: DiffFile) -> DiffFile {
    if file.hunks.is_empty() {
        file.hunks.push(DiffHunk {
            id: format!("{}#1", file.path),
            header: "@@".to_owned(),
            body: String::new(),
        });
    }
    file
}

fn is_hunk_line(line: &str) -> bool {
    line.starts_with('+')
        || line.starts_with('-')
        || line.starts_with(' ')
        || line.starts_with('\\')
        || line.is_empty()
}

fn path_from_header(line: &str) -> Option<String> {
    let rest = line.strip_prefix("diff --git ")?;
    let marker = if rest.contains(" \"b/") {
        " \"b/"
    } else {
        " b/"
    };
    let idx = rest.rfind(marker)?;
    let mut path = rest[idx + marker.len()..].trim();
    if let Some(stripped) = path.strip_suffix('"') {
        path = stripped;
    }
    if path.is_empty() {
        None
    } else {
        Some(path.to_owned())
    }
}

/// Turn an untracked file into one unified hunk so the review parser sees it.
pub(crate) fn append_untracked(text: &mut String, name: &str, body: &str) {
    text.push_str(&format!("diff --git a/{name} b/{name}\n"));
    text.push_str("new file mode 100644\n");
    text.push_str("--- /dev/null\n");
    text.push_str(&format!("+++ b/{name}\n"));
    if body.is_empty() {
        text.push_str("@@ -0,0 +0,0 @@\n");
        return;
    }
    let lines: Vec<&str> = body
        .split_inclusive('\n')
        .map(|line| line.trim_end_matches(['\n', '\r']))
        .collect();
    let count = lines.len();
    text.push_str(&format!("@@ -0,0 +1,{count} @@\n"));
    for line in lines {
        text.push('+');
        text.push_str(line);
        text.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FR-1.4: every agent change is a multi-file diff with one entry per hunk.
    #[test]
    fn fr_1_4_multi_file_diff_lists_each_file_and_hunk() {
        let text = "\
diff --git a/src/a.ts b/src/a.ts
--- a/src/a.ts
+++ b/src/a.ts
@@ -1 +1,2 @@
-old
+new
+extra
@@ -10 +11 @@
 context
-drop
+keep
diff --git a/src/b.ts b/src/b.ts
--- /dev/null
+++ b/src/b.ts
@@ -0,0 +1 @@
+only
";
        let files = parse_unified_diff(text);
        assert_eq!(files.len(), 2, "two files");
        assert_eq!(files[0].path, "src/a.ts");
        assert_eq!(files[0].hunks.len(), 2, "two hunks in the first file");
        assert_eq!(files[0].hunks[0].id, "src/a.ts#1");
        assert_eq!(files[0].hunks[1].id, "src/a.ts#2");
        assert!(files[0].hunks[0].body.contains("+new"));
        assert!(
            !files[0].hunks[0].body.contains("+++"),
            "headers stay out of the hunk"
        );
        assert_eq!(files[1].path, "src/b.ts");
        assert_eq!(files[1].hunks[0].id, "src/b.ts#1");
        assert!(files[1].hunks[0].body.contains("+only"));
    }

    #[test]
    fn untracked_file_becomes_one_added_hunk() {
        let mut text = String::new();
        append_untracked(&mut text, "agent-wrote.txt", "from the agent\n");
        let files = parse_unified_diff(&text);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "agent-wrote.txt");
        assert_eq!(files[0].hunks.len(), 1);
        assert!(files[0].hunks[0].body.contains("+from the agent"));
        assert!(text.contains("from the agent"));
    }
}
