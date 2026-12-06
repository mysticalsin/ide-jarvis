//! Acceptance tests for the append-only event log.
//!
//! The SIGKILL test spawns this binary again, lets that child commit, then
//! runs `/bin/kill -9` on the child pid.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, Workspace};
use jarvis_store::{EventStore, StoreError};

const CRASH_CARD: &str = "card-sigkill";
const CRASH_COUNT: u64 = 10_000;

#[test]
fn new_crate_jarvis_store_writes_events_to_sqlite_table_events_with_id_text_pk_org_id_project_id_card_id_seq_integer_ts_ms_integer_kind_text_body_json_and_unique_index_on_card_id_seq(
) {
    assert_eq!(env!("CARGO_PKG_NAME"), "jarvis-store");

    let dir = TempDir::new("schema");
    let db_path = dir.path.join("events.sqlite");
    let store = EventStore::open(&db_path).expect("open store");

    let first = envelope(
        "ev-agent",
        "card-a",
        1,
        EventKind::AgentStarted {
            family: ModelFamily::OpenAi,
            workspace: Workspace::Worktree {
                path: "/tmp/card-a".into(),
            },
            branch: "jarvis/card-a".into(),
        },
    );
    let second = envelope("ev-ready", "card-a", 2, EventKind::TaskReady);
    // Insert out of seq order. Read must still return ascending seq.
    store.append(&second).expect("append seq 2");
    store.append(&first).expect("append seq 1");

    let same_seq_other_card = envelope("ev-other", "card-b", 1, EventKind::Unblocked);
    store
        .append(&same_seq_other_card)
        .expect("same seq on another card is a different key");

    let card_a = store.read("card-a").expect("read card-a");
    assert_eq!(card_a, vec![first.clone(), second.clone()]);
    assert_eq!(
        store.read("card-b").expect("read card-b"),
        vec![same_seq_other_card]
    );

    let conn = rusqlite::Connection::open(&db_path).expect("inspect sqlite");
    let columns = table_columns(&conn);
    assert_eq!(
        columns,
        vec![
            Column {
                name: "id",
                declared_type: "TEXT",
                notnull: true,
                primary_key: true,
            },
            Column {
                name: "org_id",
                declared_type: "TEXT",
                notnull: true,
                primary_key: false,
            },
            Column {
                name: "project_id",
                declared_type: "TEXT",
                notnull: true,
                primary_key: false,
            },
            Column {
                name: "card_id",
                declared_type: "TEXT",
                notnull: true,
                primary_key: false,
            },
            Column {
                name: "seq",
                declared_type: "INTEGER",
                notnull: true,
                primary_key: false,
            },
            Column {
                name: "ts_ms",
                declared_type: "INTEGER",
                notnull: true,
                primary_key: false,
            },
            Column {
                name: "kind",
                declared_type: "TEXT",
                notnull: true,
                primary_key: false,
            },
            Column {
                name: "body",
                declared_type: "JSON",
                notnull: true,
                primary_key: false,
            },
        ]
    );

    let index_columns = unique_index_columns(&conn, "events_card_id_seq");
    assert_eq!(index_columns, vec!["card_id".to_owned(), "seq".to_owned()]);

    let rows = stored_rows(&conn, "card-a");
    assert_eq!(rows.len(), 2);
    assert_stored_row(&rows[0], &first, "agent_started");
    assert_stored_row(&rows[1], &second, "task_ready");
}

#[test]
fn given_an_event_with_an_existing_card_id_seq_when_inserted_then_the_insert_fails_with_a_duplicate_error_and_the_stored_event_is_unchanged(
) {
    let dir = TempDir::new("duplicate");
    let db_path = dir.path.join("events.sqlite");
    let store = EventStore::open(&db_path).expect("open store");

    let original = envelope(
        "ev-original",
        "card-1",
        7,
        EventKind::IdeaCaptured {
            title: "original".into(),
        },
    );
    store.append(&original).expect("first insert");

    let mut duplicate = original.clone();
    duplicate.id = "ev-other".into();
    duplicate.kind = EventKind::IdeaCaptured {
        title: "mutated".into(),
    };
    duplicate.ts_ms = original.ts_ms + 50;

    let err = store
        .append(&duplicate)
        .expect_err("existing (card_id, seq) must fail");
    match &err {
        StoreError::Duplicate { card_id, seq } => {
            assert_eq!(card_id, "card-1");
            assert_eq!(*seq, 7);
        }
        other => panic!("expected duplicate error, got {other:?}"),
    }
    let message = err.to_string();
    assert!(
        message.contains("duplicate"),
        "error should say duplicate, got {message}"
    );

    let stored = store.read("card-1").expect("read after duplicate");
    assert_eq!(stored, vec![original.clone()]);

    let conn = rusqlite::Connection::open(&db_path).expect("inspect sqlite");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 1);
    let rows = stored_rows(&conn, "card-1");
    assert_eq!(rows.len(), 1);
    assert_stored_row(&rows[0], &original, "idea_captured");
    let body = &rows[0].body;
    assert!(body.contains("original"), "{body}");
    assert!(!body.contains("mutated"), "stored body changed: {body}");
}

#[test]
fn given_10000_events_written_then_the_process_killed_with_sigkill_when_reopened_then_all_committed_events_read_back_in_seq_order(
) {
    if is_crash_child() {
        child_writer();
    }

    let test_name = std::thread::current()
        .name()
        .expect("libtest names the test thread")
        .to_owned();
    assert!(
        test_name.contains("sigkill"),
        "refusing to spawn an unexpected test: {test_name}"
    );

    let dir = TempDir::new("sigkill");
    let db_path = dir.path.join("events.sqlite");
    let ready_path = dir.path.join("ready");
    assert!(!ready_path.exists());

    let exe = std::env::current_exe().expect("current test executable");
    let mut child = KillOnDrop(
        Command::new(&exe)
            .arg(&test_name)
            .arg("--exact")
            .env("JARVIS_STORE_CHILD", "1")
            .env("JARVIS_STORE_DB", &db_path)
            .env("JARVIS_STORE_READY", &ready_path)
            .current_dir(&dir.path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn child writer"),
    );
    let child_pid = child.0.id();
    assert_ne!(child_pid, std::process::id());
    let stdout_handle = pipe_to_string(child.0.stdout.take().expect("stdout"));
    let stderr_handle = pipe_to_string(child.0.stderr.take().expect("stderr"));

    let started = Instant::now();
    loop {
        if ready_path.exists() {
            break;
        }
        if let Some(status) = child.0.try_wait().expect("poll child") {
            let (stdout, stderr) = join_output(stdout_handle, stderr_handle);
            panic!(
                "child exited before the commit was signaled ({status})\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = Command::new("/bin/kill")
                .args(["-9", &child_pid.to_string()])
                .status();
            let _ = child.0.wait();
            let (stdout, stderr) = join_output(stdout_handle, stderr_handle);
            panic!(
                "timed out waiting for the child to commit\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
        }
        thread::sleep(Duration::from_millis(20));
    }

    let ready = fs::read_to_string(&ready_path).expect("read ready file");
    assert_eq!(ready, "committed\n");

    let kill = Command::new("/bin/kill")
        .args(["-9", &child_pid.to_string()])
        .status()
        .expect("run /bin/kill -9");
    assert!(kill.success(), "/bin/kill -9 failed: {kill}");
    let exit = child.0.wait().expect("wait for SIGKILL");
    assert_eq!(
        exit.signal(),
        Some(9),
        "child was not killed with SIGKILL: {exit}"
    );
    let _ = join_output(stdout_handle, stderr_handle);

    let expected = crash_events();
    let store = EventStore::open(&db_path).expect("reopen after SIGKILL");
    let got = store.read(CRASH_CARD).expect("read after SIGKILL");
    assert_eq!(got.len(), CRASH_COUNT as usize, "event count after SIGKILL");
    assert_eq!(got.len(), expected.len());
    for (index, (actual, want)) in got.iter().zip(expected.iter()).enumerate() {
        assert_eq!(actual.seq, index as u64 + 1, "seq order at {index}");
        assert_eq!(actual, want, "event mismatch at {index}");
    }

    let conn = rusqlite::Connection::open(&db_path).expect("inspect sqlite after SIGKILL");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .expect("count rows");
    assert_eq!(count, 10_000, "sqlite row count after SIGKILL");
    let mut stmt = conn
        .prepare("SELECT seq FROM events ORDER BY seq ASC")
        .expect("prepare seq query");
    let seqs: Vec<i64> = stmt
        .query_map([], |row| row.get(0))
        .expect("query seqs")
        .map(|row| row.expect("seq row"))
        .collect();
    assert_eq!(seqs.len(), 10_000);
    for (index, seq) in seqs.iter().enumerate() {
        assert_eq!(*seq, index as i64 + 1, "sqlite seq order at {index}");
    }
}

#[test]
fn there_is_no_update_or_delete_api_on_the_events_table() {
    assert!(
        mutation_at(r#"let _ = "DELETE FROM events";"#).is_some(),
        "scanner must notice a DELETE statement"
    );
    assert!(
        mutation_at(r#"conn.execute("UPDATE events SET kind = 'x'", [])"#).is_some(),
        "scanner must notice an UPDATE statement"
    );
    assert!(
        mutation_at("r#\"DELETE FROM events\"#").is_some(),
        "scanner must notice a raw-string DELETE statement"
    );
    assert!(
        mutation_at("// DELETE FROM events\nlet ok = 1;\n").is_none(),
        "comments are not statements"
    );
    assert!(
        mutation_at("/* UPDATE events SET a = 1 */\nlet ok = 1;\n").is_none(),
        "block comments are not statements"
    );
    assert!(
        mutation_at(
            "#[cfg(test)]\nmod tests {\n    fn t() { let _ = \"DELETE FROM events\"; }\n}\nlet ok = 1;\n"
        )
        .is_none(),
        "test modules are not the public crate"
    );
    assert!(
        mutation_at("fn f<'static_lifetime>(x: &'static_lifetime str) -> &'static_lifetime str { let _ = \"DELETE FROM events\"; x }\n").is_some(),
        "lifetimes must not hide a DELETE statement"
    );
    assert!(
        mutation_at("INSERT INTO events (id) VALUES (?1);\nSELECT body FROM events;\n").is_none(),
        "insert and select are not mutation statements"
    );

    let files = crate_rust_files();
    assert!(!files.is_empty(), "scanner found no crate source");
    let mut scanned_bytes = 0usize;
    for path in &files {
        let text = fs::read_to_string(path).unwrap_or_else(|err| {
            panic!("read {}: {err}", path.display());
        });
        assert!(!text.trim().is_empty(), "{} is empty", path.display());
        scanned_bytes += text.len();
        let code = non_test_rust(&text);
        if let Some(hit) = mutation_at(&code) {
            panic!(
                "{} contains a SQL UPDATE or DELETE statement near: {hit}",
                path.display()
            );
        }
        for name in public_fn_names(&code) {
            let lower = name.to_ascii_lowercase();
            assert!(
                !lower.starts_with("update") && !lower.starts_with("delete"),
                "{} exports mutating function {name}",
                path.display()
            );
        }
    }
    assert!(scanned_bytes > 0);
}

fn is_crash_child() -> bool {
    std::env::var("JARVIS_STORE_CHILD").ok().as_deref() == Some("1")
}

fn child_writer() -> ! {
    let store = match child_main() {
        Ok(store) => store,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };
    // Hold the connection open. SIGKILL must not be preceded by a clean
    // sqlite shutdown; the transaction is already committed.
    let _held_open = store;
    park_until_killed();
}

fn child_main() -> Result<EventStore, String> {
    let db = std::env::var("JARVIS_STORE_DB").map_err(|err| err.to_string())?;
    let ready = std::env::var("JARVIS_STORE_READY").map_err(|err| err.to_string())?;
    let store = EventStore::open(&db).map_err(|err| err.to_string())?;
    let events = crash_events();
    store.append_all(&events).map_err(|err| err.to_string())?;
    // A second connection cannot see uncommitted rows. This check returns
    // only after the writer's transaction has committed.
    {
        let checker = EventStore::open(&db).map_err(|err| err.to_string())?;
        let committed = checker.read(CRASH_CARD).map_err(|err| err.to_string())?;
        if committed != events {
            return Err(format!(
                "second connection saw {} events after commit, expected {}",
                committed.len(),
                events.len()
            ));
        }
    }
    write_ready(&ready)?;
    Ok(store)
}

fn write_ready(ready: &str) -> Result<(), String> {
    let tmp = format!("{ready}.tmp");
    {
        let mut file = fs::File::create(&tmp).map_err(|err| err.to_string())?;
        file.write_all(b"committed\n")
            .map_err(|err| err.to_string())?;
        file.sync_all().map_err(|err| err.to_string())?;
    }
    fs::rename(&tmp, ready).map_err(|err| err.to_string())
}

fn park_until_killed() -> ! {
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

fn crash_events() -> Vec<Envelope> {
    (1..=CRASH_COUNT)
        .map(|seq| {
            envelope(
                &format!("ev-{seq}"),
                CRASH_CARD,
                seq,
                EventKind::IdeaCaptured {
                    title: format!("idea {seq}"),
                },
            )
        })
        .collect()
}

fn envelope(id: &str, card_id: &str, seq: u64, kind: EventKind) -> Envelope {
    Envelope {
        id: id.to_owned(),
        seq,
        ts_ms: 1_735_689_600_000 + i64::try_from(seq).expect("seq fits i64"),
        corr: Correlation {
            org_id: "amaris".to_owned(),
            project_id: "jarvis".to_owned(),
            card_id: card_id.to_owned(),
            ..Correlation::default()
        },
        kind,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Column {
    name: &'static str,
    declared_type: &'static str,
    notnull: bool,
    primary_key: bool,
}

fn table_columns(conn: &rusqlite::Connection) -> Vec<Column> {
    let mut stmt = conn
        .prepare("SELECT name, type, \"notnull\", pk FROM pragma_table_info('events') ORDER BY cid")
        .expect("pragma table_info");
    stmt.query_map([], |row| {
        let name: String = row.get(0)?;
        let declared_type: String = row.get(1)?;
        let notnull: i64 = row.get(2)?;
        let pk: i64 = row.get(3)?;
        Ok((name, declared_type, notnull, pk))
    })
    .expect("query columns")
    .map(|row| {
        let (name, declared_type, notnull, pk) = row.expect("column row");
        Column {
            name: match name.as_str() {
                "id" => "id",
                "org_id" => "org_id",
                "project_id" => "project_id",
                "card_id" => "card_id",
                "seq" => "seq",
                "ts_ms" => "ts_ms",
                "kind" => "kind",
                "body" => "body",
                other => panic!("unexpected column {other}"),
            },
            declared_type: match declared_type.as_str() {
                "TEXT" => "TEXT",
                "INTEGER" => "INTEGER",
                "JSON" => "JSON",
                other => panic!("unexpected type {other} for {name}"),
            },
            notnull: notnull == 1,
            primary_key: pk == 1,
        }
    })
    .collect()
}

fn unique_index_columns(conn: &rusqlite::Connection, index_name: &str) -> Vec<String> {
    let (unique, origin): (i64, String) = conn
        .query_row(
            "SELECT \"unique\", origin FROM pragma_index_list('events') WHERE name = ?1",
            [index_name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap_or_else(|err| panic!("missing unique index {index_name}: {err}"));
    assert_eq!(unique, 1, "{index_name} is not unique");
    assert_eq!(
        origin, "c",
        "{index_name} was not created with CREATE INDEX"
    );

    let mut stmt = conn
        .prepare("SELECT name FROM pragma_index_info(?1) ORDER BY seqno")
        .expect("pragma index_info");
    stmt.query_map([index_name], |row| row.get(0))
        .expect("query index columns")
        .map(|name| name.expect("index column"))
        .collect()
}

struct StoredRow {
    id: String,
    org_id: String,
    project_id: String,
    card_id: String,
    seq: i64,
    ts_ms: i64,
    kind: String,
    body: String,
}

fn stored_rows(conn: &rusqlite::Connection, card_id: &str) -> Vec<StoredRow> {
    let mut stmt = conn
        .prepare(
            "SELECT id, org_id, project_id, card_id, seq, ts_ms, kind, body
             FROM events WHERE card_id = ?1 ORDER BY seq ASC",
        )
        .expect("select rows");
    stmt.query_map([card_id], |row| {
        Ok(StoredRow {
            id: row.get(0)?,
            org_id: row.get(1)?,
            project_id: row.get(2)?,
            card_id: row.get(3)?,
            seq: row.get(4)?,
            ts_ms: row.get(5)?,
            kind: row.get(6)?,
            body: row.get(7)?,
        })
    })
    .expect("query rows")
    .map(|row| row.expect("stored row"))
    .collect()
}

fn assert_stored_row(row: &StoredRow, event: &Envelope, kind: &str) {
    assert_eq!(row.id, event.id);
    assert_eq!(row.org_id, event.corr.org_id);
    assert_eq!(row.project_id, event.corr.project_id);
    assert_eq!(row.card_id, event.corr.card_id);
    assert_eq!(row.seq, i64::try_from(event.seq).unwrap());
    assert_eq!(row.ts_ms, event.ts_ms);
    assert_eq!(row.kind, kind);
    assert_eq!(row.body, serde_json::to_string(event).unwrap());
    let parsed: Envelope = serde_json::from_str(&row.body).unwrap();
    assert_eq!(parsed, *event);
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "jarvis-store-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| {
            panic!("create {}: {err}", path.display());
        });
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = Command::new("/bin/kill")
                .args(["-9", &self.0.id().to_string()])
                .status();
            let _ = self.0.wait();
        }
    }
}

fn pipe_to_string(pipe: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let mut pipe = pipe;
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn join_output(
    stdout: thread::JoinHandle<String>,
    stderr: thread::JoinHandle<String>,
) -> (String, String) {
    let stdout = stdout.join().unwrap_or_else(|_| "<stdout failed>".into());
    let stderr = stderr.join().unwrap_or_else(|_| "<stderr failed>".into());
    (stdout, stderr)
}

fn crate_rust_files() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    collect_rust_files(&root.join("src"), &mut files);
    let build_rs = root.join("build.rs");
    if build_rs.is_file() {
        files.push(build_rs);
    }
    files.sort();
    files
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|err| {
        panic!("read {}: {err}", dir.display());
    });
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn mutation_at(src: &str) -> Option<String> {
    let code = non_test_rust(src);
    for word in ["update", "delete"] {
        if let Some(index) = find_word(&code, word) {
            return Some(snippet(&code, index));
        }
    }
    None
}

fn public_fn_names(code: &str) -> Vec<String> {
    let mut names = Vec::new();
    for marker in ["pub fn ", "pub unsafe fn "] {
        let mut rest = code;
        while let Some(index) = rest.find(marker) {
            rest = &rest[index + marker.len()..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                names.push(name);
            }
        }
    }
    names
}

fn non_test_rust(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if starts_with(bytes, i, b"#[cfg(test)]") {
            i += "#[cfg(test)]".len();
            i = skip_item(bytes, i);
            continue;
        }
        if starts_with(bytes, i, b"//") {
            i = skip_line(bytes, i);
            out.push(b'\n');
            continue;
        }
        if starts_with(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            out.push(b' ');
            continue;
        }
        if let Some(end) = end_of_literal(bytes, i) {
            out.extend_from_slice(&bytes[i..end]);
            i = end;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).expect("crate source is utf-8")
}

fn skip_item(bytes: &[u8], mut i: usize) -> usize {
    loop {
        i = skip_ws(bytes, i);
        if starts_with(bytes, i, b"//") {
            i = skip_line(bytes, i);
            continue;
        }
        if starts_with(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if starts_with(bytes, i, b"#") {
            i = skip_attribute(bytes, i);
            continue;
        }
        break;
    }
    let mut depth = 0i32;
    let mut saw_brace = false;
    while i < bytes.len() {
        if starts_with(bytes, i, b"//") {
            i = skip_line(bytes, i);
            continue;
        }
        if starts_with(bytes, i, b"/*") {
            i = skip_block_comment(bytes, i);
            continue;
        }
        if let Some(end) = end_of_literal(bytes, i) {
            i = end;
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                saw_brace = true;
            }
            b'}' => {
                depth -= 1;
                if saw_brace && depth <= 0 {
                    return i + 1;
                }
            }
            b';' if depth == 0 && !saw_brace => return i + 1,
            _ => {}
        }
        i += 1;
    }
    i
}

fn skip_attribute(bytes: &[u8], i: usize) -> usize {
    let mut j = i;
    if bytes.get(j) == Some(&b'#') {
        j += 1;
    }
    if bytes.get(j) == Some(&b'!') {
        j += 1;
    }
    if bytes.get(j) != Some(&b'[') {
        return i + 1;
    }
    let mut depth = 0i32;
    while j < bytes.len() {
        match bytes[j] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    bytes.len()
}

fn end_of_literal(bytes: &[u8], i: usize) -> Option<usize> {
    if i > 0 && is_ident(bytes[i - 1]) && bytes[i] != b'"' && bytes[i] != b'\'' {
        return None;
    }
    let mut j = i;
    if bytes.get(j) == Some(&b'b') || bytes.get(j) == Some(&b'c') {
        let prev_ok = j == 0 || !is_ident(bytes[j - 1]);
        if prev_ok {
            j += 1;
        } else {
            return None;
        }
    }
    if bytes.get(j) == Some(&b'r') && (j == 0 || !is_ident(bytes[j - 1]) || j != i) {
        if let Some(end) = end_of_raw_string(bytes, j) {
            return Some(end);
        }
    }
    if bytes.get(j) == Some(&b'"') {
        return Some(end_of_string(bytes, j));
    }
    if bytes.get(j) == Some(&b'\'') {
        return Some(end_of_lifetime_or_char(bytes, j));
    }
    None
}

fn end_of_raw_string(bytes: &[u8], i: usize) -> Option<usize> {
    if bytes.get(i) != Some(&b'r') {
        return None;
    }
    let mut j = i + 1;
    let mut hashes = 0usize;
    while bytes.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    if bytes.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;
    while j < bytes.len() {
        if bytes[j] == b'"' && has_hashes(&bytes[j + 1..], hashes) {
            return Some(j + 1 + hashes);
        }
        j += 1;
    }
    Some(bytes.len())
}

fn has_hashes(bytes: &[u8], hashes: usize) -> bool {
    bytes.len() >= hashes && bytes[..hashes].iter().all(|byte| *byte == b'#')
}

fn end_of_string(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j = (j + 2).min(bytes.len());
            continue;
        }
        if bytes[j] == b'"' {
            return j + 1;
        }
        if bytes[j] == b'\n' {
            return j;
        }
        j += 1;
    }
    bytes.len()
}

fn end_of_lifetime_or_char(bytes: &[u8], i: usize) -> usize {
    if bytes.get(i + 1) == Some(&b'\\') {
        return end_of_char(bytes, i);
    }
    if bytes.get(i + 1).is_some_and(|c| is_ident_start(*c)) {
        let mut j = i + 1;
        j += 1;
        while j < bytes.len() && is_ident(bytes[j]) {
            j += 1;
        }
        if j == i + 2 && bytes.get(j) == Some(&b'\'') {
            return j + 1;
        }
        return j;
    }
    end_of_char(bytes, i)
}

fn end_of_char(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j = (j + 2).min(bytes.len());
            continue;
        }
        if bytes[j] == b'\'' {
            return j + 1;
        }
        if bytes[j] == b'\n' {
            return j;
        }
        j += 1;
    }
    bytes.len()
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_line(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    if i < bytes.len() {
        i += 1;
    }
    i
}

fn skip_block_comment(bytes: &[u8], i: usize) -> usize {
    let mut j = i + 2;
    while j + 1 < bytes.len() {
        if bytes[j] == b'*' && bytes[j + 1] == b'/' {
            return j + 2;
        }
        j += 1;
    }
    bytes.len()
}

fn starts_with(bytes: &[u8], i: usize, prefix: &[u8]) -> bool {
    bytes.get(i..).is_some_and(|rest| rest.starts_with(prefix))
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn find_word(haystack: &str, word: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let needle = word.as_bytes();
    if needle.is_empty() || bytes.len() < needle.len() {
        return None;
    }
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            let before = i == 0 || !is_ident(bytes[i - 1]);
            let after = i + needle.len();
            let after_ok = after == bytes.len() || !is_ident(bytes[after]);
            if before && after_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn snippet(src: &str, index: usize) -> String {
    let start = floor_char(src, index.saturating_sub(40));
    let end = ceil_char(src, (index + 40).min(src.len()));
    src[start..end].replace('\n', " ")
}

fn floor_char(src: &str, mut index: usize) -> usize {
    while index > 0 && !src.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_char(src: &str, mut index: usize) -> usize {
    while index < src.len() && !src.is_char_boundary(index) {
        index += 1;
    }
    index
}
