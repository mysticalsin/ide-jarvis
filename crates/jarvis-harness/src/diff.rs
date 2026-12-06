//! Structural diff of two harness files (FR-11.2).

use crate::model::{FieldChange, HarnessFile};

pub fn diff_files(before: &HarnessFile, after: &HarnessFile) -> Vec<FieldChange> {
    let left = fields(before);
    let right = fields(after);
    left.into_iter()
        .zip(right)
        .filter_map(|((name, earlier), (_, later))| {
            if earlier == later {
                None
            } else {
                Some(FieldChange {
                    field: name.to_owned(),
                    before: earlier,
                    after: later,
                })
            }
        })
        .collect()
}

fn fields(file: &HarnessFile) -> Vec<(&'static str, String)> {
    vec![
        ("id", file.id.clone()),
        ("version", file.version.clone()),
        ("instructions", file.instructions.clone()),
        ("model_routing", file.model_routing.clone()),
        ("context_policy", file.context_policy.clone()),
        ("memory_policy", file.memory_policy.clone()),
        ("skills", file.skills.join("\n")),
        ("tools", file.tools.join("\n")),
        ("permissions", file.permissions.join("\n")),
        (
            "loop_budgets",
            format!(
                "{} {}",
                file.loop_budgets.max_iterations, file.loop_budgets.max_tokens
            ),
        ),
        ("stop_conditions", file.stop_conditions.join("\n")),
    ]
}
