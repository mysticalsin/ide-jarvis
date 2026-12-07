//! Integration tests for `/v1/code/*` workspace IDE endpoints:
//! - Workspace & worktree listing
//! - Real file tree, fuzzy quick-open, atomic file read/write, traversal refusal
//! - Live git status, diff, and revert
//! - Real PTY shell spawn
//! - Cursor-style Cmd+K inline AI edit with auto-selected harness
//! - Persistent AI Composer threads with @file context and proposed edit extraction

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct MockLlm {
    port: u16,
}

impl MockLlm {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0u8; 16384];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let is_inline = req.contains("SELECTED LINES TO REPLACE");
                let reply = if is_inline {
                    "```rust\npub fn add(a: i32, b: i32) -> i32 {\n    a.saturating_add(b)\n}\n```"
                } else {
                    "Here is the hardened update:\n\n```edit:src/math.rs\npub fn add(a: i32, b: i32) -> i32 {\n    a.saturating_add(b)\n}\n```\n"
                };
                let body = json!({
                    "id": "chatcmpl-test",
                    "choices": [{
                        "message": { "role": "assistant", "content": reply }
                    }],
                    "usage": { "prompt_tokens": 30, "completion_tokens": 18 }
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        Self { port }
    }
}

struct Daemon {
    child: Child,
    port: u16,
}

impl Daemon {
    fn spawn(data: &Path, workspace: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let child = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .args(["--port", &port.to_string(), "--data-dir"])
            .arg(data)
            .env("JARVIS_WORKSPACE_ROOT", workspace)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let daemon = Self { child, port };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if http(port, "GET", "/v1/health", None).is_ok() {
                return daemon;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("jarvisd did not become ready");
    }

    fn http(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        http(self.port, method, path, body).unwrap_or_else(|e| panic!("{e}"))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let body = body.unwrap_or("");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    stream
        .write_all(body.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("bad response: {text}"))?;
    let code = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or("missing status")?;
    Ok((code, rest.to_owned()))
}

fn init_sample_repo(dir: &Path) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/math.rs"),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )
    .unwrap();
    fs::write(dir.join("README.md"), "# Sample repo\n").unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "dev@jarvis.local"][..],
        &["config", "user.name", "Jarvis Test"][..],
        &["add", "."][..],
        &["commit", "-m", "init"][..],
    ] {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {:?}", out);
    }
}

#[test]
fn workspace_code_files_git_terminal_inline_edit_and_composer_threads() {
    let base: PathBuf = std::env::temp_dir().join(format!("jarvisd-code-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let data = base.join("data");
    let repo = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&repo).unwrap();
    init_sample_repo(&repo);

    let mock_llm = MockLlm::start();
    let daemon = Daemon::spawn(&data, &repo);

    // 1. Workspaces discovery returns main git branch
    let (status, body) = daemon.http("GET", "/v1/code/workspaces?project=demo", None);
    assert_eq!(status, 200, "{body}");
    let ws: Value = serde_json::from_str(&body).unwrap();
    let workspaces = ws["workspaces"].as_array().unwrap();
    assert!(!workspaces.is_empty());
    assert_eq!(workspaces[0]["is_main"], true);
    assert_eq!(workspaces[0]["branch"], "main");

    // 2. File tree & fuzzy quick-open find src/math.rs
    let (status, body) = daemon.http("GET", "/v1/code/tree?project=demo&q=math", None);
    assert_eq!(status, 200, "{body}");
    let tree: Value = serde_json::from_str(&body).unwrap();
    assert!(tree["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["path"] == "src/math.rs"));

    // 3. Path traversal & .git access are strictly refused
    let (status, _) = daemon.http("GET", "/v1/code/file?project=demo&path=../secret.txt", None);
    assert_eq!(status, 403);
    let (status, _) = daemon.http("GET", "/v1/code/file?project=demo&path=.git/config", None);
    assert_eq!(status, 403);

    // 4. Read, edit, diff, and revert real workspace file
    let (status, body) = daemon.http("GET", "/v1/code/file?project=demo&path=src/math.rs", None);
    assert_eq!(status, 200, "{body}");
    let file_json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(file_json["language"], "rust");
    assert!(file_json["content"].as_str().unwrap().contains("a + b"));

    let write_req = json!({
        "project": "demo",
        "path": "src/math.rs",
        "content": "pub fn add(a: i32, b: i32) -> i32 {\n    a.wrapping_add(b)\n}\n"
    });
    let (status, body) = daemon.http("POST", "/v1/code/file", Some(&write_req.to_string()));
    assert_eq!(status, 200, "{body}");
    let written: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(written["git_status"], "M");
    assert!(written["git_diff"]
        .as_str()
        .unwrap()
        .contains("wrapping_add"));

    let (status, body) = daemon.http("GET", "/v1/code/git?project=demo", None);
    assert_eq!(status, 200, "{body}");
    let git: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(git["branch"], "main");
    assert_eq!(git["changed_files"].as_array().unwrap().len(), 1);

    let revert_req = json!({ "project": "demo", "path": "src/math.rs" });
    let (status, body) = daemon.http("POST", "/v1/code/git/revert", Some(&revert_req.to_string()));
    assert_eq!(status, 200, "{body}");

    // 5. Real PTY terminal spawns cleanly inside workspace
    let term_req = json!({ "project": "demo", "cols": 100, "rows": 20 });
    let (status, body) = daemon.http("POST", "/v1/code/terminal", Some(&term_req.to_string()));
    assert_eq!(status, 201, "{body}");
    let term_json: Value = serde_json::from_str(&body).unwrap();
    assert!(!term_json["terminal_id"].as_str().unwrap().is_empty());

    // 6. Connect local mock LLM provider, run Cmd+K inline-edit & Composer thread
    let prov = json!({
        "id": "mock-openai",
        "name": "Mock OpenAI",
        "protocol": "openai_compatible",
        "base_url": format!("http://127.0.0.1:{}/v1", mock_llm.port),
        "default_model": "gpt-5.4",
        "auth_mode": "none",
        "is_default": true
    });
    let (status, body) = daemon.http("POST", "/v1/llm/providers", Some(&prov.to_string()));
    assert_eq!(status, 200, "{body}");

    let edit_req = json!({
        "project": "demo",
        "path": "src/math.rs",
        "selection_start_line": 1,
        "selection_end_line": 3,
        "instruction": "Fix overflow crash using saturating_add"
    });
    let (status, body) = daemon.http("POST", "/v1/code/inline-edit", Some(&edit_req.to_string()));
    assert_eq!(status, 200, "{body}");
    let inline_res: Value = serde_json::from_str(&body).unwrap();
    assert!(inline_res["proposed_block"]
        .as_str()
        .unwrap()
        .contains("saturating_add"));
    assert_eq!(inline_res["harness"]["id"], "bug-hunter");

    // 7. Create Composer thread, send message with @file context, parse proposed edit, verify persistence
    let thr_req = json!({ "project": "demo", "title": "Harden math" });
    let (status, body) = daemon.http("POST", "/v1/code/threads", Some(&thr_req.to_string()));
    assert_eq!(status, 201, "{body}");
    let thr: Value = serde_json::from_str(&body).unwrap();
    let tid = thr["id"].as_str().unwrap().to_owned();

    let send_req = json!({
        "project": "demo",
        "prompt": "Fix overflow bug in src/math.rs",
        "attached_files": ["src/math.rs"],
        "include_diff": true
    });
    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/code/threads/{tid}/send"),
        Some(&send_req.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let sent: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent["reply"]["edits"].as_array().unwrap().len(), 1);
    assert_eq!(sent["reply"]["edits"][0]["path"], "src/math.rs");

    let (status, body) = daemon.http("GET", "/v1/code/threads?project=demo", None);
    assert_eq!(status, 200, "{body}");
    let list: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(list["threads"].as_array().unwrap().len(), 1);
    assert_eq!(list["threads"][0]["messages"].as_array().unwrap().len(), 2);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn thread_worktree_checkpoints_handoff_revert_and_commit() {
    let base: PathBuf =
        std::env::temp_dir().join(format!("jarvisd-threads-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let data = base.join("data");
    let repo = base.join("repo");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&repo).unwrap();
    init_sample_repo(&repo);

    let mock_llm = MockLlm::start();
    let daemon = Daemon::spawn(&data, &repo);

    // Connect mock provider with multiple models
    let prov = json!({
        "id": "mock-multi",
        "name": "Mock Multi",
        "protocol": "openai_compatible",
        "base_url": format!("http://127.0.0.1:{}/v1", mock_llm.port),
        "default_model": "gpt-5.4",
        "models": ["gpt-5.4", "claude-sonnet-4-6"],
        "auth_mode": "none",
        "is_default": true
    });
    let (status, body) = daemon.http("POST", "/v1/llm/providers", Some(&prov.to_string()));
    assert_eq!(status, 200, "{body}");

    // 1. Create thread with real isolated Git worktree
    let create_req = json!({
        "project": "demo",
        "title": "Isolate math fix",
        "workspace_mode": "worktree",
        "permission_mode": "auto_edit"
    });
    let (status, body) = daemon.http("POST", "/v1/code/threads", Some(&create_req.to_string()));
    assert_eq!(status, 201, "{body}");
    let thr: Value = serde_json::from_str(&body).unwrap();
    let tid = thr["id"].as_str().unwrap().to_owned();
    let wt_root = PathBuf::from(thr["workspace_root"].as_str().unwrap());
    assert_eq!(thr["workspace_mode"], "worktree");
    assert!(thr["branch"].as_str().unwrap().starts_with("jarvis/"));
    assert!(wt_root.is_dir(), "worktree directory should exist");
    assert_ne!(
        fs::canonicalize(&wt_root).unwrap(),
        fs::canonicalize(&repo).unwrap()
    );

    // 2. Pin, rename, and settle/reopen thread meta
    let meta_req = json!({
        "project": "demo",
        "title": "Math hardening worktree",
        "pinned": true,
        "status": "settled"
    });
    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/code/threads/{tid}/meta"),
        Some(&meta_req.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let updated_meta: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(updated_meta["title"], "Math hardening worktree");
    assert_eq!(updated_meta["pinned"], true);
    assert_eq!(updated_meta["status"], "settled");

    // Reopen back to active
    let reopen = json!({ "project": "demo", "status": "active" });
    let (status, _) = daemon.http(
        "POST",
        &format!("/v1/code/threads/{tid}/meta"),
        Some(&reopen.to_string()),
    );
    assert_eq!(status, 200);

    // 3. Send turn 1 in auto_edit mode -> writes directly to worktree, captures checkpoint & turn_diff
    let send1 = json!({
        "project": "demo",
        "prompt": "Fix overflow in src/math.rs",
        "attached_files": ["src/math.rs"],
        "model": "gpt-5.4",
        "permission_mode": "auto_edit"
    });
    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/code/threads/{tid}/send"),
        Some(&send1.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let sent1: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent1["reply"]["auto_applied"], true);
    assert!(sent1["reply"]["turn_diff"]
        .as_str()
        .unwrap()
        .contains("+    a.saturating_add(b)"));
    assert_eq!(
        sent1["reply"]["checkpoint_files"].as_array().unwrap().len(),
        1
    );
    // Worktree file was updated, main checkout stayed completely clean
    let wt_math = fs::read_to_string(wt_root.join("src/math.rs")).unwrap();
    assert!(wt_math.contains("saturating_add"));
    let main_math = fs::read_to_string(repo.join("src/math.rs")).unwrap();
    assert!(main_math.contains("a + b"));

    let turn1_user_id = sent1["thread"]["messages"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 4. Mid-thread model handoff: switch to claude-sonnet-4-6 on turn 2
    let send2 = json!({
        "project": "demo",
        "prompt": "Double check edge cases in plan mode",
        "model": "claude-sonnet-4-6",
        "permission_mode": "plan"
    });
    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/code/threads/{tid}/send"),
        Some(&send2.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let sent2: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sent2["reply"]["model"], "claude-sonnet-4-6");
    assert_eq!(sent2["reply"]["handoff_from_model"], "gpt-5.4");
    assert_eq!(sent2["reply"]["auto_applied"], false);
    assert_eq!(sent2["thread"]["messages"].as_array().unwrap().len(), 4);

    // 5. Time-travel revert back before turn 1 WITH restore_files: true
    let rev_req = json!({
        "project": "demo",
        "turn_id": turn1_user_id,
        "restore_files": true
    });
    let (status, body) = daemon.http(
        "POST",
        &format!("/v1/code/threads/{tid}/revert"),
        Some(&rev_req.to_string()),
    );
    assert_eq!(status, 200, "{body}");
    let rev: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(rev["reverted"], true);
    assert_eq!(rev["removed_turns"], 4);
    assert_eq!(rev["thread"]["messages"].as_array().unwrap().len(), 0);
    assert_eq!(rev["restored_files"], json!(["src/math.rs"]));
    let restored_math = fs::read_to_string(wt_root.join("src/math.rs")).unwrap();
    assert!(
        restored_math.contains("a + b") && !restored_math.contains("saturating_add"),
        "expected original file bytes restored, got: {restored_math}"
    );

    // 6. Real 1-click git commit inside worktree & honest error on push with no remote
    let write_req = json!({
        "project": "demo",
        "root": wt_root.display().to_string(),
        "path": "src/math.rs",
        "content": "pub fn add(a: i32, b: i32) -> i32 {\n    a.checked_add(b).unwrap_or(i32::MAX)\n}\n"
    });
    let (status, body) = daemon.http("POST", "/v1/code/file", Some(&write_req.to_string()));
    assert_eq!(status, 200, "{body}");

    let commit_req = json!({
        "project": "demo",
        "root": wt_root.display().to_string(),
        "message": "feat: saturate math addition in worktree"
    });
    let (status, body) = daemon.http("POST", "/v1/code/git/commit", Some(&commit_req.to_string()));
    assert_eq!(status, 200, "{body}");
    let committed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(committed["committed"], true);
    assert!(!committed["sha"].as_str().unwrap().is_empty());

    let push_req = json!({
        "project": "demo",
        "root": wt_root.display().to_string()
    });
    let (status, body) = daemon.http("POST", "/v1/code/git/push", Some(&push_req.to_string()));
    assert_eq!(
        status, 400,
        "expected honest error when no remote exists: {body}"
    );

    let _ = fs::remove_dir_all(&base);
}
