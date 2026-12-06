//! Factory state machines → board lanes.
//!
//! The software factory declares its machines in `code/machines.py`; they are
//! exported to `factory/machines.json`. This table says which lane each factory
//! state shows in. The test fails the day the factory adds a state the board
//! does not place, so the two can never drift apart silently.

use crate::Lane;

/// Machines whose states are card positions. CONTEXT, RELAY, WORKTREE,
/// REFRESH_LOCK, LESSON, LOOP_RUN, FAILOVER, MODEL_PAIR and SKILL_LOOP describe
/// sessions, memory or infrastructure, and show as badges, not lanes.
pub const CARD_MACHINES: [&str; 5] = ["ROADMAP", "EXECUTION", "AUTOPILOT", "SHIP", "PROPOSAL"];

pub fn lane_for(machine: &str, state: &str) -> Option<Lane> {
    use Lane::*;
    Some(match (machine, state) {
        ("ROADMAP", "wanted") => Ideas,
        ("ROADMAP", "ready") => Ready,
        ("ROADMAP", "in-progress") => Working,
        ("ROADMAP", "review") => Review,
        ("ROADMAP", "done") => Lane::Merged,
        ("ROADMAP", "dropped") => Lane::Dropped,

        ("EXECUTION", "research" | "plan" | "challenge" | "execute" | "validate") => Working,
        ("EXECUTION", "qa") => Qa,
        ("EXECUTION", "qa-blocked") => NeedsYou,
        ("EXECUTION", "review-ready") => Review,
        ("EXECUTION", "returned-ready") => Ready,

        ("AUTOPILOT", "picked" | "claimed" | "worktree" | "lane") => Ready,
        ("AUTOPILOT", "design" | "packet-check") => Specced,
        ("AUTOPILOT", "awaiting-approval" | "parked" | "qa-blocked") => NeedsYou,
        ("AUTOPILOT", "research" | "plan" | "plan-check" | "debate" | "execute" | "verify") => {
            Working
        }
        ("AUTOPILOT", "qa" | "qa-check") => Qa,
        ("AUTOPILOT", "review-check" | "review") => Review,
        // The factory sends a failed ticket back to ready with a note; the card keeps a failure flag.
        ("AUTOPILOT", "failed") => Ready,

        ("SHIP", "merge") => ReadyToMerge,
        ("SHIP", "deploy") => Lane::Merged,
        ("SHIP", "live") => Shipped,

        ("PROPOSAL", "pending" | "held") => NeedsYou,
        ("PROPOSAL", "approved") => Specced,
        ("PROPOSAL", "rejected" | "retired") => Lane::Dropped,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MACHINES: &str = include_str!("../../../factory/machines.json");

    #[test]
    fn every_card_state_in_the_factory_has_a_lane() {
        let v: serde_json::Value = serde_json::from_str(MACHINES).expect("machines.json parses");
        let mut unplaced = vec![];
        let mut placed = 0;
        for m in CARD_MACHINES {
            let states = v["machines"][m]["states"]
                .as_array()
                .unwrap_or_else(|| panic!("{m} missing from machines.json"));
            for s in states {
                let s = s.as_str().unwrap();
                match lane_for(m, s) {
                    Some(_) => placed += 1,
                    None => unplaced.push(format!("{m}.{s}")),
                }
            }
        }
        assert!(
            unplaced.is_empty(),
            "factory states with no lane: {unplaced:?}"
        );
        assert_eq!(placed, 6 + 9 + 20 + 3 + 5);
    }

    /// The card-template picker offers these five shapes. Each initial state is
    /// the factory machine's `initial`, and the lane is `lane_for` of that pair.
    #[test]
    fn card_template_initial_states_use_the_picker_lanes() {
        let v: serde_json::Value = serde_json::from_str(MACHINES).expect("machines.json parses");
        let picker = [
            ("ROADMAP", "wanted", "ideas"),
            ("EXECUTION", "research", "working"),
            ("AUTOPILOT", "picked", "ready"),
            ("SHIP", "merge", "ready_to_merge"),
            ("PROPOSAL", "pending", "needs_you"),
        ];
        assert_eq!(
            CARD_MACHINES.len(),
            picker.len(),
            "picker shapes and card machines drifted"
        );
        for (machine, initial, lane) in picker {
            assert!(
                CARD_MACHINES.contains(&machine),
                "{machine} is not a card machine"
            );
            let declared = v["machines"][machine]["initial"]
                .as_str()
                .unwrap_or_else(|| panic!("{machine} has no initial state"));
            assert_eq!(declared, initial, "{machine} initial state");
            let placed = lane_for(machine, declared)
                .unwrap_or_else(|| panic!("{machine}.{declared} has no lane"));
            assert_eq!(
                serde_json::to_value(placed).expect("lane serializes"),
                serde_json::Value::String(lane.to_owned()),
                "{machine}.{declared}"
            );
        }
        let machines = v["machines"].as_object().expect("machines object");
        for name in machines.keys() {
            if CARD_MACHINES.contains(&name.as_str()) {
                continue;
            }
            assert!(
                !picker
                    .iter()
                    .any(|(machine, _, _)| *machine == name.as_str()),
                "{name} is not a card template"
            );
        }
    }

    #[test]
    fn tony_states_land_in_needs_you() {
        for (m, s) in [
            ("AUTOPILOT", "awaiting-approval"),
            ("AUTOPILOT", "parked"),
            ("PROPOSAL", "pending"),
            ("EXECUTION", "qa-blocked"),
        ] {
            assert_eq!(lane_for(m, s), Some(Lane::NeedsYou), "{m}.{s}");
        }
    }
}
