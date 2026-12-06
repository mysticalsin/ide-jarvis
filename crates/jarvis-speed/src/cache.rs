//! Gate-result cache keyed by tree hash.
//!
//! A hit means the inputs did not change, so the caller can skip a rerun and
//! reuse the stored verdict. A miss stores nothing and does not invent a
//! verdict. The cache does not run `gates.py`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// One verdict a gate run already produced. Evidence is required.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredGate {
    pub tree_hash: String,
    pub gate_id: String,
    pub gate_passed: bool,
    pub evidence: String,
}

/// Why a store was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheError {
    EmptyKey,
    EvidenceRequired,
    VerdictConflict,
}

impl CacheError {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CacheError::EmptyKey => "empty_key",
            CacheError::EvidenceRequired => "evidence_required",
            CacheError::VerdictConflict => "verdict_conflict",
        }
    }
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lookup result. `reuse` is true only when a previous store hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheHit {
    pub hit: bool,
    pub reuse: bool,
    pub tree_hash: String,
    pub gate_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_passed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Process-local map from `(tree_hash, gate_id)` to a stored verdict.
#[derive(Debug, Default, Clone)]
pub struct GateCache {
    entries: HashMap<(String, String), StoredGate>,
}

impl GateCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Remember a verdict that a gate run already produced.
    ///
    /// Empty evidence is refused for both successes and failures. A second
    /// store of a different verdict for the same key is a conflict; the first
    /// row stays.
    pub fn store(&mut self, entry: StoredGate) -> Result<(), CacheError> {
        let tree_hash = entry.tree_hash.trim();
        let gate_id = entry.gate_id.trim();
        if tree_hash.is_empty() || gate_id.is_empty() {
            return Err(CacheError::EmptyKey);
        }
        if entry.evidence.trim().is_empty() {
            return Err(CacheError::EvidenceRequired);
        }
        let key = (tree_hash.to_owned(), gate_id.to_owned());
        if let Some(prior) = self.entries.get(&key) {
            if prior.gate_passed != entry.gate_passed || prior.evidence != entry.evidence {
                return Err(CacheError::VerdictConflict);
            }
            return Ok(());
        }
        self.entries.insert(
            key,
            StoredGate {
                tree_hash: tree_hash.to_owned(),
                gate_id: gate_id.to_owned(),
                gate_passed: entry.gate_passed,
                evidence: entry.evidence,
            },
        );
        Ok(())
    }

    /// Return the stored verdict, or a miss with no `gate_passed`.
    #[must_use]
    pub fn lookup(&self, tree_hash: &str, gate_id: &str) -> CacheHit {
        let tree_hash = tree_hash.trim();
        let gate_id = gate_id.trim();
        match self
            .entries
            .get(&(tree_hash.to_owned(), gate_id.to_owned()))
        {
            Some(entry) => CacheHit {
                hit: true,
                reuse: true,
                tree_hash: entry.tree_hash.clone(),
                gate_id: entry.gate_id.clone(),
                gate_passed: Some(entry.gate_passed),
                evidence: Some(entry.evidence.clone()),
            },
            None => CacheHit {
                hit: false,
                reuse: false,
                tree_hash: tree_hash.to_owned(),
                gate_id: gate_id.to_owned(),
                gate_passed: None,
                evidence: None,
            },
        }
    }
}
