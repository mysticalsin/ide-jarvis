use crate::model::{Permission, Role};

/// Failure while migrating, writing the directory, or building an agent grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RbacError {
    /// SQLite reported a failure. The string is the driver message.
    Sqlite(String),
    /// An append-only id is already stored. The stored row is unchanged.
    Duplicate { id: String },
    /// `org_id` or `user_id` or `agent_id` was empty.
    InvalidId,
    /// Project id or name failed the create-project checks.
    InvalidProject { reason: &'static str },
    /// A membership role string is not one of the four roles.
    InvalidRole(String),
    /// No organisation row for this id.
    UnknownOrg { org_id: String },
    /// No user row in this organisation.
    UnknownUser { org_id: String, user_id: String },
    /// The requested set equals the human role's full permission set.
    AgentInheritsHuman { role: Role },
    /// The human role does not hold this permission, so it cannot be delegated.
    PermissionNotHeld { role: Role, permission: Permission },
    /// The permission is reserved for a human. An agent grant cannot include it.
    AgentPermissionDenied { permission: Permission },
    /// This role cannot grant agent permissions.
    GranterCannotGrant { role: Role },
}

impl std::fmt::Display for RbacError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RbacError::Sqlite(message) => write!(f, "sqlite error: {message}"),
            RbacError::Duplicate { id } => write!(f, "duplicate id {id}"),
            RbacError::InvalidId => write!(f, "id is empty"),
            RbacError::InvalidProject { reason } => write!(f, "{reason}"),
            RbacError::InvalidRole(role) => write!(f, "invalid role {role}"),
            RbacError::UnknownOrg { org_id } => write!(f, "unknown org {org_id}"),
            RbacError::UnknownUser { org_id, user_id } => {
                write!(f, "unknown user {user_id} in org {org_id}")
            }
            RbacError::AgentInheritsHuman { role } => {
                write!(f, "agent grant equals the full {role} permission set")
            }
            RbacError::PermissionNotHeld { role, permission } => {
                write!(f, "{role} does not hold {permission}")
            }
            RbacError::AgentPermissionDenied { permission } => {
                write!(f, "agents cannot hold {permission}")
            }
            RbacError::GranterCannotGrant { role } => {
                write!(f, "{role} cannot grant agent permissions")
            }
        }
    }
}

impl std::error::Error for RbacError {}
