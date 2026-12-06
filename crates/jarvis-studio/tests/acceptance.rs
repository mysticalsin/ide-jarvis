//! Studio live metrics stay labeled MOCK.
//!
//! Each test names the rule it locks. Nothing here measures a rollout.

use jarvis_studio::{
    label_readings_json, live_metrics, load_fixture, visible_lines, COMPARISON_CAPTION,
    FIXTURE_NOTE, LIVE_METRIC_IDS, MOCK_LABEL,
};

#[test]
fn studio_live_metrics_label_every_comparison_mock() {
    let doc = live_metrics();
    assert_eq!(doc.label, MOCK_LABEL);
    assert_eq!(doc.note, FIXTURE_NOTE);
    assert!(doc.source.contains(MOCK_LABEL));
    assert_eq!(doc.metrics.len(), LIVE_METRIC_IDS.len());
    for (expected, metric) in LIVE_METRIC_IDS.iter().zip(&doc.metrics) {
        assert_eq!(metric.id, *expected);
        assert!(metric.name.starts_with("MOCK "), "{}", metric.name);
        assert_eq!(metric.label, MOCK_LABEL);
        assert_eq!(metric.current, MOCK_LABEL);
        assert_eq!(metric.candidate, MOCK_LABEL);
        assert_eq!(metric.delta, MOCK_LABEL);
    }
    let lines = visible_lines(&doc).expect("labeled fixture");
    assert!(lines.contains(&FIXTURE_NOTE.to_string()));
    assert!(lines.contains(&COMPARISON_CAPTION.to_string()));
    assert!(
        lines.iter().all(|line| line.starts_with("MOCK")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .all(|line| !line.chars().any(|ch| ch.is_ascii_digit())),
        "{lines:?}"
    );
}

#[test]
fn a_fixture_that_omits_mock_is_refused() {
    let err = load_fixture(
        r#"{"label":"live","note":"MOCK fixture","source":"MOCK fixture","metrics":[]}"#,
    )
    .expect_err("unlabeled fixture");
    assert!(err.to_string().contains("MOCK"), "{err}");

    let err = load_fixture(
        r#"{"label":"MOCK","note":"measured 92","source":"MOCK fixture","metrics":[]}"#,
    )
    .expect_err("digit in the note");
    assert!(
        err.to_string().contains("MOCK") || err.to_string().contains("digit"),
        "{err}"
    );
}

#[test]
fn a_stored_mock_fixture_roundtrips() {
    let doc = live_metrics();
    let json = serde_json::to_string(&doc).expect("serialize");
    assert_eq!(load_fixture(&json).expect("reload"), doc);
}

#[test]
fn supplied_measurements_are_not_copied_onto_studio_live_metrics() {
    let raw = r#"{
        "label": "live",
        "metrics": [
            {"id":"pass_rate","name":"Pass rate","current":"92%","candidate":"94%","delta":"+2"},
            {"id":"cost","current":"1.20","candidate":"0.80","delta":"-0.40"},
            {"id":"tokens","current":"12000","candidate":"9000","delta":"-3000"},
            {"id":"duration","current":"40s","candidate":"28s","delta":"-12s"},
            {"id":"rollout_share","current":"50%","candidate":"50%","delta":"0"}
        ]
    }"#;
    let doc = label_readings_json(raw).expect("label");
    assert_eq!(doc, live_metrics());
    let rendered = serde_json::to_string(&doc).expect("serialize");
    let lines = visible_lines(&doc).expect("lines").join("\n");
    for leaked in ["92", "94", "1.20", "12000", "40s", "50%", "%", "+2"] {
        assert!(!rendered.contains(leaked), "{leaked} in {rendered}");
        assert!(!lines.contains(leaked), "{leaked} in {lines}");
    }
}

#[test]
fn a_reading_that_is_not_a_document_is_refused() {
    let err = label_readings_json(r#"["92%"]"#).expect_err("array");
    assert!(err.to_string().contains("object"), "{err}");
    let err = label_readings_json(r#"{"metrics":"92%"}"#).expect_err("not a list");
    assert!(err.to_string().contains("list"), "{err}");
}
