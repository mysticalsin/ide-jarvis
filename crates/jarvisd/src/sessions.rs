//! Card-to-terminal bindings for processes this daemon started.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionBinding {
    pub card_id: String,
    pub terminal_id: String,
    pub agent_id: String,
    pub family: String,
    pub project_id: String,
}

fn map() -> &'static Mutex<HashMap<String, SessionBinding>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, SessionBinding>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn remember(binding: SessionBinding) {
    map()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .insert(binding.card_id.clone(), binding);
}

pub fn terminal(card_id: &str) -> Option<String> {
    map()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .get(card_id)
        .map(|binding| binding.terminal_id.clone())
}

pub fn bindings() -> Vec<SessionBinding> {
    let guard = map().lock().unwrap_or_else(|err| err.into_inner());
    let mut rows: Vec<SessionBinding> = guard.values().cloned().collect();
    rows.sort_by(|left, right| left.terminal_id.cmp(&right.terminal_id));
    rows
}
