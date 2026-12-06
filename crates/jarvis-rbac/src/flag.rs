//! Release switch for multi-org policy and RBAC.
//!
//! Unset, empty, or any value other than `1` keeps the first release single-org.

/// Process environment variable that turns enforcement on. The value `1` is on.
pub const ENTERPRISE_RBAC_ENV: &str = "JARVIS_ENTERPRISE_RBAC";

/// The only organisation the first release will authorize.
pub const DEFAULT_ORG_ID: &str = "local";

/// Whether multi-org policy and role checks are applied.
///
/// The derived default is the first release: multi-org RBAC is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EnterpriseFlags {
    /// `false` on the first release. `true` only when [`ENTERPRISE_RBAC_ENV`] is `1`.
    pub multi_org_rbac: bool,
}

impl EnterpriseFlags {
    /// Read [`ENTERPRISE_RBAC_ENV`] from the process environment.
    pub fn from_env() -> Self {
        flags_from_value(std::env::var(ENTERPRISE_RBAC_ENV).ok().as_deref())
    }

    /// `single-org` when enforcement is off, `multi-org` when it is on.
    pub fn mode(self) -> &'static str {
        if self.multi_org_rbac {
            "multi-org"
        } else {
            "single-org"
        }
    }
}

/// `Some("1")` after trimming is the only on value. Missing and every other
/// string stay single-org.
pub fn flags_from_value(value: Option<&str>) -> EnterpriseFlags {
    EnterpriseFlags {
        multi_org_rbac: value.map(str::trim) == Some("1"),
    }
}
