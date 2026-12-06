//! Acceptance tests for US-006. Each test name states its criterion.
//!
//! The daemon is the real `jarvisd` binary. Import and board reads are real
//! HTTP calls. The restart test kills the process with SIGKILL and starts a
//! new process on the same data directory.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jarvis_board::{Board, Estimator, Lane};
use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use serde_json::Value;

const FR_31_LANES: [&str; 12] = [
    "ideas",
    "specced",
    "ready",
    "working",
    "needs_you",
    "review",
    "qa",
    "ready_to_merge",
    "merged",
    "shipped",
    "learned",
    "dropped",
];

/// `GET /v1/projects/{id}/board` returns lanes in the order used by `jarvis_board`
/// (the FR-3.1 order already implemented on `Board::lanes`) with cards and ETA
/// fields (`p50_ms`, `p80_ms`, or null when ETA is None).
#[test]
fn get_v1_projects_id_board_returns_lanes_in_the_order_used_by_jarvis_board_with_cards_and_eta_fields(
) {
    let events = scenario("lane-order");
    let dir = TempDir::new("lanes");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();

    let imported = daemon.post_import("lane-order", &jsonl(&events));
    assert_eq!(imported["stored"], events.len());
    assert_eq!(imported["rejections"], 1);

    let board = daemon.board("lane-order");
    assert_projection(&events, &board);

    let needs_you = card_ids(&board, "needs_you");
    assert_eq!(
        needs_you,
        vec!["m-long".to_owned(), "a-short".to_owned()],
        "Needs you must follow Board::lanes: longest wait first"
    );
    let ideas = card_ids(&board, "ideas");
    assert_eq!(
        ideas,
        vec!["alpha".to_owned(), "zeta".to_owned()],
        "other lanes must follow Board::lanes: card id order"
    );

    let live = card(&board, "working", "live");
    assert!(
        live["eta"]["p50_ms"].is_i64() && live["eta"]["p80_ms"].is_i64(),
        "working card ETA must include p50_ms and p80_ms: {live}"
    );
    assert!(
        card(&board, "needs_you", "m-long")["eta"].is_null(),
        "ETA is null when the estimator returns None"
    );

    let other = daemon.board("someone-else");
    assert_projection(&[], &other);
}

/// Given the daemon restarts, When the board is requested, Then it equals the board before restart.
#[test]
fn given_the_daemon_restarts_when_the_board_is_requested_then_it_equals_the_board_before_restart() {
    let events = scenario("persist");
    let dir = TempDir::new("restart");
    let before = {
        let mut daemon = Daemon::spawn(dir.path());
        daemon.ready();
        let imported = daemon.post_import("persist", &jsonl(&events));
        assert_eq!(imported["stored"], events.len());
        let before = daemon.board("persist");
        assert_projection(&events, &before);
        let db = dir.path().join("events.sqlite");
        let len = fs::metadata(&db)
            .unwrap_or_else(|err| panic!("event log {}: {err}", db.display()))
            .len();
        assert!(len > 0, "event log was not written");
        daemon.sigkill();
        before
    };

    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let after = daemon.board("persist");
    assert_eq!(
        after, before,
        "board after SIGKILL and a new process must equal the board served before the kill"
    );
}

/// `GET /v1/projects/{id}/board/export` downloads the same JSON as
/// `GET /v1/projects/{id}/board`, as an attachment named `board-{id}.json`.
/// Characters that cannot sit in a quoted Content-Disposition filename are replaced.
/// The export does not change the board.
#[test]
fn get_v1_projects_id_board_export_downloads_the_same_board_json_as_an_attachment() {
    let events = scenario("export-demo");
    let dir = TempDir::new("export");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let imported = daemon.post_import("export-demo", &jsonl(&events));
    assert_eq!(imported["stored"], events.len());

    let board = daemon.board("export-demo");
    let (status, headers, raw) = daemon.get_raw("/v1/projects/export-demo/board/export");
    assert_eq!(status, 200, "{headers}\n{raw}");
    assert_eq!(
        header_value(&headers, "content-type"),
        "application/json",
        "{headers}"
    );
    assert_eq!(
        header_value(&headers, "content-disposition"),
        "attachment; filename=\"board-export-demo.json\"",
        "{headers}"
    );
    let exported: Value = serde_json::from_str(&raw).expect("export json");
    assert_eq!(
        exported, board,
        "export body must equal GET /v1/projects/{{id}}/board"
    );
    assert_eq!(exported["project_id"], "export-demo");
    assert_eq!(exported["lanes"].as_array().expect("lanes").len(), 12);

    let again = daemon.board("export-demo");
    assert_eq!(again, board, "export must not change the board projection");

    let (status, headers, raw) = daemon.get_raw("/v1/projects/odd%22name/board/export");
    assert_eq!(status, 200, "{headers}\n{raw}");
    assert_eq!(
        header_value(&headers, "content-disposition"),
        "attachment; filename=\"board-odd-name.json\"",
        "{headers}"
    );
    let odd: Value = serde_json::from_str(&raw).expect("odd export json");
    assert_eq!(odd["project_id"], "odd\"name");
    assert_eq!(odd["lanes"].as_array().expect("lanes").len(), 12);
    let odd_board = daemon.board("odd\"name");
    assert_eq!(odd, odd_board);

    let (status, headers, raw) = daemon.get_raw("/v1/projects/%22/board/export");
    assert_eq!(status, 200, "{headers}\n{raw}");
    assert_eq!(
        header_value(&headers, "content-disposition"),
        "attachment; filename=\"board.json\"",
        "{headers}"
    );
    let blank: Value = serde_json::from_str(&raw).expect("blank export json");
    assert_eq!(blank["project_id"], "\"");
    assert_eq!(
        blank,
        daemon.board("\""),
        "a project id with no safe filename characters still downloads its board"
    );
}

/// Archive hides the card, restore puts it back on the same lane, and both survive a restart.
#[test]
fn archive_and_restore_commands_project_the_board_and_survive_restart() {
    let dir = TempDir::new("archive");
    let before = {
        let mut daemon = Daemon::spawn(dir.path());
        daemon.ready();
        let (status, _) = daemon.post_command(
            "archive",
            &serde_json::json!({
                "action": "idea",
                "org_id": "amaris",
                "card_id": "keep",
                "title": "Keep"
            }),
        );
        assert_eq!(status, 201);
        let (status, _) = daemon.post_command(
            "archive",
            &serde_json::json!({
                "action": "archive",
                "org_id": "amaris",
                "card_id": "keep",
                "reason": "clutter"
            }),
        );
        assert_eq!(status, 201);

        let board = daemon.board("archive");
        assert!(
            !card_ids(&board, "ideas").iter().any(|id| id == "keep"),
            "archived card must leave Ideas: {board}"
        );
        assert_eq!(board["archive"][0]["id"], "keep");
        assert_eq!(board["archive"][0]["lane"], "ideas");
        assert_eq!(board["archive"][0]["archived"], true);
        assert_eq!(board["archive"][0]["archive_reason"], "clutter");
        assert_eq!(board["archive"][0]["title"], "Keep");
        assert_eq!(board["lanes"].as_array().map(Vec::len), Some(12));

        let (status, body) = daemon.post_command(
            "archive",
            &serde_json::json!({
                "action": "archive",
                "org_id": "amaris",
                "card_id": "keep",
                "reason": "again"
            }),
        );
        assert_eq!(status, 409, "{body}");
        assert!(
            body["error"]
                .as_str()
                .unwrap_or("")
                .contains("card_archived"),
            "{body}"
        );
        let board = daemon.board("archive");
        assert_eq!(board["archive"].as_array().map(Vec::len), Some(1));
        daemon.sigkill();
        board
    };

    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let after = daemon.board("archive");
    assert_eq!(after["lanes"], before["lanes"]);
    assert_eq!(after["archive"], before["archive"]);

    let (status, _) = daemon.post_command(
        "archive",
        &serde_json::json!({
            "action": "restore",
            "org_id": "amaris",
            "card_id": "keep"
        }),
    );
    assert_eq!(status, 201);
    let restored = daemon.board("archive");
    assert_eq!(card_ids(&restored, "ideas"), vec!["keep".to_owned()]);
    assert_eq!(restored["archive"].as_array().map(Vec::len), Some(0));
    assert_eq!(restored["lanes"][0]["cards"][0]["archived"], false);
    assert!(restored["lanes"][0]["cards"][0]["archive_reason"].is_null());

    let (status, body) = daemon.post_command(
        "archive",
        &serde_json::json!({
            "action": "restore",
            "org_id": "amaris",
            "card_id": "keep"
        }),
    );
    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("card_restored"),
        "{body}"
    );
    assert_eq!(
        card_ids(&daemon.board("archive"), "ideas"),
        vec!["keep".to_owned()]
    );

    let log = "\
{\"id\":\"e1\",\"seq\":1,\"ts_ms\":10,\"org_id\":\"amaris\",\"project_id\":\"replay\",\"card_id\":\"gone\",\"kind\":{\"type\":\"idea_captured\",\"title\":\"Gone\"}}\n\
{\"id\":\"e2\",\"seq\":2,\"ts_ms\":11,\"org_id\":\"amaris\",\"project_id\":\"replay\",\"card_id\":\"gone\",\"kind\":{\"type\":\"dropped\",\"reason\":\"no\"}}\n\
{\"id\":\"e3\",\"seq\":3,\"ts_ms\":12,\"org_id\":\"amaris\",\"project_id\":\"replay\",\"card_id\":\"gone\",\"kind\":{\"type\":\"card_archived\",\"reason\":\"clutter\"}}\n\
{\"id\":\"b1\",\"seq\":1,\"ts_ms\":10,\"org_id\":\"amaris\",\"project_id\":\"replay\",\"card_id\":\"back\",\"kind\":{\"type\":\"idea_captured\",\"title\":\"Back\"}}\n\
{\"id\":\"b2\",\"seq\":2,\"ts_ms\":11,\"org_id\":\"amaris\",\"project_id\":\"replay\",\"card_id\":\"back\",\"kind\":{\"type\":\"card_archived\",\"reason\":\"hold\"}}\n\
{\"id\":\"b3\",\"seq\":3,\"ts_ms\":12,\"org_id\":\"amaris\",\"project_id\":\"replay\",\"card_id\":\"back\",\"kind\":{\"type\":\"card_restored\"}}\n";
    let imported = daemon.post_import("replay", log);
    assert_eq!(imported["stored"], 6);
    assert_eq!(imported["rejections"], 0);
    let replay = daemon.board("replay");
    assert!(
        !card_ids(&replay, "dropped").iter().any(|id| id == "gone"),
        "archived dropped card must leave the Dropped column"
    );
    assert_eq!(replay["archive"][0]["id"], "gone");
    assert_eq!(replay["archive"][0]["lane"], "dropped");
    assert_eq!(card_ids(&replay, "ideas"), vec!["back".to_owned()]);
}

/// Given the sample log `examples/events.jsonl` imported, When the board is requested,
/// Then card `pty-pool` is in lane `needs_you` and one rejection `SameFamilyReview` is listed.
#[test]
fn given_the_sample_log_examples_events_jsonl_imported_when_the_board_is_requested_then_pty_pool_is_in_needs_you_and_one_rejection_same_family_review_is_listed(
) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/events.jsonl");
    let path = fs::canonicalize(&path)
        .unwrap_or_else(|err| panic!("sample log {}: {err}", path.display()));
    assert!(
        path.ends_with("examples/events.jsonl"),
        "sample log path {}",
        path.display()
    );
    assert!(
        !path.to_string_lossy().contains("scaffold"),
        "sample log must be the repo-root file, got {}",
        path.display()
    );
    let raw = fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let text = String::from_utf8(raw.clone()).expect("sample log is utf-8");
    let lines = text.lines().filter(|line| !line.trim().is_empty()).count();

    let dir = TempDir::new("sample");
    let mut daemon = Daemon::spawn(dir.path());
    daemon.ready();
    let imported = daemon.post_import("jarvis", &text);
    assert_eq!(imported["stored"], lines);
    assert_eq!(imported["rejections"], 1);

    let board = daemon.board("jarvis");
    let found: Vec<&str> = board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .filter(|lane| {
            lane["cards"]
                .as_array()
                .expect("cards")
                .iter()
                .any(|card| card["id"] == "pty-pool")
        })
        .map(|lane| lane["lane"].as_str().expect("lane name"))
        .collect();
    assert_eq!(found, vec!["needs_you"], "pty-pool lanes: {found:?}");

    let rejected = board["rejected"].as_array().expect("rejected");
    assert_eq!(rejected.len(), 1, "rejected: {rejected:?}");
    assert_eq!(rejected[0]["reason"], "SameFamilyReview");
}

fn scenario(project_id: &str) -> Vec<Envelope> {
    let mut feed = Feed::new(project_id);
    for index in 0..5 {
        let card = format!("done{index}");
        happy(&mut feed, &card, index * 1_000_000, 100 * (index + 1));
    }
    feed.push(
        "live",
        9_000_000,
        EventKind::IdeaCaptured {
            title: "live".into(),
        },
    )
    .push(
        "live",
        9_000_001,
        EventKind::SpecApproved {
            spec_ref: "openspec/live".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
    )
    .push("live", 9_000_002, EventKind::TaskReady)
    .push("live", 9_000_003, started(ModelFamily::Anthropic));

    // Waits differ, and the ids sort in the opposite order of the wait.
    needs_you(&mut feed, "m-long", 10_000);
    needs_you(&mut feed, "a-short", 80_000);

    feed.push(
        "zeta",
        1,
        EventKind::IdeaCaptured {
            title: "zeta".into(),
        },
    )
    .push(
        "alpha",
        2,
        EventKind::IdeaCaptured {
            title: "alpha".into(),
        },
    );

    feed.push(
        "same-fam",
        100,
        EventKind::IdeaCaptured {
            title: "same-fam".into(),
        },
    )
    .push(
        "same-fam",
        101,
        EventKind::SpecApproved {
            spec_ref: "openspec/same-fam".into(),
            size: TaskSize::S,
            touched_paths: vec![],
        },
    )
    .push("same-fam", 102, EventKind::TaskReady)
    .push("same-fam", 103, started(ModelFamily::Anthropic))
    .push("same-fam", 200, EventKind::AgentFinished)
    .push(
        "same-fam",
        300,
        EventKind::ReviewVerdict {
            family: ModelFamily::Anthropic,
            passed: true,
            head_sha: "abc".into(),
        },
    );

    let events = feed.events;
    let raw = jsonl(&events);
    let parsed = jarvis_events::parse_jsonl(&raw).expect("scenario jsonl");
    assert_eq!(parsed, events);
    events
}

fn happy(feed: &mut Feed, card: &str, t0: i64, step: i64) {
    feed.push(card, t0, EventKind::IdeaCaptured { title: card.into() })
        .push(
            card,
            t0 + 1,
            EventKind::SpecApproved {
                spec_ref: format!("openspec/{card}"),
                size: TaskSize::S,
                touched_paths: vec![],
            },
        )
        .push(card, t0 + 2, EventKind::TaskReady)
        .push(card, t0 + 3, started(ModelFamily::Anthropic))
        .push(card, t0 + 3 + step, EventKind::AgentFinished)
        .push(
            card,
            t0 + 3 + 2 * step,
            EventKind::ReviewVerdict {
                family: ModelFamily::OpenAi,
                passed: true,
                head_sha: "abc".into(),
            },
        )
        .push(
            card,
            t0 + 3 + 3 * step,
            EventKind::QaResult {
                passed: true,
                evidence: format!("qa/{card}"),
            },
        );
}

fn needs_you(feed: &mut Feed, card: &str, entered_ms: i64) {
    feed.push(card, 1, EventKind::IdeaCaptured { title: card.into() })
        .push(
            card,
            2,
            EventKind::SpecApproved {
                spec_ref: format!("openspec/{card}"),
                size: TaskSize::S,
                touched_paths: vec![],
            },
        )
        .push(card, 3, EventKind::TaskReady)
        .push(card, 4, started(ModelFamily::Google))
        .push(
            card,
            entered_ms,
            EventKind::AgentNeedsInput {
                reason: format!("permission: {card}"),
            },
        );
}

fn started(family: ModelFamily) -> EventKind {
    EventKind::AgentStarted {
        family,
        workspace: Workspace::Worktree {
            path: "/wt/x".into(),
        },
        branch: "jarvis/x".into(),
    }
}

fn assert_projection(events: &[Envelope], board: &Value) {
    let mut oracle = Board::default();
    oracle.apply_all(events);
    let now_ms = 1_700_000_000_000;
    let lanes = oracle.lanes(now_ms);
    let estimator = Estimator::from_board(&oracle);

    let from_library: Vec<String> = Lane::ALL
        .iter()
        .map(|lane| {
            serde_json::to_value(lane)
                .expect("lane")
                .as_str()
                .expect("lane name")
                .to_owned()
        })
        .collect();
    assert_eq!(from_library, FR_31_LANES);

    let got_lanes = board["lanes"].as_array().expect("lanes");
    let got_names: Vec<&str> = got_lanes
        .iter()
        .map(|lane| lane["lane"].as_str().expect("lane name"))
        .collect();
    assert_eq!(got_names, FR_31_LANES);

    let mut saw_eta = false;
    let mut saw_null = false;
    let mut seen_cards = 0usize;
    for (lane, lane_json) in Lane::ALL.iter().zip(got_lanes) {
        let expected: Vec<&str> = lanes
            .get(lane)
            .map(|cards| cards.iter().map(|card| card.id.as_str()).collect())
            .unwrap_or_default();
        let got = card_ids_in(lane_json);
        assert_eq!(got, expected, "lane {}", lane_json["lane"]);
        for card_json in lane_json["cards"].as_array().expect("cards") {
            let id = card_json["id"].as_str().expect("card id");
            let card = &oracle.cards[id];
            match estimator.eta(card) {
                Some(eta) => {
                    assert_eq!(
                        card_json["eta"]["p50_ms"].as_i64(),
                        Some(eta.p50_ms),
                        "{id}"
                    );
                    assert_eq!(
                        card_json["eta"]["p80_ms"].as_i64(),
                        Some(eta.p80_ms),
                        "{id}"
                    );
                    saw_eta = true;
                }
                None => {
                    assert!(card_json["eta"].is_null(), "{id} eta {}", card_json["eta"]);
                    saw_null = true;
                }
            }
            assert_eq!(card_json["archived"], false, "{id}");
            assert!(card_json["archive_reason"].is_null(), "{id}");
            seen_cards += 1;
        }
    }
    let expected_archive: Vec<&str> = oracle
        .archive()
        .iter()
        .map(|card| card.id.as_str())
        .collect();
    let got_archive_rows = board["archive"].as_array().expect("archive");
    let got_archive: Vec<&str> = got_archive_rows
        .iter()
        .map(|card| card["id"].as_str().expect("id"))
        .collect();
    assert_eq!(got_archive, expected_archive);
    for card_json in got_archive_rows {
        let id = card_json["id"].as_str().expect("id");
        assert_eq!(card_json["archived"], true, "{id}");
        let card = &oracle.cards[id];
        assert_eq!(
            card_json["lane"],
            serde_json::to_value(card.lane).expect("lane")
        );
    }
    assert_eq!(seen_cards + got_archive.len(), oracle.cards.len());
    if oracle
        .cards
        .values()
        .any(|card| estimator.eta(card).is_some())
    {
        assert!(saw_eta, "expected a card with p50_ms and p80_ms");
    }
    if oracle
        .cards
        .values()
        .any(|card| estimator.eta(card).is_none())
    {
        assert!(saw_null, "expected a card whose ETA is null");
    }

    let mut expected_rejected: Vec<(String, String)> = oracle
        .rejected
        .iter()
        .map(|(event_id, reason)| {
            (
                event_id.clone(),
                serde_json::to_string(reason).expect("rejection"),
            )
        })
        .collect();
    expected_rejected.sort();
    let mut got_rejected: Vec<(String, String)> = board["rejected"]
        .as_array()
        .expect("rejected")
        .iter()
        .map(|row| {
            (
                row["event_id"].as_str().expect("event id").to_owned(),
                serde_json::to_string(&row["reason"]).expect("reason"),
            )
        })
        .collect();
    got_rejected.sort();
    assert_eq!(got_rejected, expected_rejected);
}

fn card_ids(board: &Value, lane: &str) -> Vec<String> {
    card_ids_in(find_lane(board, lane))
}

fn card_ids_in(lane: &Value) -> Vec<String> {
    lane["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|card| card["id"].as_str().expect("id").to_owned())
        .collect()
}

fn card<'a>(board: &'a Value, lane: &str, id: &str) -> &'a Value {
    find_lane(board, lane)["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .find(|card| card["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in {lane}"))
}

fn find_lane<'a>(board: &'a Value, lane: &str) -> &'a Value {
    board["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find(|item| item["lane"] == lane)
        .unwrap_or_else(|| panic!("missing lane {lane}"))
}

fn jsonl(events: &[Envelope]) -> String {
    let mut raw = String::new();
    for event in events {
        raw.push_str(&serde_json::to_string(event).expect("event json"));
        raw.push('\n');
    }
    raw
}

struct Feed {
    project_id: String,
    seq: u64,
    events: Vec<Envelope>,
}

impl Feed {
    fn new(project_id: &str) -> Self {
        Self {
            project_id: project_id.to_owned(),
            seq: 0,
            events: Vec::new(),
        }
    }

    fn push(&mut self, card: &str, ts: i64, kind: EventKind) -> &mut Self {
        self.seq += 1;
        let seq = self.seq;
        self.events.push(Envelope {
            id: format!("e{seq}"),
            seq,
            ts_ms: ts,
            corr: Correlation {
                org_id: "amaris".into(),
                project_id: self.project_id.clone(),
                card_id: card.to_owned(),
                agent_id: Some("devon".into()),
                ..Default::default()
            },
            kind,
        });
        self
    }
}

struct Daemon {
    data_dir: PathBuf,
    port: u16,
    child: Option<Child>,
    stdout: Option<JoinHandle<String>>,
    stderr: Option<JoinHandle<String>>,
}

impl Daemon {
    fn spawn(data_dir: &Path) -> Self {
        let mut daemon = Self {
            data_dir: data_dir.to_path_buf(),
            port: 0,
            child: None,
            stdout: None,
            stderr: None,
        };
        daemon.launch();
        daemon
    }

    /// Bind an ephemeral port and start `jarvisd`. Parallel tests can take the
    /// port between the probe and this bind; [`Self::ready`] starts again when
    /// that happens.
    fn launch(&mut self) {
        let port = free_port();
        let port_arg = port.to_string();
        let mut child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port_arg, "--data-dir"])
            .arg(&self.data_dir)
            .current_dir(&self.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn jarvisd");
        self.stdout = Some(pipe_to_string(child.stdout.take().expect("stdout")));
        self.stderr = Some(pipe_to_string(child.stderr.take().expect("stderr")));
        self.child = Some(child);
        self.port = port;
    }

    fn ready(&mut self) {
        let mut last = String::from("not tried");
        for attempt in 1..=8 {
            if let Err(stderr) = self.wait_until_accepting() {
                if stderr.contains("in use") && attempt < 8 {
                    self.launch();
                    last = stderr;
                    continue;
                }
                panic!(
                    "jarvisd exited before accepting on 127.0.0.1:{}\n{stderr}",
                    self.port
                );
            }
            let start = Instant::now();
            let mut retry = false;
            while start.elapsed() < Duration::from_secs(5) {
                if self.try_wait().is_some() {
                    let (stdout, stderr) = self.output();
                    if stderr.contains("in use") && attempt < 8 {
                        self.launch();
                        retry = true;
                        last = stderr;
                        break;
                    }
                    panic!("jarvisd exited before health\nstdout:\n{stdout}\nstderr:\n{stderr}");
                }
                match http(self.port, "GET", "/v1/health", None) {
                    Ok((200, _, _)) => return,
                    Ok((status, _, body)) => last = format!("{status} {body}"),
                    Err(err) => last = err,
                }
                thread::sleep(Duration::from_millis(20));
            }
            if retry {
                continue;
            }
            break;
        }
        self.kill_and_reap();
        let (stdout, stderr) = self.output();
        panic!("GET /v1/health failed ({last})\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }

    fn post_import(&mut self, project_id: &str, body: &str) -> Value {
        let path = format!("/v1/projects/{project_id}/import");
        let (status, headers, raw) = http(self.port, "POST", &path, Some(body.as_bytes()))
            .unwrap_or_else(|err| {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!("import failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
            });
        assert_eq!(status, 200, "headers:\n{headers}\nbody:\n{raw}");
        serde_json::from_str(&raw).unwrap_or_else(|err| panic!("import json ({err}): {raw}"))
    }

    fn post_command(&mut self, project_id: &str, body: &Value) -> (u16, Value) {
        let raw_body = serde_json::to_string(body).expect("command json");
        let path = format!("/v1/projects/{project_id}/commands");
        let (status, headers, raw) = http_with(
            self.port,
            "POST",
            &path,
            Some(raw_body.as_bytes()),
            "application/json",
        )
        .unwrap_or_else(|err| {
            self.kill_and_reap();
            let (stdout, stderr) = self.output();
            panic!("command failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
        });
        let value = serde_json::from_str(&raw)
            .unwrap_or_else(|err| panic!("command json ({err}): {raw}\n{headers}"));
        (status, value)
    }

    fn board(&mut self, project_id: &str) -> Value {
        let path = format!("/v1/projects/{}/board", encode_path_segment(project_id));
        let (status, headers, raw) = self.get_raw(&path);
        assert_eq!(status, 200, "headers:\n{headers}\nbody:\n{raw}");
        assert!(
            headers.to_ascii_lowercase().contains("application/json"),
            "{headers}"
        );
        serde_json::from_str(&raw).unwrap_or_else(|err| panic!("board json ({err}): {raw}"))
    }

    fn get_raw(&mut self, path: &str) -> (u16, String, String) {
        http(self.port, "GET", path, None).unwrap_or_else(|err| {
            self.kill_and_reap();
            let (stdout, stderr) = self.output();
            panic!("GET {path} failed ({err})\nstdout:\n{stdout}\nstderr:\n{stderr}");
        })
    }

    fn sigkill(&mut self) {
        let child = self.child.as_mut().expect("child");
        let pid = child.id();
        let status = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status()
            .expect("run /bin/kill -9");
        assert!(status.success(), "/bin/kill -9 failed: {status}");
        let exit = child.wait().expect("wait after SIGKILL");
        assert_eq!(
            exit.signal(),
            Some(9),
            "child was not killed with SIGKILL: {exit}"
        );
    }

    fn wait_until_accepting(&mut self) -> Result<(), String> {
        let start = Instant::now();
        loop {
            if self.try_wait().is_some() {
                let (stdout, stderr) = self.output();
                return Err(format!("stdout:\n{stdout}\nstderr:\n{stderr}"));
            }
            let connect_err = match TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
                Duration::from_millis(200),
            ) {
                Ok(_) => return Ok(()),
                Err(err) => err,
            };
            if start.elapsed() > Duration::from_secs(5) {
                self.kill_and_reap();
                let (stdout, stderr) = self.output();
                panic!(
                    "jarvisd did not listen on 127.0.0.1:{} ({connect_err})\nstdout:\n{stdout}\nstderr:\n{stderr}",
                    self.port
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn output(&mut self) -> (String, String) {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                let _ = child.wait();
            }
        }
        let stdout = self
            .stdout
            .take()
            .map(|handle| handle.join().expect("stdout thread"))
            .unwrap_or_default();
        let stderr = self
            .stderr
            .take()
            .map(|handle| handle.join().expect("stderr thread"))
            .unwrap_or_default();
        (stdout, stderr)
    }

    fn try_wait(&mut self) -> Option<std::process::ExitStatus> {
        self.child
            .as_mut()
            .expect("child")
            .try_wait()
            .expect("try_wait")
    }

    fn kill_and_reap(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Ok(Some(_)) => {}
                Err(_) => {}
            }
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr.take() {
            let _ = handle.join();
        }
    }
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
) -> Result<(u16, String, String), String> {
    http_with(port, method, path, body, "application/x-ndjson")
}

fn http_with(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    content_type: &str,
) -> Result<(u16, String, String), String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|err| err.to_string())?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if let Some(body) = body {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(body) = body {
        stream.write_all(body).map_err(|err| err.to_string())?;
    }
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if raw.is_empty() {
                    return Err(err.to_string());
                }
                break;
            }
            Err(err) => return Err(err.to_string()),
        }
        if response_complete(&raw) {
            break;
        }
    }
    parse_http(&raw)
}

fn response_complete(raw: &[u8]) -> bool {
    let Some(header_end) = find_subsequence(raw, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let Some(len) = content_length(&head) else {
        return false;
    };
    raw.len() >= header_end + 4 + len
}

fn parse_http(raw: &[u8]) -> Result<(u16, String, String), String> {
    let text = String::from_utf8(raw.to_vec()).map_err(|err| err.to_string())?;
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("incomplete HTTP response: {text:?}"))?;
    let status_line = head.lines().next().ok_or("missing status line")?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .ok_or("missing status code")?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    let body = if let Some(len) = content_length(head) {
        let bytes = rest.as_bytes();
        if bytes.len() < len {
            return Err(format!("short body: have {} want {len}", bytes.len()));
        }
        String::from_utf8(bytes[..len].to_vec()).map_err(|err| err.to_string())?
    } else {
        rest.to_owned()
    };
    Ok((code, head.to_owned(), body))
}

fn encode_path_segment(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn header_value(head: &str, name: &str) -> String {
    head.lines()
        .skip(1)
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            if key.eq_ignore_ascii_case(name) {
                Some(value.trim().to_owned())
            } else {
                None
            }
        })
        .unwrap_or_default()
}

fn content_length(head: &str) -> Option<usize> {
    head.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn pipe_to_string(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = String::new();
        let _ = pipe.read_to_string(&mut buf);
        buf
    })
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral port");
    listener.local_addr().expect("ephemeral addr").port()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "jarvis-us006-{label}-{}-{n}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|err| panic!("create {}: {err}", path.display()));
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
