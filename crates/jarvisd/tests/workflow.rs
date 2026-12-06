//! The workflow route rebuilds node state from the stored event log.

use std::time::{Duration, Instant};

use jarvis_events::{Correlation, Envelope, EventKind, ModelFamily, TaskSize, Workspace};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// QA failure on the HTTP projection is the build node, read back from the log.
#[tokio::test]
async fn workflow_route_rebuilds_node_state_from_the_event_log() {
    let root = std::env::temp_dir().join(format!(
        "jarvis-workflow-http-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&root).unwrap();
    jarvisd::init(root).expect("init");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = axum::serve(listener, jarvisd::router()).await;
    });
    wait_ready(port).await;

    let events = qa_failure_log();
    let body = events
        .iter()
        .map(|event| serde_json::to_string(event).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let (status, imported) = exchange(port, "POST", "/v1/projects/jarvis/import", &body)
        .await
        .expect("import request");
    assert_eq!(status, 200, "{imported}");
    let imported: serde_json::Value = serde_json::from_str(json_body(&imported)).unwrap();
    assert_eq!(imported["rejections"], 0, "{imported}");

    let (status, raw) = exchange(
        port,
        "GET",
        "/v1/projects/jarvis/cards/ticket/workflow?now=100",
        "",
    )
    .await
    .expect("workflow request");
    assert_eq!(status, 200, "{raw}");
    let view: serde_json::Value = serde_json::from_str(json_body(&raw)).unwrap();
    assert_eq!(view["source"], "event-log");
    assert_eq!(view["template_id"], "software-factory-12-stage");
    assert_eq!(view["active_node"], "build");
    assert_eq!(view["returned_to"], "build");
    assert_eq!(view["mock"], serde_json::json!(["tokens", "cost"]));
    let build = node(&view, "build");
    assert_eq!(build["state"], "waiting");
    assert_eq!(build["detail"], "returned from qa");
    assert!(build["tokens"].is_null());
    assert!(build["cost"].is_null());
    assert_eq!(node(&view, "qa")["state"], "failed");
    assert_eq!(node(&view, "intake")["state"], "passed");
    assert_eq!(node(&view, "gates")["state"], "idle");
}

fn node<'a>(view: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    view["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == id)
        .unwrap_or_else(|| panic!("missing {id}"))
}

fn qa_failure_log() -> Vec<Envelope> {
    let kinds = vec![
        EventKind::IdeaCaptured {
            title: "Ticket".into(),
        },
        EventKind::SpecApproved {
            spec_ref: "openspec/changes/ticket/proposal.md".into(),
            size: TaskSize::M,
            touched_paths: vec![],
        },
        EventKind::TaskReady,
        EventKind::AgentStarted {
            family: ModelFamily::Anthropic,
            workspace: Workspace::Worktree {
                path: "/tmp/ticket".into(),
            },
            branch: "jarvis/ticket-fix".into(),
        },
        EventKind::AgentFinished,
        EventKind::GateResult {
            gate: "check".into(),
            passed: true,
            evidence: "evidence/check.log".into(),
            advisory: false,
        },
        EventKind::ReviewVerdict {
            family: ModelFamily::OpenAi,
            passed: true,
            head_sha: "abc".into(),
        },
        EventKind::QaResult {
            passed: false,
            evidence: "qa/fail".into(),
        },
    ];
    kinds
        .into_iter()
        .enumerate()
        .map(|(index, kind)| {
            let seq = (index + 1) as u64;
            Envelope {
                id: format!("e{seq}"),
                seq,
                ts_ms: seq as i64,
                corr: Correlation {
                    org_id: "amaris".into(),
                    project_id: "jarvis".into(),
                    card_id: "ticket".into(),
                    ..Default::default()
                },
                kind,
            }
        })
        .collect()
}

async fn wait_ready(port: u16) {
    let started = Instant::now();
    loop {
        if let Ok((status, _)) = exchange(port, "GET", "/v1/health", "").await {
            if status == 200 {
                return;
            }
        }
        if started.elapsed() > Duration::from_secs(5) {
            panic!("workflow route did not start");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn exchange(
    port: u16,
    method: &str,
    path: &str,
    body: &str,
) -> Result<(u16, String), String> {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|err| err.to_string())?;
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| err.to_string())?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|err| err.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, rest) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("no http body: {text}"))?;
    let status = head
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| head.to_owned())?
        .parse::<u16>()
        .map_err(|err| err.to_string())?;
    Ok((status, rest.to_owned()))
}

fn json_body(raw: &str) -> &str {
    raw.trim()
        .find('{')
        .map(|index| &raw.trim()[index..])
        .unwrap_or(raw)
}
