//! Multi-org and RBAC data-model stub for epic E9.
//!
//! The first migration creates the tenant tables. Every table carries `org_id`.
//! [`EnterpriseFlags`] defaults to off, so the first release is the single org
//! [`DEFAULT_ORG_ID`]. Role checks run only when the flag is on.
//!
//! This crate does not write the event log. Adapters still do not write events.
//! SSO, Postgres, audit export, and load tests are the rest of E9, not this stub.

#![forbid(unsafe_code)]

mod directory;
mod error;
mod flag;
mod model;
mod schema;

pub use directory::{list_tables, AuditEntry, Directory, ProjectRecord};
pub use error::RbacError;
pub use flag::{flags_from_value, EnterpriseFlags, DEFAULT_ORG_ID, ENTERPRISE_RBAC_ENV};
pub use model::{
    agent_may_hold, effective_agent_permissions, AccessDecision, AccessRequest, Actor, Permission,
    Role,
};
pub use schema::{migration_sql, MIGRATION_ID};
