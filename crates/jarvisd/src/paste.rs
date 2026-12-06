//! Clipboard paste into an idea and, when the clipboard is a spec, a spec file.
//!
//! The board still moves only by events. A paste parses the clipboard, writes
//! a spec file when the text is a document, then the command route appends
//! `idea_captured` and `spec_approved`. A path that is not under
//! `openspec/changes/` or `specs/`, or that contains `..`, is refused before
//! any file or event is written.

use std::path::Path;

use jarvis_events::TaskSize;

/// What a clipboard payload wants the board to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedPaste {
    pub title: String,
    pub slug: String,
    pub spec: Option<SpecDraft>,
}

/// A spec referenced or carried by the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpecDraft {
    pub spec_ref: String,
    /// `specs/{slug}.md` was chosen because the clipboard named no path.
    pub generated: bool,
    pub size: TaskSize,
    pub touched_paths: Vec<String>,
    /// `Some` writes this body. `None` approves a file that is already in the repo.
    pub write_body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MaterializedSpec {
    pub spec_ref: String,
    pub size: TaskSize,
    pub touched_paths: Vec<String>,
    pub wrote: bool,
}

/// Parse clipboard text into a title and an optional spec.
///
/// A single line that is not a spec path is an idea. A markdown document is
/// written under `specs/{slug}.md` unless it names a path. A clipboard that is
/// only a path, `spec:`, and `size:` approves the file already on disk.
pub(crate) fn parse_clipboard(raw: &str) -> Result<ParsedPaste, String> {
    let text = raw.trim().trim_start_matches('\u{feff}');
    if text.is_empty() {
        return Err("clipboard empty".to_owned());
    }
    let lines: Vec<&str> = text.lines().collect();
    let title_at = title_line(&lines);
    let title = title_at
        .map(|idx| heading_or_line(lines[idx]))
        .or_else(|| spec_stem(first_spec_ref(&lines)))
        .filter(|title| !title.is_empty())
        .ok_or_else(|| "missing title".to_owned())?;
    let slug = slug(&title);
    let size = first_size(&lines).unwrap_or(TaskSize::M);
    let touched_paths = jarvis_board::parse_touched_paths(text);
    let explicit = first_spec_ref(&lines);
    // A heading or sentence plus a spec path is a document, even when that
    // sentence is the only prose line and was used as the title.
    let document = is_document(&lines, title_at) || (explicit.is_some() && title_at.is_some());
    let spec = if document {
        let (spec_ref, generated) = match explicit {
            Some(path) => (path.to_owned(), false),
            None => (format!("specs/{slug}.md"), true),
        };
        validate_spec_ref(&spec_ref)?;
        Some(SpecDraft {
            spec_ref,
            generated,
            size,
            touched_paths,
            write_body: Some(normalize_body(text)),
        })
    } else if let Some(path) = explicit {
        validate_spec_ref(path)?;
        Some(SpecDraft {
            spec_ref: path.to_owned(),
            generated: false,
            size,
            touched_paths,
            write_body: None,
        })
    } else {
        None
    };
    Ok(ParsedPaste { title, slug, spec })
}

pub(crate) fn validate_spec_ref(spec_ref: &str) -> Result<(), String> {
    let allowed = spec_ref.starts_with("openspec/changes/") || spec_ref.starts_with("specs/");
    let bad = spec_ref.is_empty()
        || !allowed
        || spec_ref.ends_with('/')
        || spec_ref.contains("//")
        || spec_ref.chars().any(|ch| ch == '\\' || ch == '\0');
    if bad
        || spec_ref
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("spec path must be under openspec/changes/ or specs/".to_owned());
    }
    let rest = spec_ref
        .strip_prefix("openspec/changes/")
        .or_else(|| spec_ref.strip_prefix("specs/"))
        .unwrap_or("");
    if rest.is_empty() {
        return Err("spec path must be under openspec/changes/ or specs/".to_owned());
    }
    Ok(())
}

/// Write a spec document, or read an existing spec file.
pub(crate) fn materialize(repo: &Path, draft: &SpecDraft) -> Result<MaterializedSpec, String> {
    validate_spec_ref(&draft.spec_ref)?;
    if repo.as_os_str().is_empty() || !repo.is_dir() {
        return Err("no repo connected".to_owned());
    }
    let repo_canon = repo
        .canonicalize()
        .map_err(|_| "no repo connected".to_owned())?;
    let dest = repo_canon.join(&draft.spec_ref);
    if !dest.starts_with(&repo_canon) {
        return Err("spec path escapes the repo".to_owned());
    }
    let parent = dest
        .parent()
        .ok_or_else(|| "spec path must be under openspec/changes/ or specs/".to_owned())?;
    std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    let parent_canon = parent.canonicalize().map_err(|err| err.to_string())?;
    if !parent_canon.starts_with(&repo_canon) {
        return Err("spec path escapes the repo".to_owned());
    }
    match &draft.write_body {
        Some(body) => write_body(&dest, body, draft),
        None => read_existing(&dest, draft),
    }
}

fn write_body(dest: &Path, body: &str, draft: &SpecDraft) -> Result<MaterializedSpec, String> {
    let wrote = if dest.is_file() {
        let existing = std::fs::read_to_string(dest).map_err(|err| err.to_string())?;
        if existing != body {
            return Err("spec file already exists".to_owned());
        }
        false
    } else if dest.exists() {
        return Err("spec path is not a file".to_owned());
    } else {
        std::fs::write(dest, body).map_err(|err| err.to_string())?;
        true
    };
    Ok(MaterializedSpec {
        spec_ref: draft.spec_ref.clone(),
        size: draft.size,
        touched_paths: draft.touched_paths.clone(),
        wrote,
    })
}

fn read_existing(dest: &Path, draft: &SpecDraft) -> Result<MaterializedSpec, String> {
    if !dest.is_file() {
        return Err("spec file not found".to_owned());
    }
    let text = std::fs::read_to_string(dest).map_err(|err| err.to_string())?;
    let touched_paths = if draft.touched_paths.is_empty() {
        jarvis_board::parse_touched_paths(&text)
    } else {
        draft.touched_paths.clone()
    };
    Ok(MaterializedSpec {
        spec_ref: draft.spec_ref.clone(),
        size: draft.size,
        touched_paths,
        wrote: false,
    })
}

fn normalize_body(text: &str) -> String {
    let mut body = text.trim().to_owned();
    body.push('\n');
    body
}

fn title_line(lines: &[&str]) -> Option<usize> {
    for (idx, line) in lines.iter().enumerate() {
        if heading_title(line.trim()).is_some() {
            return Some(idx);
        }
    }
    lines.iter().enumerate().find_map(|(idx, line)| {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_meta(trimmed) {
            None
        } else {
            Some(idx)
        }
    })
}

fn heading_or_line(line: &str) -> String {
    let trimmed = line.trim();
    heading_title(trimmed).unwrap_or_else(|| trimmed.to_owned())
}

fn heading_title(trimmed: &str) -> Option<String> {
    let hashes = trimmed.chars().take_while(|ch| *ch == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed[hashes..].trim();
    if rest.is_empty() || rest.eq_ignore_ascii_case("touched-paths") {
        return None;
    }
    Some(rest.to_owned())
}

fn spec_stem(path: Option<&str>) -> Option<String> {
    let path = path?;
    let stem = path.rsplit('/').next().unwrap_or(path);
    let stem = stem.strip_suffix(".md").unwrap_or(stem);
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_owned())
    }
}

fn first_spec_ref<'a>(lines: &[&'a str]) -> Option<&'a str> {
    lines.iter().find_map(|line| spec_token(line.trim()))
}

fn spec_token(trimmed: &str) -> Option<&str> {
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("spec_ref:")
        .or_else(|| lower.strip_prefix("spec:"))
    {
        let value = trimmed[trimmed.len() - rest.len()..].trim();
        return value.split_whitespace().next();
    }
    if bare_spec_path(trimmed) {
        Some(trimmed)
    } else {
        None
    }
}

fn bare_spec_path(trimmed: &str) -> bool {
    !trimmed.is_empty()
        && !trimmed.contains(char::is_whitespace)
        && (trimmed.starts_with("openspec/")
            || trimmed.starts_with("specs/")
            || trimmed.starts_with('/')
            || trimmed.split('/').any(|part| part == ".."))
}

fn first_size(lines: &[&str]) -> Option<TaskSize> {
    lines.iter().find_map(|line| size_token(line.trim()))
}

fn size_token(trimmed: &str) -> Option<TaskSize> {
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower.strip_prefix("size:")?;
    let value = trimmed[trimmed.len() - rest.len()..].trim();
    match value.to_ascii_lowercase().as_str() {
        "s" => Some(TaskSize::S),
        "m" => Some(TaskSize::M),
        "l" => Some(TaskSize::L),
        _ => None,
    }
}

fn is_meta(trimmed: &str) -> bool {
    spec_token(trimmed).is_some() || size_token(trimmed).is_some() || is_touched_header(trimmed)
}

fn is_touched_header(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("touched-paths:") || lower.starts_with("## touched-paths")
}

fn is_document(lines: &[&str], title_idx: Option<usize>) -> bool {
    let mut in_section = false;
    for (idx, line) in lines.iter().enumerate() {
        if Some(idx) == title_idx {
            in_section = false;
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_touched_header(trimmed) {
            in_section = touched_inline(trimmed).is_empty();
            continue;
        }
        if in_section {
            if trimmed.starts_with("#")
                || (trimmed.ends_with(':')
                    && !trimmed.starts_with('-')
                    && !trimmed.starts_with("* "))
            {
                in_section = false;
            } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                continue;
            } else {
                in_section = false;
            }
        }
        if in_section || is_meta(trimmed) {
            continue;
        }
        return true;
    }
    false
}

fn touched_inline(trimmed: &str) -> &str {
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("touched-paths:")
        .or_else(|| lower.strip_prefix("## touched-paths"))
        .unwrap_or("");
    let raw = trimmed[trimmed.len() - rest.len()..].trim();
    raw.trim_start_matches(':').trim()
}

fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "idea".to_owned()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasting_a_single_line_captures_a_title_and_no_spec() {
        let parsed = parse_clipboard("  Clipboard idea  ").expect("parse");
        assert_eq!(parsed.title, "Clipboard idea");
        assert_eq!(parsed.slug, "clipboard-idea");
        assert!(parsed.spec.is_none());
    }

    #[test]
    fn pasting_a_spec_document_targets_specs_slug_with_size_and_touched_paths() {
        let text = "# Paste spec\nsize: L\n\ntouched-paths:\n- src/paste.rs\n\nThe board accepts a pasted spec.\n";
        let parsed = parse_clipboard(text).expect("parse");
        let spec = parsed.spec.expect("spec");
        assert_eq!(parsed.title, "Paste spec");
        assert_eq!(parsed.slug, "paste-spec");
        assert!(spec.generated);
        assert_eq!(spec.spec_ref, "specs/paste-spec.md");
        assert_eq!(spec.size, TaskSize::L);
        assert_eq!(spec.touched_paths, vec!["src/paste.rs".to_owned()]);
        assert!(spec.write_body.unwrap().contains("pasted spec"));
    }

    #[test]
    fn an_explicit_spec_path_and_size_are_kept_and_a_reference_does_not_request_a_write() {
        let reference = parse_clipboard("openspec/changes/ship.md\nsize: S\n").expect("ref");
        let spec = reference.spec.expect("spec");
        assert!(!spec.generated);
        assert!(spec.write_body.is_none());
        assert_eq!(spec.spec_ref, "openspec/changes/ship.md");
        assert_eq!(spec.size, TaskSize::S);
        assert_eq!(reference.title, "ship");

        let named = parse_clipboard(
            "# Named\nspec: openspec/changes/named.md\nsize: M\n\nBody of the spec.\n",
        )
        .expect("named");
        let spec = named.spec.expect("spec");
        assert!(!spec.generated);
        assert_eq!(spec.spec_ref, "openspec/changes/named.md");
        assert!(spec.write_body.is_some());

        let sentence =
            parse_clipboard("spec: specs/short.md\n\nShip the paste path.\n").expect("sentence");
        let spec = sentence.spec.expect("spec");
        assert_eq!(spec.spec_ref, "specs/short.md");
        assert!(spec.write_body.is_some());
        assert_eq!(sentence.title, "Ship the paste path.");
    }

    #[test]
    fn a_path_outside_openspec_or_specs_or_with_dotdot_is_rejected() {
        let outside = parse_clipboard("spec: README.md\n\nBody.\n").unwrap_err();
        assert_eq!(
            outside,
            "spec path must be under openspec/changes/ or specs/"
        );
        let escape = parse_clipboard("../secret").unwrap_err();
        assert_eq!(
            escape,
            "spec path must be under openspec/changes/ or specs/"
        );
        let nested = parse_clipboard("specs/../secret.md").unwrap_err();
        assert_eq!(
            nested,
            "spec path must be under openspec/changes/ or specs/"
        );
    }

    #[test]
    fn empty_clipboard_is_rejected() {
        assert_eq!(parse_clipboard("  \n").unwrap_err(), "clipboard empty");
    }

    #[test]
    fn materialize_writes_under_the_repo_and_refuses_to_overwrite_or_escape() {
        let root = std::env::temp_dir().join(format!(
            "jarvis-paste-unit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("openspec/changes")).unwrap();
        let draft = SpecDraft {
            spec_ref: "specs/unit.md".into(),
            generated: true,
            size: TaskSize::M,
            touched_paths: vec!["src/a.rs".into()],
            write_body: Some("# Unit\n".into()),
        };
        let wrote = materialize(&root, &draft).expect("write");
        assert!(wrote.wrote);
        assert_eq!(
            std::fs::read_to_string(root.join("specs/unit.md")).unwrap(),
            "# Unit\n"
        );
        let again = materialize(&root, &draft).expect("same bytes");
        assert!(!again.wrote);
        let other = SpecDraft {
            write_body: Some("# Other\n".into()),
            ..draft.clone()
        };
        assert_eq!(
            materialize(&root, &other).unwrap_err(),
            "spec file already exists"
        );
        std::fs::write(
            root.join("openspec/changes/ship.md"),
            "touched-paths: src/a.rs\n",
        )
        .unwrap();
        let reference = SpecDraft {
            spec_ref: "openspec/changes/ship.md".into(),
            generated: false,
            size: TaskSize::S,
            touched_paths: vec![],
            write_body: None,
        };
        let read = materialize(&root, &reference).expect("read");
        assert!(!read.wrote);
        assert_eq!(read.touched_paths, vec!["src/a.rs".to_owned()]);
        assert_eq!(
            materialize(Path::new(""), &draft).unwrap_err(),
            "no repo connected"
        );
        let missing = SpecDraft {
            spec_ref: "specs/missing.md".into(),
            write_body: None,
            ..reference
        };
        assert_eq!(
            materialize(&root, &missing).unwrap_err(),
            "spec file not found"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
