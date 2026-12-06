//! Provider sidecar for `jarvisd`.
//!
//! The daemon supervises one long-running provider process (the T4 server in
//! Stage 1) and is the only writer that turns that process's session events
//! into Jarvis events. The child never touches the event log.
//!
//! The child's home directory is [`t4_home`]: `<data>/t4`. Session events are
//! JSON lines on stdout. A crash (exit code other than 0, or a signal) restarts
//! the process on the next loop turn and reports `blocked` for every card that
//! still had an open session.

#![forbid(unsafe_code)]

mod acp;
mod map;
mod registry;
mod supervise;

pub use acp::{
    acp_permission_response_parses, acp_permission_tool_has_meta_key, permission_response,
    pinned_acp_protocol_version, pinned_acp_schema, translate_line, CardScope, CliContract,
    ContractError, PermissionDecision, PermissionRequest, RequestKind, TranslatedLine,
};
pub use map::{map_provider_line, map_sidecar_exit, BridgeEvent, BridgeState};
pub use registry::{
    family_for, Budget, ExitOutcome, HireRequest, HiredAgent, MockProcess, PermissionNotice,
    PermissionPolicy, Permissions, PhaseView, Registry, RegistryError, RunSpec, RunStarted,
    RunView, RuntimeKind, UnexpectedExit, WorkspaceType, OUTPUT_TAIL_LINES,
};
pub use supervise::{run_sidecar, SidecarCommand, SidecarIn};

use std::path::{Path, PathBuf};

/// Directory the provider process uses as its home (`HOME` and `T4_HOME`).
pub fn t4_home(data_dir: &Path) -> PathBuf {
    data_dir.join("t4")
}
