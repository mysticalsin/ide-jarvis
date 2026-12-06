//! Read a JSONL log or the daemon's SQLite log. Neither path inserts events.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use jarvis_events::Envelope;
use jarvis_store::{EventStore, StoreError};

use crate::ReplayError;

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

pub fn load_events(path: &Path) -> Result<Vec<Envelope>, ReplayError> {
    if is_sqlite(path)? {
        load_sqlite(path)
    } else {
        load_jsonl(path)
    }
}

fn is_sqlite(path: &Path) -> Result<bool, ReplayError> {
    let mut file = File::open(path).map_err(|err| read_err(path, err))?;
    let mut magic = [0u8; 16];
    let read = file.read(&mut magic).map_err(|err| read_err(path, err))?;
    Ok(read == SQLITE_MAGIC.len() && &magic == SQLITE_MAGIC)
}

fn load_jsonl(path: &Path) -> Result<Vec<Envelope>, ReplayError> {
    let raw = std::fs::read_to_string(path).map_err(|err| read_err(path, err))?;
    jarvis_events::parse_jsonl(&raw).map_err(ReplayError::Parse)
}

fn load_sqlite(path: &Path) -> Result<Vec<Envelope>, ReplayError> {
    let store = EventStore::open_read_only(path).map_err(|err| map_store(path, err))?;
    let mut events = Vec::new();
    for card_id in store.card_ids().map_err(|err| map_store(path, err))? {
        let card = store.read(&card_id).map_err(|err| map_store(path, err))?;
        events.extend(card);
    }
    Ok(events)
}

fn read_err(path: &Path, err: std::io::Error) -> ReplayError {
    ReplayError::Read {
        path: path.display().to_string(),
        detail: err.to_string(),
    }
}

fn map_store(path: &Path, err: StoreError) -> ReplayError {
    match err {
        StoreError::NotAnEventLog => ReplayError::NotAnEventLog(path.display().to_string()),
        other => ReplayError::Store(other.to_string()),
    }
}
