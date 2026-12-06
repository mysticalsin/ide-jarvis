//! OS keychain backend.
//!
//! FR-13.5 names the OS keychain as the place for BYO API keys. This build
//! does not link it. [`KeychainVault::open`] refuses, and it does not read or
//! write a secret.

/// Stable reason when a caller asks for the keychain.
pub const KEYCHAIN_UNAVAILABLE: &str =
    "OS keychain is not linked in this build; no secret was read or written";

/// This build does not call the OS keychain.
#[must_use]
pub fn keychain_is_linked() -> bool {
    false
}

/// Unconstructable keychain handle. [`KeychainVault::open`] never returns one.
#[derive(Debug)]
pub struct KeychainVault {
    _private: (),
}

impl KeychainVault {
    /// Refuse. No keychain item is created.
    pub fn open() -> Result<Self, crate::VaultError> {
        debug_assert!(
            !keychain_is_linked(),
            "this build must not report a linked OS keychain"
        );
        Err(crate::VaultError::Unavailable {
            message: KEYCHAIN_UNAVAILABLE.to_owned(),
        })
    }
}
