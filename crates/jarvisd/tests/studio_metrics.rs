//! `GET /v1/studio/live-metrics` returns the labeled fixture.
//!
//! The route does not read the event log. A supplied measurement is not part
//! of the response.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use jarvis_studio::{visible_lines, MOCK_LABEL};
use tower::ServiceExt;

#[tokio::test]
async fn get_studio_live_metrics_labels_every_comparison_mock() {
    let dir = std::env::temp_dir().join(format!("jarvis-studio-metrics-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    jarvisd::init(dir).expect("init");

    let response = jarvisd::router()
        .oneshot(
            Request::builder()
                .uri("/v1/studio/live-metrics")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    let doc = jarvis_studio::load_fixture(text).expect("labeled fixture");
    assert_eq!(doc.label, MOCK_LABEL);
    let lines = visible_lines(&doc).expect("lines");
    assert!(lines.iter().all(|line| line.starts_with(MOCK_LABEL)));
    for leaked in ["92", "94", "%", "12000"] {
        assert!(!text.contains(leaked), "{leaked} in {text}");
    }
}
