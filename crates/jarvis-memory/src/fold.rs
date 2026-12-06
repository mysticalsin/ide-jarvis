//! Brain fold: lobes are banks, lessons are neurons lit by measured effect.
//!
//! The fold reads stored rows. It does not invent a lobe, a neuron, or a spark
//! for data that was not retained, recorded, or recalled. Brightness is the
//! lesson's measured effect in thousandths. A dim neuron is an active lesson
//! that is still inside the effect window and already below the floor.

use serde::{Deserialize, Serialize};

use crate::model::{bank_id, Bank, BankScope, EffectWindow, Lesson, Memory, PersistenceKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrainFold {
    pub org_id: String,
    pub project_id: String,
    pub source: PersistenceKind,
    pub lobes: Vec<Lobe>,
    pub neurons: Vec<Neuron>,
    pub synapses: Vec<Synapse>,
    pub sparks: Vec<Spark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lobe {
    pub id: String,
    pub scope: BankScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeuronKind {
    Memory,
    Lesson,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Neuron {
    pub id: String,
    pub lobe_id: String,
    pub kind: NeuronKind,
    pub title: String,
    pub card_id: Option<String>,
    /// 1000 is fully lit. Unmeasured lessons are 0 and `measured` is false.
    pub brightness_millis: u32,
    pub measured: bool,
    pub dim: bool,
    pub retired: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SynapseKind {
    Event,
    SourceRun,
    Bank,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Synapse {
    pub from_id: String,
    pub to_id: String,
    pub kind: SynapseKind,
}

/// A recall an agent actually made. The ids are the memories that recall returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spark {
    pub id: String,
    pub agent_id: String,
    pub bank_id: String,
    pub memory_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredRecall {
    pub id: String,
    pub agent_id: String,
    pub bank_id: String,
    pub memory_ids: Vec<String>,
}

pub(crate) struct FoldRows<'a> {
    pub org_id: &'a str,
    pub project_id: &'a str,
    pub window: EffectWindow,
    pub banks: &'a [Bank],
    pub memories: &'a [Memory],
    pub lessons: &'a [Lesson],
    pub recalls: &'a [StoredRecall],
}

pub(crate) fn project(rows: FoldRows<'_>) -> BrainFold {
    let project_lobe = bank_id(
        rows.org_id,
        &BankScope::Project {
            project_id: rows.project_id.to_owned(),
        },
    );
    let mut lobes: Vec<Lobe> = rows
        .banks
        .iter()
        .filter(|bank| bank.org_id == rows.org_id && lobe_in_project(&bank.scope, rows.project_id))
        .map(|bank| Lobe {
            id: bank.id.clone(),
            scope: bank.scope.clone(),
        })
        .collect();
    let have_project_lobe = lobes.iter().any(|lobe| lobe.id == project_lobe);
    if !have_project_lobe
        && rows
            .lessons
            .iter()
            .any(|lesson| lesson_in_project(lesson, rows.project_id))
    {
        lobes.push(Lobe {
            id: project_lobe.clone(),
            scope: BankScope::Project {
                project_id: rows.project_id.to_owned(),
            },
        });
    }
    lobes.sort_by(|left, right| {
        left.scope
            .sort_key()
            .cmp(&right.scope.sort_key())
            .then_with(|| left.id.cmp(&right.id))
    });
    let lobe_ids: Vec<String> = lobes.iter().map(|lobe| lobe.id.clone()).collect();

    let mut neurons = Vec::new();
    let mut synapses = Vec::new();
    for memory in rows.memories {
        if !lobe_ids.iter().any(|id| id == &memory.bank_id) {
            continue;
        }
        neurons.push(Neuron {
            id: memory.id.clone(),
            lobe_id: memory.bank_id.clone(),
            kind: NeuronKind::Memory,
            title: memory.content.clone(),
            card_id: memory.card_id.clone(),
            brightness_millis: 1000,
            measured: true,
            dim: false,
            retired: false,
        });
        for event_id in &memory.event_ids {
            synapses.push(Synapse {
                from_id: memory.id.clone(),
                to_id: format!("event:{event_id}"),
                kind: SynapseKind::Event,
            });
        }
    }
    for lesson in rows.lessons {
        if !lesson_in_project(lesson, rows.project_id) {
            continue;
        }
        let retired = lesson.status == crate::model::LessonStatus::Retracted;
        neurons.push(Neuron {
            id: lesson.id.clone(),
            lobe_id: project_lobe.clone(),
            kind: NeuronKind::Lesson,
            title: lesson.root_cause.clone(),
            card_id: None,
            brightness_millis: lesson.effect_millis().unwrap_or(0),
            measured: lesson.measured(),
            dim: lesson.dim(rows.window),
            retired,
        });
        synapses.push(Synapse {
            from_id: lesson.id.clone(),
            to_id: format!("run:{}", lesson.source_run),
            kind: SynapseKind::SourceRun,
        });
        synapses.push(Synapse {
            from_id: lesson.id.clone(),
            to_id: project_lobe.clone(),
            kind: SynapseKind::Bank,
        });
    }
    neurons.sort_by(|left, right| {
        left.lobe_id
            .cmp(&right.lobe_id)
            .then_with(|| left.id.cmp(&right.id))
    });
    synapses.sort_by(|left, right| {
        left.from_id
            .cmp(&right.from_id)
            .then_with(|| left.to_id.cmp(&right.to_id))
            .then_with(|| kind_ord(left.kind).cmp(&kind_ord(right.kind)))
    });

    let mut sparks: Vec<Spark> = rows
        .recalls
        .iter()
        .filter(|recall| lobe_ids.iter().any(|id| id == &recall.bank_id))
        .map(|recall| Spark {
            id: recall.id.clone(),
            agent_id: recall.agent_id.clone(),
            bank_id: recall.bank_id.clone(),
            memory_ids: recall.memory_ids.clone(),
        })
        .collect();
    sparks.sort_by(|left, right| left.id.cmp(&right.id));

    BrainFold {
        org_id: rows.org_id.to_owned(),
        project_id: rows.project_id.to_owned(),
        source: PersistenceKind::LocalStub,
        lobes,
        neurons,
        synapses,
        sparks,
    }
}

fn lobe_in_project(scope: &BankScope, project_id: &str) -> bool {
    match scope {
        BankScope::Project { project_id: id } => id == project_id,
        BankScope::User { .. } | BankScope::AgentRole { .. } => true,
    }
}

fn lesson_in_project(lesson: &Lesson, project_id: &str) -> bool {
    lesson.scope.project.as_deref() == Some(project_id)
}

fn kind_ord(kind: SynapseKind) -> u8 {
    match kind {
        SynapseKind::Bank => 0,
        SynapseKind::Event => 1,
        SynapseKind::SourceRun => 2,
    }
}
