//! E7 Control Room acceptance. Each test name states the requirement it checks.
//!
//! SSH attach is asserted to be MOCK. Process fields are read from a proc
//! fixture or from a live `/proc` sample. No test treats a mock attach as a
//! connected session.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use jarvis_control::{
    ControlRoom, HostDraft, HostKind, InspectRequest, ShellOwner, ShellRequest, AGENT_HOST_SHELL,
    CONNECTION_MOCK, DEFAULT_RETENTION_SECS, SEARCH_CAP, SSH_ATTACH_MOCK_REASON,
};

static TEMP: AtomicU64 = AtomicU64::new(0);

fn scratch(label: &str) -> PathBuf {
    let n = TEMP.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("jarvis-e7-{label}-{n}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn draft(label: &str, hostname: &str, card_id: Option<&str>, kind: HostKind) -> HostDraft {
    HostDraft {
        id: None,
        label: label.to_owned(),
        user: "dev".to_owned(),
        hostname: hostname.to_owned(),
        port: Some(22),
        identity_path: None,
        kind,
        card_id: card_id.map(str::to_owned),
    }
}

struct ProcSpec<'a> {
    proc_root: &'a Path,
    pid: u32,
    ppid: u32,
    cwd: &'a Path,
    command: &'a str,
    rss_kb: u64,
    utime: u64,
    stime: u64,
    socket: Option<(u64, u16)>,
}

fn write_proc(spec: ProcSpec<'_>) {
    let ProcSpec {
        proc_root,
        pid,
        ppid,
        cwd,
        command,
        rss_kb,
        utime,
        stime,
        socket,
    } = spec;
    let dir = proc_root.join(pid.to_string());
    fs::create_dir_all(dir.join("fd")).unwrap();
    std::os::unix::fs::symlink(cwd, dir.join("cwd")).unwrap();
    let name = command.split_whitespace().next().unwrap_or("proc");
    fs::write(
        dir.join("status"),
        format!("Name:\t{name}\nPPid:\t{ppid}\nVmRSS:\t   {rss_kb} kB\n"),
    )
    .unwrap();
    fs::write(
        dir.join("stat"),
        format!("{pid} ({name}) S {ppid} 0 0 0 0 0 0 0 0 0 {utime} {stime}\n"),
    )
    .unwrap();
    let mut cmdline = Vec::new();
    for part in command.split(' ') {
        cmdline.extend_from_slice(part.as_bytes());
        cmdline.push(0);
    }
    fs::write(dir.join("cmdline"), cmdline).unwrap();
    let Some((inode, port)) = socket else {
        return;
    };
    std::os::unix::fs::symlink(format!("socket:[{inode}]"), dir.join("fd").join("3")).unwrap();
    let net = proc_root.join("net");
    fs::create_dir_all(&net).unwrap();
    let line = format!(
        "   0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 {inode} 1 0 100 0 0 10 0\n"
    );
    let tcp = net.join("tcp");
    if tcp.exists() {
        let mut existing = fs::read_to_string(&tcp).unwrap();
        existing.push_str(&line);
        fs::write(tcp, existing).unwrap();
    } else {
        fs::write(tcp, format!("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n{line}")).unwrap();
    }
}

/// FR-6.4 The system shall track per session: PID tree, cwd, last command, exit codes, listening ports, CPU and memory.
#[test]
fn fr_6_4_tracks_pid_tree_cwd_last_command_exit_code_listening_ports_cpu_and_memory() {
    let dir = scratch("proc");
    let workspace = dir.join("workspace");
    let outside = dir.join("outside");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let workspace = fs::canonicalize(&workspace).unwrap();
    let proc_root = dir.join("proc");
    fs::create_dir_all(&proc_root).unwrap();
    write_proc(ProcSpec {
        proc_root: &proc_root,
        pid: 10,
        ppid: 1,
        cwd: &workspace,
        command: "sleep 30",
        rss_kb: 2048,
        utime: 10,
        stime: 5,
        socket: None,
    });
    write_proc(ProcSpec {
        proc_root: &proc_root,
        pid: 11,
        ppid: 10,
        cwd: &workspace,
        command: "worker --flag",
        rss_kb: 10,
        utime: 1,
        stime: 1,
        socket: Some((999, 3000)),
    });
    write_proc(ProcSpec {
        proc_root: &proc_root,
        pid: 99,
        ppid: 1,
        cwd: &outside,
        command: "HOST-SECRET-CMD",
        rss_kb: 4,
        utime: 1,
        stime: 1,
        socket: None,
    });

    let mut room = ControlRoom::open(dir.join("state")).unwrap();
    let inspected = room
        .inspect(InspectRequest {
            session_id: "s1".to_owned(),
            pid: 10,
            workspace_root: workspace.clone(),
            proc_root: proc_root.clone(),
        })
        .unwrap();
    let process = &inspected.process;
    assert_eq!(process.pid, 10);
    assert_eq!(process.ppid, 1);
    assert_eq!(process.cwd, workspace.display().to_string());
    assert_eq!(process.command, "sleep 30");
    assert!(!process.exited);
    assert_eq!(process.exit_code, None);
    assert_eq!(process.listening_ports, vec![3000]);
    assert_eq!(
        process.cpu_ticks, 15,
        "utime 10 plus stime 5 from the fixture stat"
    );
    assert_eq!(process.rss_bytes, 2048 * 1024);
    assert_eq!(process.tree.children.len(), 1);
    assert_eq!(process.tree.children[0].pid, 11);
    assert_eq!(process.tree.children[0].ppid, 10);
    assert_eq!(process.tree.children[0].command, "worker --flag");

    let noted = room.note_exit("s1", Some(3)).unwrap();
    assert!(noted.exited);
    assert_eq!(noted.exit_code, Some(3));
    let reopened = ControlRoom::open(dir.join("state")).unwrap();
    let stored = reopened
        .summary()
        .processes
        .into_iter()
        .find(|item| item.session_id == "s1")
        .unwrap();
    assert!(stored.exited);
    assert_eq!(stored.exit_code, Some(3));

    let outside_err = room
        .inspect(InspectRequest {
            session_id: "host".to_owned(),
            pid: 99,
            workspace_root: workspace.clone(),
            proc_root: proc_root.clone(),
        })
        .unwrap_err();
    assert_eq!(outside_err.to_string(), AGENT_HOST_SHELL);
    assert!(!outside_err.to_string().contains("HOST-SECRET-CMD"));

    let other = room.claim_port("other", 3000).unwrap();
    assert!(other.conflict);
    assert_eq!(other.sessions, vec!["other".to_owned(), "s1".to_owned()]);
    assert!(other.sessions.iter().all(|id| id == "other" || id == "s1"));

    let live_dir = scratch("live");
    let mut child = Command::new("sleep")
        .arg("30")
        .current_dir(&live_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let live = room
        .inspect(InspectRequest {
            session_id: "live".to_owned(),
            pid: child.id(),
            workspace_root: live_dir.clone(),
            proc_root: PathBuf::from("/proc"),
        })
        .unwrap();
    assert!(
        live.process.command.contains("sleep"),
        "command was {}",
        live.process.command
    );
    assert!(
        live.process.rss_bytes > 0,
        "rss was {}",
        live.process.rss_bytes
    );
    assert_eq!(
        live.process.cwd,
        fs::canonicalize(&live_dir).unwrap().display().to_string()
    );
    assert_eq!(live.process.pid, child.id());
    assert!(!live.process.exited);
    child.kill().unwrap();
    let status = child.wait().unwrap();
    let noted_live = room.note_exit("live", status.code()).unwrap();
    assert!(noted_live.exited);
    assert_eq!(noted_live.exit_code, status.code());
}

/// FR-6.5 The system shall register SSH hosts and workspace VMs. Live attach stays MOCK and does not open a session.
#[test]
fn fr_6_5_ssh_host_registry_persists_hosts_and_live_attach_is_mock() {
    let dir = scratch("ssh");
    let secret = dir.join("identity");
    fs::write(&secret, "SENTINEL-FILE-BYTES").unwrap();
    let mut room = ControlRoom::open(&dir).unwrap();
    let remote = room
        .register_host(HostDraft {
            identity_path: Some(secret.display().to_string()),
            ..draft("build box", "shell.example", Some("c1"), HostKind::Ssh)
        })
        .unwrap();
    let vm = room
        .register_host(draft(
            "card vm",
            "vm.example",
            Some("c1"),
            HostKind::WorkspaceVm,
        ))
        .unwrap();
    let local = room
        .register_host(draft(
            "this machine",
            "127.0.0.1",
            Some("c1"),
            HostKind::Ssh,
        ))
        .unwrap();
    let unbound = room
        .register_host(draft("loose", "loose.example", None, HostKind::Ssh))
        .unwrap();

    let kinds: Vec<_> = room.hosts().iter().map(|host| host.kind).collect();
    assert!(kinds.contains(&HostKind::Ssh));
    assert!(kinds.contains(&HostKind::WorkspaceVm));
    assert_eq!(room.hosts().len(), 4);

    let started = Instant::now();
    let attached = room.attach(&remote.id, ShellOwner::Agent, "c1").unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "attach took {:?}",
        started.elapsed()
    );
    assert_eq!(attached.connection, CONNECTION_MOCK);
    assert!(!attached.spawned);
    assert_eq!(attached.reason, SSH_ATTACH_MOCK_REASON);
    assert_eq!(attached.host_id, remote.id);

    let vm_attach = room.attach(&vm.id, ShellOwner::Agent, "c1").unwrap();
    assert_eq!(vm_attach.connection, CONNECTION_MOCK);
    assert!(!vm_attach.spawned);

    let local_agent = room.attach(&local.id, ShellOwner::Agent, "c1").unwrap_err();
    assert_eq!(local_agent.to_string(), AGENT_HOST_SHELL);
    let wrong_card = room
        .attach(&remote.id, ShellOwner::Agent, "c2")
        .unwrap_err();
    assert_eq!(wrong_card.to_string(), AGENT_HOST_SHELL);
    let loose = room
        .attach(&unbound.id, ShellOwner::Agent, "c1")
        .unwrap_err();
    assert_eq!(loose.to_string(), AGENT_HOST_SHELL);
    let human = room.attach(&local.id, ShellOwner::Human, "c1").unwrap();
    assert_eq!(human.connection, CONNECTION_MOCK);
    assert!(!human.spawned);

    let raw = fs::read_to_string(dir.join("room.json")).unwrap();
    assert!(!raw.contains("SENTINEL-FILE-BYTES"));
    assert!(raw.contains("shell.example"));
    assert!(!raw.contains("\"connection\""));
    assert!(!raw.contains("MOCK"));

    drop(room);
    let room = ControlRoom::open(&dir).unwrap();
    assert_eq!(room.hosts().len(), 4);
    assert!(room.hosts().iter().any(|host| host.id == remote.id));
}

/// FR-6.6 The system shall keep searchable scrollback per session for 7 days by default.
#[test]
fn fr_6_6_searchable_scrollback_defaults_to_7_days_and_drops_older_lines() {
    let dir = scratch("scroll");
    let mut room = ControlRoom::open(&dir).unwrap();
    assert_eq!(
        room.retention(),
        Duration::from_secs(DEFAULT_RETENTION_SECS)
    );
    assert_eq!(DEFAULT_RETENTION_SECS, 7 * 24 * 60 * 60);
    assert_eq!(room.summary().retention_days, 7);
    assert_eq!(room.summary().retention_secs, 7 * 24 * 60 * 60);

    let now = 1_700_000_000_000_i64;
    let window = (DEFAULT_RETENTION_SECS as i64) * 1000;
    room.retain_line("s1", "kept-edge", now - window, now)
        .unwrap();
    room.retain_line("s1", "dropped-edge", now - window - 1, now)
        .unwrap();
    room.retain_line("s1", "Listening on PORT", now, now)
        .unwrap();
    room.retain_line("other", "port secret", now, now).unwrap();
    let page = room.search("s1", "port", now).unwrap();
    assert_eq!(page.retention_secs, DEFAULT_RETENTION_SECS);
    assert_eq!(page.lines.len(), 1);
    assert_eq!(page.lines[0].text, "Listening on PORT");
    assert!(!page.truncated);
    let all = room.search("s1", "", now).unwrap();
    assert!(all.lines.iter().any(|line| line.text == "kept-edge"));
    assert!(all.lines.iter().all(|line| line.text != "dropped-edge"));
    assert!(all.lines.iter().all(|line| line.text != "port secret"));
    let stored = fs::read_to_string(dir.join("scrollback.jsonl")).unwrap();
    assert!(!stored.contains("dropped-edge"));

    drop(room);
    let mut room = ControlRoom::open(&dir).unwrap();
    let kept = room.search("s1", "Listening", now).unwrap();
    assert_eq!(kept.lines.len(), 1);

    room.retain_line("s1", "aged-out", now, now).unwrap();
    let later = now + window + 1;
    let aged = room.search("s1", "aged-out", later).unwrap();
    assert!(aged.lines.is_empty());
    let raw = fs::read_to_string(dir.join("scrollback.jsonl")).unwrap();
    assert!(!raw.contains("aged-out"));

    for index in 0..=SEARCH_CAP {
        room.retain_line("bulk", &format!("row {index}"), now, now)
            .unwrap();
    }
    let bulk = room.search("bulk", "row", now).unwrap();
    assert_eq!(bulk.matched, SEARCH_CAP + 1);
    assert_eq!(bulk.lines.len(), SEARCH_CAP);
    assert!(bulk.truncated);
    assert_eq!(bulk.lines[0].text, "row 0");
}

/// FR-6.7 If two sessions try to bind the same port, the conflict shows on both and suggests the next free port.
#[test]
fn fr_6_7_two_sessions_on_the_same_port_conflict_on_both_and_suggest_the_next_free_port() {
    let dir = scratch("ports");
    let mut room = ControlRoom::open(&dir).unwrap();
    let first = room.claim_port("lane-a", 4000).unwrap();
    assert!(!first.conflict);
    assert_eq!(first.suggested_port, None);
    let again = room.claim_port("lane-a", 4000).unwrap();
    assert!(!again.conflict);

    let second = room.claim_port("lane-b", 4000).unwrap();
    assert!(second.conflict);
    assert_eq!(
        second.sessions,
        vec!["lane-a".to_owned(), "lane-b".to_owned()]
    );
    assert_eq!(second.suggested_port, Some(4001));
    room.claim_port("lane-a", 4001).unwrap();
    let third = room.claim_port("lane-c", 4000).unwrap();
    assert_eq!(third.suggested_port, Some(4002));
    assert!(third.sessions.iter().any(|id| id == "lane-a"));
    assert!(third.sessions.iter().any(|id| id == "lane-b"));
    assert!(third.sessions.iter().any(|id| id == "lane-c"));

    assert!(room
        .conflicts_for("lane-a")
        .iter()
        .any(|item| item.port == 4000));
    assert!(room
        .conflicts_for("lane-b")
        .iter()
        .any(|item| item.port == 4000));
    assert!(room
        .conflicts_for("lane-b")
        .iter()
        .any(|item| item.suggested_port == Some(4002)));

    drop(room);
    let mut room = ControlRoom::open(&dir).unwrap();
    assert!(room
        .conflicts_for("lane-a")
        .iter()
        .any(|item| item.port == 4000));
    let cleared = room.release_port("lane-b", 4000).unwrap();
    assert!(cleared.sessions.contains(&"lane-a".to_owned()));
    room.release_port("lane-c", 4000).unwrap();
    assert!(room.conflicts().iter().all(|item| item.port != 4000));
    let zero = room.claim_port("lane-a", 0).unwrap_err();
    assert!(zero.to_string().contains("port 0"));
}

/// FR-6.8 The system shall never give an agent a shell on the host; agent terminals run inside the card's workspace.
#[test]
fn fr_6_8_agent_shell_outside_the_card_workspace_is_refused_and_inside_is_not_spawned() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut combined = String::new();
    for entry in fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            combined.push_str(&fs::read_to_string(&path).unwrap());
        }
    }
    for banned in [
        "Command::new",
        "TcpStream",
        "ssh2",
        "portable_pty",
        "std::process::Command",
    ] {
        assert!(
            !combined.contains(banned),
            "{banned} must not appear in the control room crate"
        );
    }

    let dir = scratch("shell");
    let workspace = dir.join("ws");
    let outside = dir.join("outside");
    let inside = workspace.join("sub");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&inside).unwrap();
    std::os::unix::fs::symlink(&outside, workspace.join("escape")).unwrap();
    let mut room = ControlRoom::open(dir.join("state")).unwrap();

    let allowed = room
        .place_shell(ShellRequest {
            owner: ShellOwner::Agent,
            card_id: "c1".to_owned(),
            cwd: inside.clone(),
            workspace_root: workspace.clone(),
        })
        .unwrap();
    assert!(allowed.allowed);
    assert!(!allowed.spawned);
    assert_eq!(
        allowed.cwd,
        fs::canonicalize(&inside).unwrap().display().to_string()
    );

    let host = room
        .place_shell(ShellRequest {
            owner: ShellOwner::Agent,
            card_id: "c1".to_owned(),
            cwd: outside.clone(),
            workspace_root: workspace.clone(),
        })
        .unwrap_err();
    assert_eq!(host.to_string(), AGENT_HOST_SHELL);

    let escape = room
        .place_shell(ShellRequest {
            owner: ShellOwner::Agent,
            card_id: "c1".to_owned(),
            cwd: workspace.join("escape"),
            workspace_root: workspace.clone(),
        })
        .unwrap_err();
    assert_eq!(escape.to_string(), AGENT_HOST_SHELL);

    let root = room
        .place_shell(ShellRequest {
            owner: ShellOwner::Agent,
            card_id: "c1".to_owned(),
            cwd: PathBuf::from("/tmp"),
            workspace_root: PathBuf::from("/"),
        })
        .unwrap_err();
    assert_eq!(root.to_string(), AGENT_HOST_SHELL);

    let missing = room
        .place_shell(ShellRequest {
            owner: ShellOwner::Agent,
            card_id: "c1".to_owned(),
            cwd: workspace.join("missing"),
            workspace_root: workspace.clone(),
        })
        .unwrap_err();
    assert_eq!(missing.to_string(), AGENT_HOST_SHELL);

    let human = room
        .place_shell(ShellRequest {
            owner: ShellOwner::Human,
            card_id: "c1".to_owned(),
            cwd: PathBuf::from("/tmp"),
            workspace_root: workspace,
        })
        .unwrap();
    assert_eq!(human.owner, ShellOwner::Human);
    assert!(!human.spawned);
    assert_eq!(
        human.cwd,
        fs::canonicalize("/tmp").unwrap().display().to_string()
    );

    let raw = fs::read_to_string(dir.join("state").join("room.json")).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value["shells"][0]["spawned"] = serde_json::json!(true);
    fs::write(
        dir.join("state").join("room.json"),
        serde_json::to_string_pretty(&value).unwrap(),
    )
    .unwrap();
    let reopened = ControlRoom::open(dir.join("state")).unwrap();
    assert!(reopened.summary().shells.iter().all(|shell| !shell.spawned));
}
