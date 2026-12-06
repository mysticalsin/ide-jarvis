//! Port claims for Control Room sessions.
//!
//! A port held by two or more sessions is a conflict on every one of those
//! sessions. The suggested port is the next port that nobody holds.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::ControlError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortConflict {
    pub port: u16,
    pub sessions: Vec<String>,
    pub suggested_port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaimOutcome {
    pub port: u16,
    pub session_id: String,
    pub conflict: bool,
    pub sessions: Vec<String>,
    pub suggested_port: Option<u16>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct PortState {
    declared: Vec<StoredClaim>,
    observed: Vec<StoredObserved>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredClaim {
    session_id: String,
    port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredObserved {
    session_id: String,
    ports: Vec<u16>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PortTable {
    declared: BTreeSet<(String, u16)>,
    observed: BTreeMap<String, BTreeSet<u16>>,
}

impl PortTable {
    pub(crate) fn from_state(state: PortState) -> Self {
        let mut table = Self::default();
        for claim in state.declared {
            if claim.port != 0 {
                table.declared.insert((claim.session_id, claim.port));
            }
        }
        for observed in state.observed {
            table
                .observed
                .insert(observed.session_id, observed.ports.into_iter().collect());
        }
        table
    }

    pub(crate) fn state(&self) -> PortState {
        PortState {
            declared: self
                .declared
                .iter()
                .map(|(session_id, port)| StoredClaim {
                    session_id: session_id.clone(),
                    port: *port,
                })
                .collect(),
            observed: self
                .observed
                .iter()
                .map(|(session_id, ports)| StoredObserved {
                    session_id: session_id.clone(),
                    ports: ports.iter().copied().collect(),
                })
                .collect(),
        }
    }

    pub(crate) fn claim(
        &mut self,
        session_id: &str,
        port: u16,
    ) -> Result<ClaimOutcome, ControlError> {
        if port == 0 {
            return Err(ControlError::invalid("port 0 is not a bindable port"));
        }
        self.declared.insert((session_id.to_owned(), port));
        Ok(self.outcome(session_id, port))
    }

    pub(crate) fn release(&mut self, session_id: &str, port: u16) -> ClaimOutcome {
        self.declared.remove(&(session_id.to_owned(), port));
        if let Some(ports) = self.observed.get_mut(session_id) {
            ports.remove(&port);
        }
        self.outcome(session_id, port)
    }

    pub(crate) fn set_observed(&mut self, session_id: &str, ports: &[u16]) {
        let set = ports
            .iter()
            .copied()
            .filter(|port| *port != 0)
            .collect::<BTreeSet<_>>();
        self.observed.insert(session_id.to_owned(), set);
    }

    pub(crate) fn conflicts(&self) -> Vec<PortConflict> {
        let mut ports: BTreeSet<u16> = self.declared.iter().map(|(_, port)| *port).collect();
        for observed in self.observed.values() {
            ports.extend(observed.iter().copied());
        }
        ports
            .into_iter()
            .filter_map(|port| {
                let sessions: Vec<String> = self.holders(port).into_iter().collect();
                if sessions.len() < 2 {
                    return None;
                }
                Some(PortConflict {
                    port,
                    suggested_port: self.next_free(port),
                    sessions,
                })
            })
            .collect()
    }

    pub(crate) fn conflicts_for(&self, session_id: &str) -> Vec<PortConflict> {
        self.conflicts()
            .into_iter()
            .filter(|conflict| conflict.sessions.iter().any(|id| id == session_id))
            .collect()
    }

    fn outcome(&self, session_id: &str, port: u16) -> ClaimOutcome {
        let sessions: Vec<String> = self.holders(port).into_iter().collect();
        let conflict = sessions.len() >= 2;
        ClaimOutcome {
            port,
            session_id: session_id.to_owned(),
            conflict,
            sessions,
            suggested_port: if conflict { self.next_free(port) } else { None },
        }
    }

    fn holders(&self, port: u16) -> BTreeSet<String> {
        let mut holders = BTreeSet::new();
        for (session_id, claimed) in &self.declared {
            if *claimed == port {
                holders.insert(session_id.clone());
            }
        }
        for (session_id, ports) in &self.observed {
            if ports.contains(&port) {
                holders.insert(session_id.clone());
            }
        }
        holders
    }

    fn next_free(&self, from: u16) -> Option<u16> {
        let mut port = from.wrapping_add(1);
        if port == 0 {
            port = 1;
        }
        let start = port;
        loop {
            if self.holders(port).is_empty() {
                return Some(port);
            }
            port = port.wrapping_add(1);
            if port == 0 {
                port = 1;
            }
            if port == start {
                return None;
            }
        }
    }
}
