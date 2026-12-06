//! Factory workflow templates and the live node projection.
//!
//! A workflow is versioned JSON. Node state is not stored anywhere else: [`project`]
//! folds one card's event log into idle, running, waiting, passed, failed, or skipped.
//! Tokens and cost are absent from the event contract, so the projection leaves them
//! empty rather than inventing numbers.

mod gallery;
mod project;
mod template;

pub use gallery::{gallery, Availability, GalleryNode, GalleryTemplate};
pub use project::{project, NodeProjection, NodeState, Projection};
pub use template::{
    software_factory_12_stage, template_source, Activity, Edge, Hook, Node, NodeType, When,
    Workflow, NO_GATES_CONFIGURED,
};
