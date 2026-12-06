//! Plugin and skill manifests, and the split between marketplace and runtime.
//!
//! Discovery lives in the marketplace catalog. The runtime registry is what is
//! installed. A privileged capability (shell on the host, network to any host,
//! or a secret) stays disabled until an admin approval is recorded. Hook fields
//! are identifiers; this scaffold stores them and does not spawn them.
//!
//! [`runtime`] is the MCP and skill runtime stub. Health checks, logs, tool
//! calls, and skill invocation are labeled `MOCK`. Nothing in this crate
//! starts a process, fetches git, unpacks a zip, or executes a skill body.
//!
//! This crate does not write the board event log. Adapters never write events.

#![forbid(unsafe_code)]

mod manifest;
mod registry;
mod runtime;
mod skill;

pub use manifest::{parse_manifest, Capability, PluginKind, PluginManifest, SecretNeed};
pub use registry::{
    Approval, HealthStatus, HealthStub, HookAction, HookRecord, RegistryEntry, RegistryError,
    RuntimeRegistry,
};
pub use runtime::{
    McpHealthReport, McpLogLine, McpToolReport, RuntimeError, SkillBinding, SkillImport,
    SkillInvokeReport, SkillSource, MOCK_LABEL,
};
pub use skill::{parse_skill_md, SkillManifest};
