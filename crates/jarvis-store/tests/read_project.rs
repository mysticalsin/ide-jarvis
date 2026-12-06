//! `EventStore::read_project` returns one org and project in time order.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_events::{Correlation, Envelope, EventKind};
use jarvis_store::EventStore;

#[test]
fn read_project_returns_only_that_org_and_project_in_time_order() {
    let dir = TempDir::new();
    let store = EventStore::open(dir.path().join("events.sqlite")).expect("open");
    let later = envelope("later", "amaris", "jarvis", "card-b", 1, 30);
    let earlier = envelope("earlier", "amaris", "jarvis", "card-a", 4, 10);
    let other_org = envelope("foreign", "other", "jarvis", "card-c", 1, 5);
    let other_project = envelope("elsewhere", "amaris", "other", "card-d", 1, 15);
    store.append(&later).expect("later");
    store.append(&earlier).expect("earlier");
    store.append(&other_org).expect("other org");
    store.append(&other_project).expect("other project");

    let rows = store.read_project("amaris", "jarvis").expect("read");
    assert_eq!(
        rows.iter()
            .map(|event| event.id.as_str())
            .collect::<Vec<_>>(),
        vec!["earlier", "later"]
    );
    assert!(store
        .read_project("missing", "jarvis")
        .expect("empty")
        .is_empty());
}

fn envelope(id: &str, org: &str, project: &str, card: &str, seq: u64, ts_ms: i64) -> Envelope {
    Envelope {
        id: id.to_owned(),
        seq,
        ts_ms,
        corr: Correlation {
            org_id: org.to_owned(),
            project_id: project.to_owned(),
            card_id: card.to_owned(),
            ..Correlation::default()
        },
        kind: EventKind::Blocked {
            reason: "process exit 1".into(),
        },
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("jarvis-read-project-{nanos}"));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
