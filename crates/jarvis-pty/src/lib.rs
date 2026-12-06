//! PTY sessions that live in the daemon.
//!
//! Closing the UI drops the WebSocket, not the session. A later attach
//! replays the last [`SCROLLBACK_LINES`] lines and then streams live output.
//! Output is not retained beyond that window, so a large burst cannot sit
//! in the process heap.

mod router;
mod scrollback;
mod session;

pub use router::router;
pub use session::{OutputStream, PtyError, PtyManager, SessionId, Size, SpawnRequest};

/// Complete lines kept per session and replayed on attach.
pub const SCROLLBACK_LINES: usize = 10_000;
