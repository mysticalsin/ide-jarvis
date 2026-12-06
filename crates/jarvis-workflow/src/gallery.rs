//! Factory template gallery.
//!
//! FR-5.5 names five templates. The software-factory 12-stage workflow is the
//! shipped projection. The other four load and validate, and the gallery marks
//! them mock: nothing projects them from the event log and nothing runs them.

use serde::{Deserialize, Serialize};

use crate::template::{Edge, Workflow};

const INDEX: &str = include_str!("../../../factory/templates/index.json");

/// Shipped templates have a live projection. Mock templates are definitions only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Shipped,
    Mock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalleryTemplate {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub summary: String,
    pub availability: Availability,
    pub note: String,
    pub nodes: Vec<GalleryNode>,
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalleryNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub title: String,
    pub stage: u32,
}

#[derive(Debug, Deserialize)]
struct Index {
    templates: Vec<IndexEntry>,
}

#[derive(Debug, Deserialize)]
struct IndexEntry {
    id: String,
    file: String,
    availability: Availability,
    summary: String,
}

/// The five templates, in gallery order. Fails if a listed file does not load.
pub fn gallery() -> Result<Vec<GalleryTemplate>, String> {
    let index: Index = serde_json::from_str(INDEX).map_err(|err| err.to_string())?;
    let mut out = Vec::with_capacity(index.templates.len());
    let mut seen = std::collections::BTreeSet::new();
    for entry in index.templates {
        if !seen.insert(entry.id.clone()) {
            return Err(format!("duplicate gallery id {}", entry.id));
        }
        let text = template_file(&entry.file)
            .ok_or_else(|| format!("gallery file is not bundled: {}", entry.file))?;
        let workflow = Workflow::load(text)?;
        if workflow.id != entry.id {
            return Err(format!(
                "gallery id {} does not match workflow id {}",
                entry.id, workflow.id
            ));
        }
        out.push(GalleryTemplate {
            id: workflow.id,
            name: workflow.name,
            version: workflow.version,
            summary: entry.summary,
            availability: entry.availability,
            note: workflow.note,
            nodes: workflow
                .nodes
                .into_iter()
                .map(|node| GalleryNode {
                    id: node.id,
                    node_type: node.node_type.as_str().to_owned(),
                    title: node.title,
                    stage: node.stage,
                })
                .collect(),
            edges: workflow.edges,
        });
    }
    Ok(out)
}

fn template_file(name: &str) -> Option<&'static str> {
    match name {
        "software-factory-12-stage.json" => Some(include_str!(
            "../../../factory/templates/software-factory-12-stage.json"
        )),
        "seven-agent-chain.json" => Some(include_str!(
            "../../../factory/templates/seven-agent-chain.json"
        )),
        "bug-fix-loop.json" => Some(include_str!("../../../factory/templates/bug-fix-loop.json")),
        "spec-to-pr-openspec.json" => Some(include_str!(
            "../../../factory/templates/spec-to-pr-openspec.json"
        )),
        "spec-to-pr-spec-kit.json" => Some(include_str!(
            "../../../factory/templates/spec-to-pr-spec-kit.json"
        )),
        _ => None,
    }
}
