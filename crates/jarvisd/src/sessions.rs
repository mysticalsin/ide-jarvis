//! Terminal ids for cards started in this process.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

fn map() -> &'static Mutex<HashMap<String, String>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn remember(card_id: &str, terminal_id: &str) {
    map()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .insert(card_id.to_owned(), terminal_id.to_owned());
}

pub fn terminal(card_id: &str) -> Option<String> {
    map()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .get(card_id)
        .cloned()
}
