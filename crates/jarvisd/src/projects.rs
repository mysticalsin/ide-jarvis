//! Explicit project routes.
//!
//! Stage 1 addressed a project only as a path on the board
//! (`GET /v1/projects/{id}/board`). These routes record the project in the
//! enterprise directory. They do not append an event. The board routes still
//! serve an empty projection for an id that was never created.

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use jarvis_rbac::{EnterpriseFlags, ProjectRecord, RbacError, DEFAULT_ORG_ID};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::enterprise::{with_directory, DirectoryError};

pub fn router() -> Router {
    Router::new()
        .route("/v1/projects", get(list_projects).post(create_project))
        .route("/v1/projects/{id}", get(get_project))
}

#[derive(Deserialize)]
struct OrgQuery {
    #[serde(default)]
    org_id: Option<String>,
}

#[derive(Serialize)]
struct ProjectBody {
    org_id: String,
    id: String,
    name: String,
    created_at_ms: i64,
}

#[derive(Serialize)]
struct ProjectList {
    org_id: String,
    projects: Vec<ProjectBody>,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

async fn create_project(body: Bytes) -> Response {
    let value: Value = match serde_json::from_slice::<Value>(&body) {
        Ok(value) if value.is_object() => value,
        Ok(_) => return error_response(StatusCode::BAD_REQUEST, "body must be a json object"),
        Err(_) => return error_response(StatusCode::BAD_REQUEST, "body is not json"),
    };
    let id = match text_field(&value, "id") {
        Ok(id) => id.to_owned(),
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let name = match text_field(&value, "name") {
        Ok(name) => name.to_owned(),
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let org_field = match org_field(&value) {
        Ok(org) => org,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, message),
    };
    let org = match requested_org(org_field.as_deref()) {
        Ok(org) => org,
        Err(status) => return error_response(status, "not found"),
    };
    let record = match call(|directory| directory.create_project(&org, &id, &name)) {
        Ok(record) => record,
        Err(response) => return response,
    };
    json_response(StatusCode::CREATED, &project_body(record))
}

async fn list_projects(Query(query): Query<OrgQuery>) -> Response {
    let org = match requested_org(query.org_id.as_deref()) {
        Ok(org) => org,
        Err(status) => return error_response(status, "not found"),
    };
    let projects = match call(|directory| directory.list_projects(&org)) {
        Ok(projects) => projects,
        Err(response) => return response,
    };
    json_response(
        StatusCode::OK,
        &ProjectList {
            org_id: org,
            projects: projects.into_iter().map(project_body).collect(),
        },
    )
}

async fn get_project(Path(id): Path<String>, Query(query): Query<OrgQuery>) -> Response {
    let org = match requested_org(query.org_id.as_deref()) {
        Ok(org) => org,
        Err(status) => return error_response(status, "not found"),
    };
    let record = match call(|directory| directory.project(&org, id.trim())) {
        Ok(record) => record,
        Err(response) => return response,
    };
    match record {
        Some(record) => json_response(StatusCode::OK, &project_body(record)),
        None => error_response(StatusCode::NOT_FOUND, "not found"),
    }
}

fn requested_org(org_id: Option<&str>) -> Result<String, StatusCode> {
    let org = match org_id.map(str::trim) {
        Some(value) if !value.is_empty() => value.to_owned(),
        _ => DEFAULT_ORG_ID.to_owned(),
    };
    if !EnterpriseFlags::from_env().multi_org_rbac && org != DEFAULT_ORG_ID {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(org)
}

fn text_field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    match value.get(key) {
        Some(Value::String(text)) => Ok(text.as_str()),
        Some(_) => Err(format!("{key} must be a string")),
        None => Err(format!("missing {key}")),
    }
}

fn org_field(value: &Value) -> Result<Option<String>, String> {
    match value.get("org_id") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(org)) => Ok(Some(org.clone())),
        Some(_) => Err("org_id must be a string".to_owned()),
    }
}

fn call<T>(f: impl FnOnce(&jarvis_rbac::Directory) -> Result<T, RbacError>) -> Result<T, Response> {
    match with_directory(f) {
        Ok(value) => Ok(value),
        Err(DirectoryError::Unavailable) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "enterprise directory was not initialized",
        )),
        Err(DirectoryError::Failed(err)) => Err(error_response_for(err)),
    }
}

fn error_response_for(err: RbacError) -> Response {
    match err {
        RbacError::InvalidProject { reason } => error_response(StatusCode::BAD_REQUEST, reason),
        RbacError::InvalidId => error_response(StatusCode::BAD_REQUEST, err.to_string()),
        RbacError::Duplicate { .. } => error_response(StatusCode::CONFLICT, err.to_string()),
        RbacError::UnknownOrg { .. } => error_response(StatusCode::NOT_FOUND, "not found"),
        other => error_response(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

fn project_body(record: ProjectRecord) -> ProjectBody {
    ProjectBody {
        org_id: record.org_id,
        id: record.id,
        name: record.name,
        created_at_ms: record.created_at_ms,
    }
}

fn json_response(status: StatusCode, body: &impl Serialize) -> Response {
    let bytes = serde_json::to_vec(body).expect("response json");
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(bytes))
        .expect("response")
}

fn error_response(status: StatusCode, message: impl Into<String>) -> Response {
    json_response(
        status,
        &ErrorBody {
            error: message.into(),
        },
    )
}
