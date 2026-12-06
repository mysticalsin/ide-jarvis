//! MOCK runtime for MCP servers and the skill library.
//!
//! FR-12.3 asks for a health check and logs. FR-12.1 asks for a skill library
//! per user and per project. This module is the stub of that runtime. It does
//! not start a process, open a socket, read a folder, fetch a git URL, unpack
//! a zip, or execute a skill body. Every result is labeled `MOCK`.
//!
//! A live MCP process, a real folder walk, and git or zip import are later
//! stories. This module does not write the board event log.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::manifest::{check_id, PluginKind, PluginManifest};
use crate::registry::{HealthStatus, HealthStub, RegistryError, RuntimeRegistry};
use crate::skill::parse_skill_md;

/// Visible label on every stub result.
pub const MOCK_LABEL: &str = "MOCK";

const SKILL_MD_LIMIT: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    Registry(RegistryError),
    NotEnabled,
    NotMcp,
    NotSkill,
    InvalidScope(String),
    InvalidLocator(String),
    GitNotFetched,
    ZipNotUnpacked,
    AlreadyBound,
    NotBound,
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Registry(err) => write!(f, "{err}"),
            Self::NotEnabled => write!(f, "runtime stub requires an enabled entry"),
            Self::NotMcp => write!(f, "runtime stub is for an MCP server"),
            Self::NotSkill => write!(f, "skill library only binds skills"),
            Self::InvalidScope(message) | Self::InvalidLocator(message) => write!(f, "{message}"),
            Self::GitNotFetched => write!(f, "MOCK skill runtime does not fetch git URLs"),
            Self::ZipNotUnpacked => write!(f, "MOCK skill runtime does not unpack zip archives"),
            Self::AlreadyBound => write!(f, "skill is already in this library"),
            Self::NotBound => write!(f, "skill is not in this library"),
        }
    }
}

impl std::error::Error for RuntimeError {}

/// How a skill entered the library. Git and zip are refused before this exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SkillSource {
    SkillMd,
    Folder { locator: String },
    Catalog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillBinding {
    pub label: String,
    pub user: String,
    pub project: String,
    pub skill_id: String,
    pub title: String,
    pub source: SkillSource,
    /// Always false. The stub does not execute the skill body.
    pub executed: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpLogLine {
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpHealthReport {
    pub id: String,
    pub label: String,
    pub status: HealthStatus,
    pub check: String,
    pub process_started: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpToolReport {
    pub id: String,
    pub label: String,
    pub tool: String,
    pub process_started: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkillInvokeReport {
    pub skill_id: String,
    pub label: String,
    pub executed: bool,
    pub note: String,
}

/// A skill import the stub can record, or a fetch it refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillImport {
    SkillMd { skill_md: String },
    Folder { locator: String, skill_md: String },
    Git { locator: String },
    Zip { locator: String },
    Catalog { id: String },
}

impl RuntimeRegistry {
    /// Record a MOCK health check for an enabled MCP server.
    ///
    /// The check name is copied onto the entry. `process_started` stays false.
    pub fn run_health_stub(&mut self, id: &str) -> Result<McpHealthReport, RuntimeError> {
        let (check, enabled, kind) = self.mcp_gate(id)?;
        if kind != PluginKind::Mcp {
            return Err(RuntimeError::NotMcp);
        }
        if !enabled {
            return Err(RuntimeError::NotEnabled);
        }
        let note =
            format!("MOCK mcp runtime: health check {check} did not start a process for {id}");
        self.set_health(
            id,
            HealthStub {
                status: HealthStatus::Mock,
                check: check.clone(),
                label: Some(MOCK_LABEL.to_owned()),
                process_started: false,
                note: note.clone(),
            },
        )
        .map_err(RuntimeError::Registry)?;
        self.push_log(
            id,
            format!("MOCK mcp runtime: health check {check} recorded; no process started for {id}"),
        );
        Ok(McpHealthReport {
            id: id.to_owned(),
            label: MOCK_LABEL.to_owned(),
            status: HealthStatus::Mock,
            check,
            process_started: false,
            note,
        })
    }

    /// MOCK logs for an installed MCP server. Empty until a stub call appends one.
    pub fn mcp_logs(&self, id: &str) -> Result<Vec<McpLogLine>, RuntimeError> {
        let (_, _, kind) = self.mcp_gate(id)?;
        if kind != PluginKind::Mcp {
            return Err(RuntimeError::NotMcp);
        }
        Ok(self.mcp_logs.get(id).cloned().unwrap_or_default())
    }

    pub fn mcp_log_map(&self) -> &BTreeMap<String, Vec<McpLogLine>> {
        &self.mcp_logs
    }

    /// Record a MOCK tool call. The tool name is an identifier, not a command.
    pub fn call_tool_stub(&mut self, id: &str, tool: &str) -> Result<McpToolReport, RuntimeError> {
        check_id("tool", tool).map_err(RuntimeError::InvalidLocator)?;
        let (_, enabled, kind) = self.mcp_gate(id)?;
        if kind != PluginKind::Mcp {
            return Err(RuntimeError::NotMcp);
        }
        if !enabled {
            return Err(RuntimeError::NotEnabled);
        }
        let note =
            format!("MOCK mcp runtime did not dispatch tool {tool}; no process started for {id}");
        self.push_log(
            id,
            format!(
                "MOCK mcp runtime: tool {tool} was not dispatched; no process started for {id}"
            ),
        );
        Ok(McpToolReport {
            id: id.to_owned(),
            label: MOCK_LABEL.to_owned(),
            tool: tool.to_owned(),
            process_started: false,
            note,
        })
    }

    /// Bind a skill into one user and project's library.
    ///
    /// Git and zip return before any install. A folder locator is stored and
    /// the directory is not walked; the caller supplies `SKILL.md`.
    pub fn import_skill(
        &mut self,
        user: &str,
        project: &str,
        source: SkillImport,
    ) -> Result<SkillBinding, RuntimeError> {
        check_scope("user", user)?;
        check_scope("project", project)?;
        match source {
            SkillImport::Git { locator } => {
                check_refused_locator("git", &locator)?;
                Err(RuntimeError::GitNotFetched)
            }
            SkillImport::Zip { locator } => {
                check_refused_locator("zip", &locator)?;
                Err(RuntimeError::ZipNotUnpacked)
            }
            SkillImport::SkillMd { skill_md } => {
                let manifest = skill_manifest(&skill_md)?;
                let note = "MOCK skill runtime stored the skill and did not execute it";
                self.bind_skill(user, project, manifest, SkillSource::SkillMd, note)
            }
            SkillImport::Folder { locator, skill_md } => {
                check_folder_locator(&locator)?;
                let manifest = skill_manifest(&skill_md)?;
                let note = "MOCK skill runtime did not walk a directory; the caller supplied SKILL.md and the body was not executed";
                self.bind_skill(
                    user,
                    project,
                    manifest,
                    SkillSource::Folder { locator },
                    note,
                )
            }
            SkillImport::Catalog { id } => {
                check_id("id", &id).map_err(RuntimeError::InvalidLocator)?;
                let manifest = self
                    .catalog()
                    .iter()
                    .find(|item| item.id == id)
                    .cloned()
                    .ok_or(RuntimeError::Registry(RegistryError::UnknownCatalogId))?;
                if manifest.kind != PluginKind::Skill {
                    return Err(RuntimeError::NotSkill);
                }
                let note = "MOCK skill runtime bound the catalog skill and did not execute it";
                self.bind_skill(user, project, manifest, SkillSource::Catalog, note)
            }
        }
    }

    pub fn skills_for(&self, user: &str, project: &str) -> Result<Vec<SkillBinding>, RuntimeError> {
        check_scope("user", user)?;
        check_scope("project", project)?;
        let mut found: Vec<_> = self
            .skill_library
            .iter()
            .filter(|binding| binding.user == user && binding.project == project)
            .cloned()
            .collect();
        found.sort_by(|left, right| left.skill_id.cmp(&right.skill_id));
        Ok(found)
    }

    pub fn unbind_skill(
        &mut self,
        user: &str,
        project: &str,
        skill_id: &str,
    ) -> Result<SkillBinding, RuntimeError> {
        check_scope("user", user)?;
        check_scope("project", project)?;
        let position = self
            .skill_library
            .iter()
            .position(|binding| {
                binding.user == user && binding.project == project && binding.skill_id == skill_id
            })
            .ok_or(RuntimeError::NotBound)?;
        let binding = self.skill_library.remove(position);
        let still_bound = self
            .skill_library
            .iter()
            .any(|other| other.skill_id == skill_id);
        if !still_bound && self.library_owned.remove(skill_id) {
            self.remove(skill_id).map_err(RuntimeError::Registry)?;
        }
        Ok(binding)
    }

    /// MOCK invocation. The skill must be bound and enabled. The body is not run.
    pub fn invoke_skill_stub(
        &self,
        user: &str,
        project: &str,
        skill_id: &str,
    ) -> Result<SkillInvokeReport, RuntimeError> {
        check_scope("user", user)?;
        check_scope("project", project)?;
        let bound = self.skill_library.iter().any(|binding| {
            binding.user == user && binding.project == project && binding.skill_id == skill_id
        });
        if !bound {
            return Err(RuntimeError::NotBound);
        }
        let entry = self
            .get(skill_id)
            .ok_or(RuntimeError::Registry(RegistryError::NotFound))?;
        if entry.manifest.kind != PluginKind::Skill {
            return Err(RuntimeError::NotSkill);
        }
        if !entry.enabled {
            return Err(RuntimeError::NotEnabled);
        }
        Ok(SkillInvokeReport {
            skill_id: skill_id.to_owned(),
            label: MOCK_LABEL.to_owned(),
            executed: false,
            note: "MOCK skill runtime did not execute the skill body".to_owned(),
        })
    }

    fn bind_skill(
        &mut self,
        user: &str,
        project: &str,
        manifest: PluginManifest,
        source: SkillSource,
        note: &str,
    ) -> Result<SkillBinding, RuntimeError> {
        if manifest.kind != PluginKind::Skill {
            return Err(RuntimeError::NotSkill);
        }
        if self.skill_library.iter().any(|binding| {
            binding.user == user && binding.project == project && binding.skill_id == manifest.id
        }) {
            return Err(RuntimeError::AlreadyBound);
        }
        let id = manifest.id.clone();
        let title = manifest.title.clone();
        let existing = self.get(&id).map(|entry| entry.manifest.kind);
        match existing {
            Some(PluginKind::Skill) => drop(manifest),
            Some(_) => return Err(RuntimeError::NotSkill),
            None => {
                self.install_manifest(manifest)
                    .map_err(RuntimeError::Registry)?;
                self.library_owned.insert(id.clone());
            }
        }
        let binding = SkillBinding {
            label: MOCK_LABEL.to_owned(),
            user: user.to_owned(),
            project: project.to_owned(),
            skill_id: id,
            title,
            source,
            executed: false,
            note: note.to_owned(),
        };
        self.skill_library.push(binding.clone());
        Ok(binding)
    }

    fn mcp_gate(&self, id: &str) -> Result<(String, bool, PluginKind), RuntimeError> {
        let entry = self
            .get(id)
            .ok_or(RuntimeError::Registry(RegistryError::NotFound))?;
        Ok((
            entry.manifest.health_check.clone(),
            entry.enabled,
            entry.manifest.kind,
        ))
    }

    fn push_log(&mut self, id: &str, text: String) {
        debug_assert!(text.starts_with("MOCK "));
        self.mcp_logs
            .entry(id.to_owned())
            .or_default()
            .push(McpLogLine {
                label: MOCK_LABEL.to_owned(),
                text,
            });
    }
}

fn skill_manifest(skill_md: &str) -> Result<PluginManifest, RuntimeError> {
    if skill_md.len() > SKILL_MD_LIMIT {
        return Err(RuntimeError::InvalidLocator(
            "SKILL.md exceeds 65536 bytes".into(),
        ));
    }
    parse_skill_md(skill_md)
        .and_then(|skill| skill.into_plugin())
        .map_err(RuntimeError::InvalidLocator)
}

fn check_scope(field: &str, value: &str) -> Result<(), RuntimeError> {
    check_id(field, value).map_err(RuntimeError::InvalidScope)
}

fn check_refused_locator(kind: &str, locator: &str) -> Result<(), RuntimeError> {
    if locator.is_empty() || locator.len() > 512 || locator.chars().any(|c| c.is_control()) {
        return Err(RuntimeError::InvalidLocator(format!(
            "{kind} locator is invalid"
        )));
    }
    Ok(())
}

fn check_folder_locator(locator: &str) -> Result<(), RuntimeError> {
    if locator.is_empty() || locator.len() > 256 {
        return Err(RuntimeError::InvalidLocator(
            "folder locator length must be 1 to 256".into(),
        ));
    }
    if locator.starts_with('/')
        || locator.starts_with('\\')
        || locator.contains('\\')
        || locator.contains("://")
    {
        return Err(RuntimeError::InvalidLocator(
            "folder locator must be a relative path".into(),
        ));
    }
    if locator
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(RuntimeError::InvalidLocator(
            "folder locator must stay inside the project".into(),
        ));
    }
    Ok(())
}
