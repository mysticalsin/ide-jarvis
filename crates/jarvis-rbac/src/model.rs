//! Roles, permissions, and the agent-grant rule.
//!
//! Humans hold one of four roles. An agent grant is a proper subset of that
//! role, and it can include only [`Permission::Read`] and
//! [`Permission::ProjectWrite`]. Org administration, membership, grants,
//! merge, deploy, secrets, and plugin install stay with a human.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::RbacError;

/// Organisation role. Stored as these snake_case names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    Member,
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
            Role::Viewer => "viewer",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "owner" => Some(Role::Owner),
            "admin" => Some(Role::Admin),
            "member" => Some(Role::Member),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }

    /// Permissions this role holds. The slice is the full set used by the
    /// agent-inheritance check.
    pub fn permissions(self) -> &'static [Permission] {
        match self {
            Role::Owner => &[
                Permission::OrgManage,
                Permission::MemberManage,
                Permission::AgentGrant,
                Permission::ProjectWrite,
                Permission::MergeApprove,
                Permission::Deploy,
                Permission::SecretAccess,
                Permission::PluginInstall,
                Permission::Read,
            ],
            Role::Admin => &[
                Permission::MemberManage,
                Permission::AgentGrant,
                Permission::ProjectWrite,
                Permission::MergeApprove,
                Permission::Deploy,
                Permission::SecretAccess,
                Permission::PluginInstall,
                Permission::Read,
            ],
            Role::Member => &[Permission::ProjectWrite, Permission::Read],
            Role::Viewer => &[Permission::Read],
        }
    }

    pub fn allows(self, permission: Permission) -> bool {
        self.permissions().contains(&permission)
    }
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single action the policy can allow or refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    OrgManage,
    MemberManage,
    AgentGrant,
    ProjectWrite,
    MergeApprove,
    Deploy,
    SecretAccess,
    PluginInstall,
    Read,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Permission::OrgManage => "org_manage",
            Permission::MemberManage => "member_manage",
            Permission::AgentGrant => "agent_grant",
            Permission::ProjectWrite => "project_write",
            Permission::MergeApprove => "merge_approve",
            Permission::Deploy => "deploy",
            Permission::SecretAccess => "secret_access",
            Permission::PluginInstall => "plugin_install",
            Permission::Read => "read",
        }
    }
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Permissions an agent is allowed to hold. Everything else stays with a human.
pub fn agent_may_hold(permission: Permission) -> bool {
    matches!(permission, Permission::ProjectWrite | Permission::Read)
}

/// Build the permission set an agent may keep.
///
/// The requested set must be a proper subset of `role`'s permissions. Asking
/// for the human's full set returns [`RbacError::AgentInheritsHuman`]. A
/// permission the role does not hold, or one [`agent_may_hold`] rejects,
/// is also an error.
pub fn effective_agent_permissions(
    role: Role,
    requested: &[Permission],
) -> Result<BTreeSet<Permission>, RbacError> {
    let human: BTreeSet<Permission> = role.permissions().iter().copied().collect();
    let requested_set: BTreeSet<Permission> = requested.iter().copied().collect();
    if requested_set == human {
        return Err(RbacError::AgentInheritsHuman { role });
    }
    let mut grant = BTreeSet::new();
    for permission in requested_set {
        if !human.contains(&permission) {
            return Err(RbacError::PermissionNotHeld { role, permission });
        }
        if !agent_may_hold(permission) {
            return Err(RbacError::AgentPermissionDenied { permission });
        }
        grant.insert(permission);
    }
    Ok(grant)
}

/// Who is asking. `org_id` is the organisation they authenticated as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    /// The local operator of the first release. Honored only while the flag is off.
    LocalOperator,
    Human {
        org_id: String,
        user_id: String,
    },
    Agent {
        org_id: String,
        agent_id: String,
    },
}

impl Actor {
    pub fn org_id(&self) -> &str {
        match self {
            Actor::LocalOperator => crate::flag::DEFAULT_ORG_ID,
            Actor::Human { org_id, .. } | Actor::Agent { org_id, .. } => org_id,
        }
    }
}

/// One authorization question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRequest {
    pub actor: Actor,
    pub resource_org_id: String,
    pub permission: Permission,
}

/// What the caller should do with the request.
///
/// Cross-org and unknown principals are [`AccessDecision::NotFound`] so the
/// response does not reveal the other organisation. A known principal in the
/// same organisation who lacks the permission is [`AccessDecision::Forbidden`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDecision {
    Allow,
    Forbidden,
    NotFound,
}

impl AccessDecision {
    pub fn http_status(self) -> u16 {
        match self {
            AccessDecision::Allow => 200,
            AccessDecision::Forbidden => 403,
            AccessDecision::NotFound => 404,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AccessDecision::Allow => "allow",
            AccessDecision::Forbidden => "forbidden",
            AccessDecision::NotFound => "not_found",
        }
    }
}
