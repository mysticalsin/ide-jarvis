//! `GET /v1/roster` — registered agents and the PTY sessions this process owns.
//!
//! The body is a projection of daemon state. It does not invent agents or
//! sessions. `source` is always `live`.

use axum::routing::get;
use axum::Json;
use axum::Router;
use jarvis_pty::PtyManager;
use serde::Serialize;

use crate::sessions::{self, SessionBinding};
use crate::start;

pub fn router() -> Router {
    Router::new().route("/v1/roster", get(list_roster))
}

async fn list_roster() -> Json<RosterBody> {
    Json(snapshot(&start::pty_manager()))
}

fn snapshot(manager: &PtyManager) -> RosterBody {
    let bindings = sessions::bindings();
    let sessions: Vec<RosterSession> = manager
        .list()
        .into_iter()
        .map(|row| {
            let bound = bindings
                .iter()
                .find(|binding| binding.terminal_id == row.id);
            session_from(
                row.id,
                row.owner.as_str(),
                row.running,
                row.needs_input,
                bound,
            )
        })
        .collect();

    let mut agents: Vec<RosterAgent> = start::registered_agents()
        .into_iter()
        .map(|agent| {
            let mine: Vec<RosterSession> = sessions
                .iter()
                .filter(|session| session.agent_id.as_deref() == Some(agent.id))
                .cloned()
                .collect();
            let active = mine.iter().any(|session| session.running);
            RosterAgent {
                id: agent.id.to_owned(),
                family: agent.family.to_owned(),
                active,
                sessions: mine,
            }
        })
        .collect();
    agents.sort_by(|left, right| left.id.cmp(&right.id));

    RosterBody {
        source: "live",
        agents,
        sessions,
    }
}

fn session_from(
    terminal_id: String,
    owner: &str,
    running: bool,
    needs_input: bool,
    bound: Option<&SessionBinding>,
) -> RosterSession {
    RosterSession {
        terminal_id,
        card_id: bound.map(|binding| binding.card_id.clone()),
        project_id: bound.map(|binding| binding.project_id.clone()),
        agent_id: bound.map(|binding| binding.agent_id.clone()),
        family: bound.map(|binding| binding.family.clone()),
        owner: owner.to_owned(),
        running,
        needs_input,
    }
}

#[derive(Serialize)]
struct RosterBody {
    source: &'static str,
    agents: Vec<RosterAgent>,
    sessions: Vec<RosterSession>,
}

#[derive(Serialize)]
struct RosterAgent {
    id: String,
    family: String,
    active: bool,
    sessions: Vec<RosterSession>,
}

#[derive(Clone, Serialize)]
struct RosterSession {
    terminal_id: String,
    card_id: Option<String>,
    project_id: Option<String>,
    agent_id: Option<String>,
    family: Option<String>,
    owner: String,
    running: bool,
    needs_input: bool,
}
