//! Fixture caller graph.
//!
//! Edges are `caller -> callee` file paths. Expansion used for overlap is
//! the touched file plus its direct callers, one hop. Callees are not added.
//! A two-hop caller stays out. This is not a CodeGraph index: the document
//! must be labeled `MOCK` and its note must say `MOCK`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::spec::normalize_repo_path;

/// Direct caller edges from a fixture file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeGraph {
    /// Always `MOCK` when load succeeded.
    pub label: String,
    /// Fixture note. Contains `MOCK`.
    pub note: String,
    callers: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphFile {
    label: String,
    note: String,
    edges: Vec<GraphEdge>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphEdge {
    caller: String,
    callee: String,
}

/// Load a caller fixture. Refuses any document that is not labeled `MOCK`.
pub fn load_mock_graph(json: &str) -> Result<CodeGraph, String> {
    let file: GraphFile = serde_json::from_str(json).map_err(|err| err.to_string())?;
    if file.label != "MOCK" {
        return Err(format!(
            "code graph fixture label must be MOCK, found {}",
            file.label
        ));
    }
    if !file.note.contains("MOCK") {
        return Err("code graph fixture note must contain MOCK".into());
    }
    let mut callers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for edge in file.edges {
        let caller = normalize_repo_path(&edge.caller)?;
        let callee = normalize_repo_path(&edge.callee)?;
        if caller == callee {
            return Err(format!("code graph edge loops on {caller}"));
        }
        callers.entry(callee).or_default().insert(caller);
    }
    Ok(CodeGraph {
        label: file.label,
        note: file.note,
        callers,
    })
}

impl CodeGraph {
    /// Touched paths plus the files that call them directly.
    pub fn expand(&self, touched: &BTreeSet<String>) -> BTreeSet<String> {
        let mut out = touched.clone();
        for path in touched {
            if let Some(callers) = self.callers.get(path) {
                out.extend(callers.iter().cloned());
            }
        }
        out
    }
}
