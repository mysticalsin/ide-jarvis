//! Credential slots for direct calls and CLI agents.
//!
//! Direct calls resolve a BYO API key slot. CLI agents resolve a subscription
//! login (`claude-code` or `codex`). The gateway log records the slot name,
//! never the secret bytes.
//!
//! [`MemoryKeychain`] is an in-process MOCK for tests. [`OsKeychain`] is the
//! production store: the Linux session keyring, or the macOS login keychain.
//! `put` and `get` succeed when that store is linked and the slot has a
//! secret. They return [`KeychainError::NotLinked`] only when the platform
//! store itself cannot be opened. A linked store with an empty slot returns
//! [`KeychainError::Missing`].

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Non-cryptographic tag so a test can prove which secret was attached
/// without copying the secret into a log or a `Debug` impl.
pub fn secret_fingerprint(value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Secret material. `Debug` is redacted. There is no `Display`.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Result<Self, KeychainError> {
        let value = value.into();
        if value.is_empty() {
            return Err(KeychainError::Empty);
        }
        Ok(Self(value))
    }

    pub fn fingerprint(&self) -> u64 {
        secret_fingerprint(&self.0)
    }

    /// Access the raw secret solely to attach an outbound request header over
    /// a private transport channel (such as stdin config). Never log or echo it.
    pub fn expose_for_transport(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    ByoApiKey,
    Subscription,
}

impl CredentialKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ByoApiKey => "byo_api_key",
            Self::Subscription => "subscription",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    Empty,
    Missing { slot: String },
    NotLinked { slot: String },
}

impl fmt::Display for KeychainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty secret"),
            Self::Missing { slot } => write!(f, "missing credential in slot {slot}"),
            Self::NotLinked { slot } => write!(f, "os keychain is not linked for slot {slot}"),
        }
    }
}

pub trait Keychain {
    /// `MOCK` for the in-memory stand-in. `os` when the platform store is
    /// open, `not_linked` when it is not.
    fn label(&self) -> &'static str;
    fn put(&mut self, slot: &str, secret: Secret) -> Result<(), KeychainError>;
    fn get(&self, slot: &str) -> Result<Secret, KeychainError>;
}

/// Process-local credential map. Not the OS keychain.
#[derive(Debug)]
pub struct MemoryKeychain {
    label: &'static str,
    slots: BTreeMap<String, Secret>,
}

impl MemoryKeychain {
    pub fn mock() -> Self {
        Self {
            label: "MOCK",
            slots: BTreeMap::new(),
        }
    }
}

impl Keychain for MemoryKeychain {
    fn label(&self) -> &'static str {
        self.label
    }

    fn put(&mut self, slot: &str, secret: Secret) -> Result<(), KeychainError> {
        if slot.is_empty() {
            return Err(KeychainError::Missing {
                slot: slot.to_owned(),
            });
        }
        self.slots.insert(slot.to_owned(), secret);
        Ok(())
    }

    fn get(&self, slot: &str) -> Result<Secret, KeychainError> {
        self.slots
            .get(slot)
            .cloned()
            .ok_or_else(|| KeychainError::Missing {
                slot: slot.to_owned(),
            })
    }
}

/// Platform credential store used by the daemon.
///
/// Linux writes the secret into the process session keyring (`man 7 keyrings`).
/// A child of this process, including `jarvisd`, can read it back. macOS writes
/// a generic password in the login keychain under the service name `jarvis`.
/// The secret bytes are not copied into the gateway log.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeychain;

impl OsKeychain {
    pub fn open() -> Self {
        Self
    }
}

impl Keychain for OsKeychain {
    fn label(&self) -> &'static str {
        if platform::linked() {
            "os"
        } else {
            "not_linked"
        }
    }

    fn put(&mut self, slot: &str, secret: Secret) -> Result<(), KeychainError> {
        platform::put(slot, &secret.0)
    }

    fn get(&self, slot: &str) -> Result<Secret, KeychainError> {
        let value = platform::get(slot)?;
        Secret::new(value)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use linux_keyutils::{KeyError, KeyRing, KeyRingIdentifier};

    use super::KeychainError;

    fn session() -> Result<KeyRing, KeychainError> {
        KeyRing::from_special_id(KeyRingIdentifier::Session, false).map_err(|_| {
            KeychainError::NotLinked {
                slot: String::new(),
            }
        })
    }

    pub fn linked() -> bool {
        session().is_ok()
    }

    fn description(slot: &str) -> String {
        format!("jarvis:{slot}")
    }

    fn not_linked(slot: &str) -> KeychainError {
        KeychainError::NotLinked {
            slot: slot.to_owned(),
        }
    }

    pub fn put(slot: &str, secret: &str) -> Result<(), KeychainError> {
        if slot.is_empty() {
            return Err(KeychainError::Missing {
                slot: slot.to_owned(),
            });
        }
        let ring = session().map_err(|_| not_linked(slot))?;
        ring.add_key(&description(slot), secret.as_bytes())
            .map(|_| ())
            .map_err(|_| not_linked(slot))
    }

    pub fn get(slot: &str) -> Result<String, KeychainError> {
        if slot.is_empty() {
            return Err(KeychainError::Missing {
                slot: slot.to_owned(),
            });
        }
        let ring = session().map_err(|_| not_linked(slot))?;
        let key = match ring.search(&description(slot)) {
            Ok(key) => key,
            Err(KeyError::KeyDoesNotExist) => {
                return Err(KeychainError::Missing {
                    slot: slot.to_owned(),
                });
            }
            Err(_) => return Err(not_linked(slot)),
        };
        let bytes = key.read_to_vec().map_err(|_| not_linked(slot))?;
        String::from_utf8(bytes).map_err(|_| not_linked(slot))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use security_framework::passwords::{get_generic_password, set_generic_password};

    use super::KeychainError;

    const SERVICE: &str = "jarvis";
    /// `errSecItemNotFound` from the Security framework.
    const ITEM_NOT_FOUND: i32 = -25300;

    fn not_linked(slot: &str) -> KeychainError {
        KeychainError::NotLinked {
            slot: slot.to_owned(),
        }
    }

    pub fn linked() -> bool {
        // A missing item means the login keychain answered. Any other error
        // means the store is not usable.
        match get_generic_password(SERVICE, "jarvis-link-probe") {
            Ok(_) => true,
            Err(err) => err.code() as i32 == ITEM_NOT_FOUND,
        }
    }

    pub fn put(slot: &str, secret: &str) -> Result<(), KeychainError> {
        if slot.is_empty() {
            return Err(KeychainError::Missing {
                slot: slot.to_owned(),
            });
        }
        set_generic_password(SERVICE, slot, secret.as_bytes()).map_err(|_| not_linked(slot))
    }

    pub fn get(slot: &str) -> Result<String, KeychainError> {
        if slot.is_empty() {
            return Err(KeychainError::Missing {
                slot: slot.to_owned(),
            });
        }
        match get_generic_password(SERVICE, slot) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| not_linked(slot)),
            Err(err) if err.code() as i32 == ITEM_NOT_FOUND => Err(KeychainError::Missing {
                slot: slot.to_owned(),
            }),
            Err(_) => Err(not_linked(slot)),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    use super::KeychainError;

    pub fn linked() -> bool {
        false
    }

    pub fn put(slot: &str, _secret: &str) -> Result<(), KeychainError> {
        Err(KeychainError::NotLinked {
            slot: slot.to_owned(),
        })
    }

    pub fn get(slot: &str) -> Result<String, KeychainError> {
        Err(KeychainError::NotLinked {
            slot: slot.to_owned(),
        })
    }
}
