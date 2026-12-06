//! SKILL.md frontmatter.
//!
//! A skill folder's `SKILL.md` opens with a `---` block. This parser reads
//! `name` and `description` (and optional `version` and `compatibility`) and
//! ignores other keys, so a Claude-format skill file can be registered later
//! without this scaffold executing it.

use serde_json::json;

use crate::manifest::{check_id, parse_manifest, PluginKind, PluginManifest};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillManifest {
    pub name: String,
    pub description: String,
    pub version: String,
    pub compatibility: String,
    pub body: String,
}

impl SkillManifest {
    /// Build the plugin manifest a skill uses in the registry.
    pub fn into_plugin(self) -> Result<PluginManifest, String> {
        let id = slug(&self.name);
        check_id("id", &id)?;
        let value = json!({
            "id": id,
            "version": self.version,
            "kind": PluginKind::Skill,
            "title": self.name,
            "summary": self.description,
            "compatibility": self.compatibility,
            "permissions": [],
            "config_schema": {},
            "secrets": [],
            "health_check": "skill-health",
            "install_hook": "skill-import",
            "remove_hook": "skill-remove",
        });
        parse_manifest(value)
    }
}

/// Parse a SKILL.md document. Missing frontmatter, name, or description fails.
pub fn parse_skill_md(text: &str) -> Result<SkillManifest, String> {
    let text = text.replace("\r\n", "\n");
    let text = text.trim_start_matches('\u{feff}');
    let rest = text
        .strip_prefix("---\n")
        .ok_or("skill manifest is missing frontmatter")?;
    let (front, body) = rest
        .split_once("\n---")
        .ok_or("skill manifest frontmatter is not closed")?;
    let mut name = None;
    let mut description = None;
    let mut version = "0.1.0".to_owned();
    let mut compatibility = "jarvis >=0.1.0".to_owned();
    for line in front.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(format!("skill manifest has a bad frontmatter line: {line}"));
        };
        let value = value.trim().trim_matches('"').to_owned();
        if value.is_empty() {
            return Err(format!("skill manifest {key} is empty"));
        }
        match key.trim() {
            "name" => name = Some(value),
            "description" => description = Some(value),
            "version" => version = value,
            "compatibility" => compatibility = value,
            _ => {}
        }
    }
    let name = name.ok_or("skill manifest requires name")?;
    let description = description.ok_or("skill manifest requires description")?;
    Ok(SkillManifest {
        name,
        description,
        version,
        compatibility,
        body: body.trim_start_matches('\n').to_owned(),
    })
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}
