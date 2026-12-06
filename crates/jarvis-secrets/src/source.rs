//! Adapter from a resolved manifest to [`jarvis_workspace::SecretSource`].
//!
//! The map holds only the names `resolve_manifest` returned. Debug output
//! lists those names and the MOCK label.

use std::collections::BTreeMap;
use std::fmt;

use jarvis_workspace::{SecretSource, WorkspaceError};

use crate::model::{ResolvedSecret, MOCK_LABEL};

/// Manifest-scoped names for one card. Values are redacted in [`Debug`].
#[derive(Clone)]
pub struct ScopedVaultSource {
    values: BTreeMap<String, String>,
}

impl ScopedVaultSource {
    pub(crate) fn from_resolved(items: Vec<ResolvedSecret>) -> Self {
        let mut values = BTreeMap::new();
        for item in items {
            values.insert(item.name, item.value.expose().to_owned());
        }
        Self { values }
    }

    /// Names this source can inject. Empty when the manifest named nothing.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.values.keys().map(String::as_str).collect()
    }
}

impl fmt::Debug for ScopedVaultSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopedVaultSource")
            .field("label", &MOCK_LABEL)
            .field("names", &self.values.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl SecretSource for ScopedVaultSource {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError> {
        Ok(self.values.get(name).cloned())
    }
}
