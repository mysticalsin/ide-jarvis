//! Stage 2 module switches (PRD section 15, epics E2–E11).
//!
//! Every switch defaults off. The only on value is `1` after trimming.
//! Turning a switch on does not start the module: the record stays a `MOCK`
//! stub. This crate does not write the event log. Adapters still do not write
//! events. The enterprise RBAC flag is a different switch.

#![forbid(unsafe_code)]

use serde::Serialize;

/// Catalog stage name. The modules are Stage 2 prep, not a running stage.
pub const STAGE: &str = "stage-2";

/// On-screen and JSON label. A stub is never presented as a live module.
pub const MOCK_LABEL: &str = "MOCK";

/// Shown with every flag. The switch does not launch the epic.
pub const STUB_NOTE: &str = "This flag does not start the module.";

/// `GET` of a known module while its switch is off.
pub const OFF_ERROR: &str = "stage-2 module off";

/// `GET` of an id that is not in the catalog.
pub const UNKNOWN_ERROR: &str = "unknown stage-2 module";

/// One Stage 2 epic. The list is the PRD section 15 order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage2Module {
    pub id: &'static str,
    pub epic: &'static str,
    pub title: &'static str,
    /// Process environment variable. `1` is the only on value.
    pub env: &'static str,
}

/// Evaluated switch. `stub` is always true and `label` is always [`MOCK_LABEL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ModuleFlag {
    pub id: &'static str,
    pub epic: &'static str,
    pub title: &'static str,
    pub env: &'static str,
    pub enabled: bool,
    pub stub: bool,
    pub label: &'static str,
}

/// `GET /v1/stage2/flags` body. `stub` stays true whether or not a switch is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogBody {
    pub stage: &'static str,
    pub stub: bool,
    pub label: &'static str,
    pub note: &'static str,
    pub modules: Vec<ModuleFlag>,
}

/// Epics E2 through E11. Keep this list identical to `apps/web/src/stage2/flags.ts`.
pub const MODULES: &[Stage2Module] = &[
    Stage2Module {
        id: "factory-canvas",
        epic: "E2",
        title: "Factory canvas",
        env: "JARVIS_STAGE2_FACTORY_CANVAS",
    },
    Stage2Module {
        id: "merge-intelligence",
        epic: "E3",
        title: "Merge intelligence",
        env: "JARVIS_STAGE2_MERGE_INTELLIGENCE",
    },
    Stage2Module {
        id: "workspaces",
        epic: "E4",
        title: "Workspaces",
        env: "JARVIS_STAGE2_WORKSPACES",
    },
    Stage2Module {
        id: "memory-harness",
        epic: "E5",
        title: "Memory and harness",
        env: "JARVIS_STAGE2_MEMORY_HARNESS",
    },
    Stage2Module {
        id: "voice",
        epic: "E6",
        title: "Voice",
        env: "JARVIS_STAGE2_VOICE",
    },
    Stage2Module {
        id: "control-room",
        epic: "E7",
        title: "Control Room",
        env: "JARVIS_STAGE2_CONTROL_ROOM",
    },
    Stage2Module {
        id: "plugins",
        epic: "E8",
        title: "Plugins and skills",
        env: "JARVIS_STAGE2_PLUGINS",
    },
    Stage2Module {
        id: "enterprise",
        epic: "E9",
        title: "Enterprise",
        env: "JARVIS_STAGE2_ENTERPRISE",
    },
    Stage2Module {
        id: "mobile",
        epic: "E10",
        title: "Mobile",
        env: "JARVIS_STAGE2_MOBILE",
    },
    Stage2Module {
        id: "universe-brain",
        epic: "E11",
        title: "Universe and Brain",
        env: "JARVIS_STAGE2_UNIVERSE_BRAIN",
    },
];

impl CatalogBody {
    /// The current process environment. Missing variables stay off.
    pub fn current() -> Self {
        Self::from_modules(catalog_from_env())
    }

    pub fn from_modules(modules: Vec<ModuleFlag>) -> Self {
        Self {
            stage: STAGE,
            stub: true,
            label: MOCK_LABEL,
            note: STUB_NOTE,
            modules,
        }
    }
}

/// Environment names for the Stage 2 switches, in catalog order.
pub fn module_env_names() -> impl Iterator<Item = &'static str> {
    MODULES.iter().map(|module| module.env)
}

pub fn module_by_id(id: &str) -> Option<&'static Stage2Module> {
    MODULES.iter().find(|module| module.id == id)
}

/// `Some("1")` after trimming is the only on value.
pub fn is_on(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1"))
}

/// Read one module. `enabled` follows [`is_on`]. `stub` stays true.
pub fn evaluate(module: &'static Stage2Module, value: Option<&str>) -> ModuleFlag {
    ModuleFlag {
        id: module.id,
        epic: module.epic,
        title: module.title,
        env: module.env,
        enabled: is_on(value),
        stub: true,
        label: MOCK_LABEL,
    }
}

/// Evaluate every module. `lookup` returns the raw environment value.
pub fn catalog_with(mut lookup: impl FnMut(&str) -> Option<String>) -> Vec<ModuleFlag> {
    MODULES
        .iter()
        .map(|module| evaluate(module, lookup(module.env).as_deref()))
        .collect()
}

/// Read [`MODULES`] from the process environment.
pub fn catalog_from_env() -> Vec<ModuleFlag> {
    catalog_with(|key| std::env::var(key).ok())
}
