//! Touched paths live in a spec under the heading `## Touched paths`.
//!
//! Only bullet lines inside that section are claims. A path mentioned in the
//! prose is not a claim. Paths are repository-relative and already normalized:
//! no absolute path, no `.` or `..` segment, no backslash.

use std::collections::BTreeSet;

const SECTION: &str = "## Touched paths";

/// Parse the touched-paths section of a spec.
///
/// The returned set is sorted and de-duplicated. A missing section, an empty
/// section, a second section, or a path that is not a normalized relative
/// path returns an error and no partial set.
pub fn parse_touched_paths(markdown: &str) -> Result<BTreeSet<String>, String> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut index = 0;
    let mut sections = 0;
    let mut paths = BTreeSet::new();
    while index < lines.len() {
        if lines[index].trim() != SECTION {
            index += 1;
            continue;
        }
        sections += 1;
        if sections > 1 {
            return Err("touched paths section appears more than once".into());
        }
        index += 1;
        while index < lines.len() && !lines[index].trim().starts_with('#') {
            let line = lines[index].trim();
            index += 1;
            if line.is_empty() {
                continue;
            }
            let Some(rest) = bullet(line) else {
                return Err(format!("touched paths line is not a bullet: {line}"));
            };
            paths.insert(normalize_repo_path(rest)?);
        }
    }
    if sections == 0 {
        return Err("touched paths section not found".into());
    }
    if paths.is_empty() {
        return Err("touched paths section is empty".into());
    }
    Ok(paths)
}

/// Accept a repository-relative path that is already in normal form.
pub fn normalize_repo_path(raw: &str) -> Result<String, String> {
    let path = raw.trim();
    if path.is_empty() {
        return Err("touched path is empty".into());
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return Err(format!("touched path must be relative: {path}"));
    }
    if path.contains('\\') || path.contains('\0') {
        return Err(format!("touched path has an illegal character: {path}"));
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(format!(
            "touched path is not a normalized relative path: {path}"
        ));
    }
    Ok(path.to_string())
}

fn bullet(line: &str) -> Option<&str> {
    line.strip_prefix("- ").or_else(|| line.strip_prefix("* "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_bullets_collapse() {
        let spec = "## Touched paths\n- src/a.rs\n- src/a.rs\n* src/b.rs\n";
        let paths = parse_touched_paths(spec).unwrap();
        assert_eq!(
            paths.into_iter().collect::<Vec<_>>(),
            vec!["src/a.rs".to_string(), "src/b.rs".to_string()]
        );
    }
}
