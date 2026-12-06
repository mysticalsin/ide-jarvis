//! Secret sources for a container workspace.
//!
//! A source answers one name at a time. The provider asks only for names on
//! the card manifest, writes those values to a `0600` env file, and does not
//! copy any other name. [`FileSecretSource`] is the file secrets provider: one
//! private file per name, under a directory the caller chooses. It does not
//! read the process environment and it does not scan the directory.

use super::WorkspaceError;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Maximum secret value length, in bytes, after a single trailing newline is removed.
pub(crate) const SECRET_MAX_BYTES: usize = 16 * 1024;

/// Looks up secret values by name. The provider asks only for manifest names.
pub trait SecretSource {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError>;
}

/// In-memory secret source. Debug output lists names and redacts values.
#[derive(Clone)]
pub struct MapSecretSource {
    values: std::collections::BTreeMap<String, String>,
}

impl MapSecretSource {
    #[must_use]
    pub fn new(values: std::collections::BTreeMap<String, String>) -> Self {
        Self { values }
    }
}

impl std::fmt::Debug for MapSecretSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapSecretSource")
            .field("names", &self.values.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl SecretSource for MapSecretSource {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError> {
        Ok(self.values.get(name).cloned())
    }
}

/// File secrets provider. Each secret is `<root>/<NAME>` with mode `0600`.
///
/// `lookup` opens that one file. A missing file is `Ok(None)`. A symlink, a
/// directory, a world- or group-readable file, or a file whose canonical path
/// is not directly inside `root` is an error. The process environment is not
/// consulted.
#[derive(Clone)]
pub struct FileSecretSource {
    root: PathBuf,
}

impl FileSecretSource {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl std::fmt::Debug for FileSecretSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSecretSource")
            .field("root", &self.root)
            .finish()
    }
}

impl SecretSource for FileSecretSource {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError> {
        validate_secret_name(name)?;
        let path = self.root.join(name);
        if path.file_name().and_then(|segment| segment.to_str()) != Some(name) {
            return Err(WorkspaceError::invalid(format!(
                "secret `{name}` is not a single file name"
            )));
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(WorkspaceError::io(&path, source)),
        };
        if meta.file_type().is_symlink() {
            return Err(WorkspaceError::invalid(format!(
                "secret `{name}` is a symlink"
            )));
        }
        if !meta.is_file() {
            return Err(WorkspaceError::invalid(format!(
                "secret `{name}` is not a file"
            )));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = meta.permissions().mode() & 0o777;
            if mode != 0o600 {
                return Err(WorkspaceError::invalid(format!(
                    "secret `{name}` file mode is {mode:04o}, not 0600"
                )));
            }
        }
        if meta.len() > (SECRET_MAX_BYTES as u64).saturating_add(1) {
            return Err(WorkspaceError::invalid(format!(
                "secret `{name}` is longer than {SECRET_MAX_BYTES} bytes"
            )));
        }
        let root = self
            .root
            .canonicalize()
            .map_err(|source| WorkspaceError::io(&self.root, source))?;
        let canonical = path
            .canonicalize()
            .map_err(|source| WorkspaceError::io(&path, source))?;
        if canonical.parent() != Some(root.as_path()) {
            return Err(WorkspaceError::invalid(format!(
                "secret `{name}` escapes the secrets directory"
            )));
        }
        let raw = fs::read(&canonical).map_err(|source| WorkspaceError::io(&canonical, source))?;
        let text = String::from_utf8(raw)
            .map_err(|_| WorkspaceError::invalid(format!("secret `{name}` is not utf-8")))?;
        let value = text.strip_suffix('\n').unwrap_or(text.as_str());
        validate_secret_value(name, value)?;
        Ok(Some(value.to_string()))
    }
}

/// Forwards `lookup` only for names in the grant.
///
/// A name outside the grant returns `Ok(None)` and does not call the inner
/// source. That is how a card avoids receiving the rest of a source that
/// could answer every name.
pub struct GrantSecretSource<S> {
    grant: BTreeSet<String>,
    inner: S,
}

impl<S> GrantSecretSource<S> {
    #[must_use]
    pub fn new(names: impl IntoIterator<Item = impl Into<String>>, inner: S) -> Self {
        Self {
            grant: names.into_iter().map(Into::into).collect(),
            inner,
        }
    }
}

impl<S: std::fmt::Debug> std::fmt::Debug for GrantSecretSource<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrantSecretSource")
            .field("grant", &self.grant)
            .field("inner", &self.inner)
            .finish()
    }
}

impl<S: SecretSource> SecretSource for GrantSecretSource<S> {
    fn lookup(&self, name: &str) -> Result<Option<String>, WorkspaceError> {
        if !self.grant.contains(name) {
            return Ok(None);
        }
        self.inner.lookup(name)
    }
}

/// Replaces each secret value with `[REDACTED]`. Longer values are replaced first.
/// Empty values are ignored. The input is not written anywhere.
#[must_use]
pub fn redact_secret_values(text: &str, values: &[&str]) -> String {
    let mut ordered: Vec<&str> = values
        .iter()
        .copied()
        .filter(|value| !value.is_empty())
        .collect();
    ordered.sort_by_key(|value| std::cmp::Reverse(value.len()));
    ordered.dedup();
    let mut out = text.to_string();
    for value in ordered {
        if out.contains(value) {
            out = out.replace(value, "[REDACTED]");
        }
    }
    out
}

pub(crate) fn resolve_secrets(
    names: &[String],
    source: &dyn SecretSource,
) -> Result<Vec<(String, String)>, WorkspaceError> {
    let mut resolved = Vec::with_capacity(names.len());
    for name in names {
        match source.lookup(name)? {
            Some(value) => {
                validate_secret_value(name, &value)?;
                resolved.push((name.clone(), value));
            }
            None => {
                return Err(WorkspaceError::invalid(format!(
                    "secret `{name}` is not available to this card"
                )));
            }
        }
    }
    Ok(resolved)
}

/// Docker `--env-file` body. Values are not quoted: Docker keeps the quotes.
///
/// Lines are `NAME=value`. A value with a control character is rejected so it
/// cannot become a second assignment.
pub(crate) fn encode_env_file(pairs: &[(String, String)]) -> Result<String, WorkspaceError> {
    let mut body = String::new();
    for (name, value) in pairs {
        validate_secret_name(name)?;
        validate_secret_value(name, value)?;
        body.push_str(name);
        body.push('=');
        body.push_str(value);
        body.push('\n');
    }
    Ok(body)
}

pub(crate) fn validate_secret_name(name: &str) -> Result<(), WorkspaceError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(WorkspaceError::invalid("secret name must not be empty"));
    };
    let ok = name.len() <= 128
        && (first == '_' || first.is_ascii_uppercase())
        && chars.all(|ch| ch == '_' || ch.is_ascii_uppercase() || ch.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(WorkspaceError::invalid(format!(
            "secret name `{name}` is not an uppercase environment name"
        )))
    }
}

pub(crate) fn validate_secret_value(name: &str, value: &str) -> Result<(), WorkspaceError> {
    if value.is_empty() {
        return Err(WorkspaceError::invalid(format!("secret `{name}` is empty")));
    }
    if value.len() > SECRET_MAX_BYTES {
        return Err(WorkspaceError::invalid(format!(
            "secret `{name}` is longer than {SECRET_MAX_BYTES} bytes"
        )));
    }
    if value.chars().any(|ch| ch.is_ascii_control()) {
        return Err(WorkspaceError::invalid(format!(
            "secret `{name}` contains a control character"
        )));
    }
    Ok(())
}
