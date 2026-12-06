//! Secrets vault provider stub for FR-7.5 and the OS-keychain target in FR-13.5.
//!
//! [`VaultFlags`] defaults to off. [`Vault::open`] then refuses put and lookup
//! and does not create a file. `JARVIS_SECRETS_VAULT=1` opens the MOCK store
//! only. The OS keychain backend is not linked and refuses every call.
//!
//! Resolve returns secrets named by one card manifest, for one org and one
//! workspace. It does not read the process environment. Access notes record
//! the name and the action, never the value. This crate does not write the
//! event log. The notes are not the FR-18.3 audit log.

#![forbid(unsafe_code)]

mod error;
mod flag;
mod keychain;
mod mock;
mod model;
mod source;

pub use error::VaultError;
pub use flag::{flags_from_value, VaultFlags, SECRETS_VAULT_ENV};
pub use keychain::{keychain_is_linked, KeychainVault, KEYCHAIN_UNAVAILABLE};
pub use mock::{inspect_mock_file, MockFileInfo, Vault, VAULT_FILE};
pub use model::{
    value_from_store_not_environment, AccessNote, ResolvedSecret, SecretRef, SecretScope,
    SecretValue, VaultStatus, MAX_MANIFEST_SECRETS, MAX_SECRET_BYTES, MOCK_LABEL,
};
pub use source::ScopedVaultSource;
