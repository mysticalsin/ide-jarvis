//! `GET /v1/projects/{id}/audit` is a read of the append-only log.
//!
//! FR-18.3 asks for an audit of every approval, merge, deploy, secret access,
//! permission change, and plugin install. Approvals, merges, and deploys are
//! event kinds (`spec_approved`, `merge_approved`, `merged`, `deployed`).
//! Permission changes are `membership_set` and `agent_grant_set` rows in the
//! enterprise audit table. Secret access and plugin install have no event
//! kind and no writer, so those categories stay empty and are reported as
//! gaps. This module does not append events or audit rows.

use std::collections::BTreeMap;

use axum::extract::Path;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_events::{Envelope, EventKind};
use jarvis_rbac::{AuditEntry, DEFAULT_ORG_ID};
use serde::Serialize;

/// Categories named by FR-18.3, in display order.
pub const AUDIT_CATEGORIES: [&str; 6] = [
    "approval",
    "merge",
    "deploy",
    "secret_access",
    "permission_change",
    "plugin_install",
];

/// Categories with no event kind. They are gaps while their count is zero.
const UNRECORDED: [&str; 2] = ["secret_access", "plugin_install"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditRow {
    pub id: String,
    pub ts_ms: i64,
    pub org_id: String,
    pub project_id: String,
    pub card_id: String,
    pub actor: String,
    pub category: String,
    pub action: String,
    pub summary: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditDocument {
    pub project_id: String,
    pub orgs: Vec<String>,
    pub categories: Vec<String>,
    pub rows: Vec<AuditRow>,
    pub counts: BTreeMap<String, usize>,
    pub gaps: Vec<String>,
}

pub fn router() -> Router {
    Router::new().route("/v1/projects/{id}/audit", get(get_audit))
}

async fn get_audit(Path(project_id): Path<String>) -> Response {
    let events = match crate::board_route::project_envelopes(&project_id) {
        Ok(events) => events,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, error_body(&err)),
    };
    let mut orgs: Vec<String> = events
        .iter()
        .map(|event| event.corr.org_id.clone())
        .collect();
    orgs.sort();
    orgs.dedup();
    if !orgs.iter().any(|org| org == DEFAULT_ORG_ID) {
        orgs.push(DEFAULT_ORG_ID.to_owned());
        orgs.sort();
    }
    let enterprise = match crate::enterprise::audit_entries_for(&orgs) {
        Ok(rows) => rows,
        Err(err) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, error_body(&err)),
    };
    let document = project_audit(&project_id, &orgs, &events, &enterprise);
    match serde_json::to_string(&document) {
        Ok(body) => json_status(StatusCode::OK, body),
        Err(err) => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_body(&err.to_string()),
        ),
    }
}

/// Project `events` and `enterprise` rows into the FR-18.3 audit document.
///
/// Events whose `project_id` differs are omitted. Enterprise rows whose
/// `org_id` is outside `orgs` are omitted. The input slices are not modified.
pub fn project_audit(
    project_id: &str,
    orgs: &[String],
    events: &[Envelope],
    enterprise: &[AuditEntry],
) -> AuditDocument {
    let mut rows = Vec::new();
    for event in events {
        if event.corr.project_id != project_id {
            continue;
        }
        if let Some(row) = row_from_event(event) {
            rows.push(row);
        }
    }
    for entry in enterprise {
        if !orgs.iter().any(|org| org == &entry.org_id) {
            continue;
        }
        rows.push(row_from_enterprise(entry));
    }
    rows.sort_by(|left, right| {
        left.ts_ms
            .cmp(&right.ts_ms)
            .then_with(|| left.id.cmp(&right.id))
    });

    let mut counts = BTreeMap::new();
    for category in AUDIT_CATEGORIES {
        let count = rows.iter().filter(|row| row.category == category).count();
        counts.insert(category.to_owned(), count);
    }
    let gaps = UNRECORDED
        .into_iter()
        .filter(|category| counts[*category] == 0)
        .map(str::to_owned)
        .collect();

    AuditDocument {
        project_id: project_id.to_owned(),
        orgs: orgs.to_vec(),
        categories: AUDIT_CATEGORIES
            .iter()
            .map(|category| (*category).to_owned())
            .collect(),
        rows,
        counts,
        gaps,
    }
}

fn row_from_event(event: &Envelope) -> Option<AuditRow> {
    let (category, action, summary, actor) = match &event.kind {
        EventKind::SpecApproved { spec_ref, .. } => (
            "approval",
            "spec_approved",
            format!("spec {spec_ref}"),
            event.corr.agent_id.clone().unwrap_or_default(),
        ),
        EventKind::MergeApproved { by } => (
            "approval",
            "merge_approved",
            format!("approved by {by}"),
            by.clone(),
        ),
        EventKind::Merged { sha } => (
            "merge",
            "merged",
            format!("sha {sha}"),
            event.corr.agent_id.clone().unwrap_or_default(),
        ),
        EventKind::Deployed { env } => (
            "deploy",
            "deployed",
            format!("env {env}"),
            event.corr.agent_id.clone().unwrap_or_default(),
        ),
        _ => return None,
    };
    Some(AuditRow {
        id: event.id.clone(),
        ts_ms: event.ts_ms,
        org_id: event.corr.org_id.clone(),
        project_id: event.corr.project_id.clone(),
        card_id: event.corr.card_id.clone(),
        actor,
        category: category.to_owned(),
        action: action.to_owned(),
        summary,
        source: "event_log".to_owned(),
    })
}

fn row_from_enterprise(entry: &AuditEntry) -> AuditRow {
    let category = match entry.action.as_str() {
        "membership_set" | "agent_grant_set" => "permission_change",
        "secret_access" => "secret_access",
        "plugin_install" => "plugin_install",
        _ => "recorded",
    };
    AuditRow {
        id: entry.id.clone(),
        ts_ms: entry.ts_ms,
        org_id: entry.org_id.clone(),
        project_id: String::new(),
        card_id: String::new(),
        actor: entry.actor_id.clone(),
        category: category.to_owned(),
        action: entry.action.clone(),
        summary: entry.body.clone(),
        source: "enterprise".to_owned(),
    }
}

fn error_body(message: &str) -> String {
    serde_json::json!({ "error": message }).to_string()
}

fn json_status(status: StatusCode, body: String) -> Response {
    let mut response = Response::new(axum::body::Body::from(body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_events::{Correlation, ModelFamily, TaskSize};

    fn envelope(id: &str, ts_ms: i64, project: &str, kind: EventKind) -> Envelope {
        Envelope {
            id: id.to_owned(),
            seq: 1,
            ts_ms,
            corr: Correlation {
                org_id: "amaris".to_owned(),
                project_id: project.to_owned(),
                card_id: "card".to_owned(),
                agent_id: Some("devon".to_owned()),
                ..Correlation::default()
            },
            kind,
        }
    }

    fn entry(id: &str, ts_ms: i64, org: &str, action: &str, body: &str) -> AuditEntry {
        AuditEntry {
            id: id.to_owned(),
            org_id: org.to_owned(),
            ts_ms,
            actor_kind: "human".to_owned(),
            actor_id: "tony".to_owned(),
            action: action.to_owned(),
            body: body.to_owned(),
        }
    }

    fn sample() -> Vec<Envelope> {
        vec![
            envelope(
                "e-idea",
                1,
                "jarvis",
                EventKind::IdeaCaptured {
                    title: "keep me off the audit".to_owned(),
                },
            ),
            envelope(
                "e-spec",
                2,
                "jarvis",
                EventKind::SpecApproved {
                    spec_ref: "openspec/changes/audit".to_owned(),
                    size: TaskSize::S,
                    touched_paths: Vec::new(),
                },
            ),
            envelope(
                "e-review",
                3,
                "jarvis",
                EventKind::ReviewVerdict {
                    family: ModelFamily::OpenAi,
                    passed: true,
                    head_sha: "abc".to_owned(),
                },
            ),
            envelope(
                "e-approve",
                4,
                "jarvis",
                EventKind::MergeApproved {
                    by: "tony".to_owned(),
                },
            ),
            envelope(
                "e-merge",
                5,
                "jarvis",
                EventKind::Merged {
                    sha: "abc".to_owned(),
                },
            ),
            envelope(
                "e-deploy",
                6,
                "jarvis",
                EventKind::Deployed {
                    env: "prod".to_owned(),
                },
            ),
            envelope(
                "e-other",
                7,
                "other",
                EventKind::Deployed {
                    env: "prod".to_owned(),
                },
            ),
        ]
    }

    #[test]
    fn fr_18_3_approval_merge_and_deploy_are_projected_from_the_event_log() {
        let orgs = vec!["amaris".to_owned()];
        let document = project_audit("jarvis", &orgs, &sample(), &[]);
        let actions: Vec<&str> = document
            .rows
            .iter()
            .map(|row| row.action.as_str())
            .collect();
        assert_eq!(
            actions,
            vec!["spec_approved", "merge_approved", "merged", "deployed"]
        );
        assert!(document.rows.iter().all(|row| row.source == "event_log"));
        assert_eq!(document.counts["approval"], 2);
        assert_eq!(document.counts["merge"], 1);
        assert_eq!(document.counts["deploy"], 1);
        let spec = document.rows.iter().find(|row| row.id == "e-spec").unwrap();
        assert_eq!(spec.category, "approval");
        assert_eq!(spec.summary, "spec openspec/changes/audit");
        assert_eq!(spec.card_id, "card");
        let approved = document
            .rows
            .iter()
            .find(|row| row.id == "e-approve")
            .unwrap();
        assert_eq!(approved.actor, "tony");
        assert_eq!(approved.summary, "approved by tony");
    }

    #[test]
    fn fr_18_3_events_from_another_project_are_left_out() {
        let orgs = vec!["amaris".to_owned()];
        let document = project_audit("jarvis", &orgs, &sample(), &[]);
        assert!(document.rows.iter().all(|row| row.project_id == "jarvis"));
        assert!(document.rows.iter().all(|row| row.id != "e-other"));
        assert!(document
            .rows
            .iter()
            .all(|row| row.action != "idea_captured"));
        assert!(document
            .rows
            .iter()
            .all(|row| row.action != "review_verdict"));
    }

    #[test]
    fn fr_18_3_permission_changes_come_from_enterprise_audit_rows() {
        let orgs = vec!["amaris".to_owned(), "local".to_owned()];
        let enterprise = vec![
            entry("org", 1, "local", "org_created", r#"{"name":"Local"}"#),
            entry(
                "role",
                8,
                "amaris",
                "membership_set",
                r#"{"role":"member"}"#,
            ),
            entry(
                "grant",
                9,
                "amaris",
                "agent_grant_set",
                r#"{"agent_id":"devon"}"#,
            ),
            entry(
                "foreign",
                10,
                "other-org",
                "membership_set",
                r#"{"role":"owner"}"#,
            ),
        ];
        let document = project_audit("jarvis", &orgs, &sample(), &enterprise);
        let permission: Vec<&str> = document
            .rows
            .iter()
            .filter(|row| row.category == "permission_change")
            .map(|row| row.action.as_str())
            .collect();
        assert_eq!(permission, vec!["membership_set", "agent_grant_set"]);
        assert!(document
            .rows
            .iter()
            .filter(|row| row.category == "permission_change")
            .all(|row| row.source == "enterprise" && row.actor == "tony"));
        let seeded = document.rows.iter().find(|row| row.id == "org").unwrap();
        assert_eq!(seeded.category, "recorded");
        assert_eq!(seeded.action, "org_created");
        assert!(document.rows.iter().all(|row| row.id != "foreign"));
        assert_eq!(document.counts["permission_change"], 2);
    }

    #[test]
    fn fr_18_3_secret_access_and_plugin_install_stay_gaps_until_a_row_exists() {
        let orgs = vec!["amaris".to_owned()];
        let empty = project_audit("jarvis", &orgs, &sample(), &[]);
        assert_eq!(
            empty.gaps,
            vec!["secret_access".to_owned(), "plugin_install".to_owned()]
        );
        assert_eq!(empty.counts["secret_access"], 0);
        assert_eq!(empty.counts["plugin_install"], 0);
        assert!(empty
            .rows
            .iter()
            .all(|row| { row.category != "secret_access" && row.category != "plugin_install" }));

        let filled = project_audit(
            "jarvis",
            &orgs,
            &sample(),
            &[entry(
                "sec",
                12,
                "amaris",
                "secret_access",
                r#"{"name":"ci"}"#,
            )],
        );
        assert_eq!(filled.gaps, vec!["plugin_install".to_owned()]);
        assert_eq!(filled.counts["secret_access"], 1);
        let secret = filled.rows.iter().find(|row| row.id == "sec").unwrap();
        assert_eq!(secret.category, "secret_access");
        assert_eq!(secret.source, "enterprise");
    }

    #[test]
    fn fr_18_3_rows_are_ordered_by_time_then_id() {
        let orgs = vec!["amaris".to_owned()];
        let events = vec![
            envelope(
                "b",
                5,
                "jarvis",
                EventKind::Deployed {
                    env: "prod".to_owned(),
                },
            ),
            envelope(
                "a",
                5,
                "jarvis",
                EventKind::Merged {
                    sha: "abc".to_owned(),
                },
            ),
        ];
        let document = project_audit("jarvis", &orgs, &events, &[]);
        let ids: Vec<&str> = document.rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }
}
