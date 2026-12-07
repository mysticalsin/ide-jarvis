//! Multi-harness catalog and automatic task-based harness selector.
//!
//! Each project stores harness profiles and card pins in an append-only log
//! (`profiles.jsonl`) alongside the FR-11 `harness.jsonl` log. Built-in task
//! harnesses are always available as defaults and can be customized, cloned,
//! toggled, or supplemented with custom visual harnesses.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::model::{HarnessFile, LoopBudgets};
use crate::studio::{parse_semver, Reject, StudioError};

const VALID_ACCENTS: &[&str] = &["blue", "amber", "emerald", "violet", "rose", "cyan"];

/// Declarative matching rules used to automatically select a harness for a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMatchRules {
    #[serde(default)]
    pub task_types: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub path_patterns: Vec<String>,
    #[serde(default)]
    pub lanes: Vec<String>,
    #[serde(default)]
    pub sizes: Vec<String>,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_priority() -> i32 {
    50
}

fn default_enabled() -> bool {
    true
}

impl Default for TaskMatchRules {
    fn default() -> Self {
        Self {
            task_types: Vec::new(),
            keywords: Vec::new(),
            path_patterns: Vec::new(),
            lanes: Vec::new(),
            sizes: Vec::new(),
            priority: 50,
            enabled: true,
        }
    }
}

/// A task-specialized harness blueprint wrapping a canonical FR-11 [`HarnessFile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tagline: String,
    #[serde(default = "default_accent")]
    pub accent: String,
    pub file: HarnessFile,
    #[serde(default)]
    pub task_match: TaskMatchRules,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub updated_at_ms: i64,
}

fn default_accent() -> String {
    "blue".to_owned()
}

/// Projection of all harness profiles and card assignments for a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    pub project: String,
    pub auto_select_enabled: bool,
    pub default_harness_id: String,
    pub profiles: Vec<HarnessProfile>,
    pub card_pins: BTreeMap<String, String>,
    pub supported_task_types: Vec<String>,
}

/// Request payload for automatic task-to-harness selection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSelectionRequest {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub task_type: Option<String>,
    #[serde(default)]
    pub lane: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub touched_paths: Vec<String>,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub override_harness_id: Option<String>,
}

/// Concrete signals that triggered a match for transparency in the UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchedSignals {
    pub task_types: Vec<String>,
    pub keywords: Vec<String>,
    pub paths: Vec<String>,
    pub lanes: Vec<String>,
    pub sizes: Vec<String>,
}

/// Ranked candidate score entry for transparent comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RankedCandidate {
    pub id: String,
    pub name: String,
    pub version: String,
    pub accent: String,
    pub score: i32,
    pub confidence: u8,
    pub enabled: bool,
    pub reasons: Vec<String>,
}

/// Result of automatically (or manually) selecting a harness for a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSelectionResult {
    pub selected: HarnessProfile,
    /// `"auto"`, `"manual_override"`, or `"fallback"`.
    pub selection_mode: String,
    pub confidence: u8,
    pub score: i32,
    pub reasons: Vec<String>,
    pub matched_signals: MatchedSignals,
    pub candidates: Vec<RankedCandidate>,
    pub pinned_on_card: bool,
    pub rollout_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CatalogEvent {
    seq: u64,
    ts_ms: i64,
    kind: CatalogKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum CatalogKind {
    ProfileSaved {
        profile: Box<HarnessProfile>,
    },
    ProfileDeleted {
        id: String,
    },
    CardPinned {
        card_id: String,
        harness_id: Option<String>,
    },
    AutoSelectToggled {
        enabled: bool,
    },
}

struct CatalogState {
    seq: u64,
    auto_select_enabled: bool,
    profiles: BTreeMap<String, HarnessProfile>,
    card_pins: BTreeMap<String, String>,
}

impl Default for CatalogState {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        for profile in builtin_profiles() {
            profiles.insert(profile.id.clone(), profile);
        }
        Self {
            seq: 0,
            auto_select_enabled: true,
            profiles,
            card_pins: BTreeMap::new(),
        }
    }
}

pub struct HarnessCatalog {
    root: PathBuf,
    state: CatalogState,
}

impl HarnessCatalog {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, StudioError> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        let log_path = root.join("profiles.jsonl");
        if !log_path.exists() {
            fs::File::create(&log_path)?;
        }
        let mut catalog = Self {
            root,
            state: CatalogState::default(),
        };
        catalog.replay_log()?;
        Ok(catalog)
    }

    pub fn snapshot(&self, project: &str) -> CatalogSnapshot {
        let mut profiles: Vec<HarnessProfile> = self.state.profiles.values().cloned().collect();
        profiles.sort_by(|a, b| {
            b.task_match
                .priority
                .cmp(&a.task_match.priority)
                .then_with(|| a.name.cmp(&b.name))
        });
        let default_harness_id = self.default_harness_id();
        CatalogSnapshot {
            project: project.to_owned(),
            auto_select_enabled: self.state.auto_select_enabled,
            default_harness_id,
            profiles,
            card_pins: self.state.card_pins.clone(),
            supported_task_types: supported_task_types(),
        }
    }

    pub fn save_profile(
        &mut self,
        mut profile: HarnessProfile,
    ) -> Result<HarnessProfile, StudioError> {
        let id = normalize_slug(&profile.id)?;
        let name = profile.name.trim().to_owned();
        if name.is_empty() || name.len() > 120 {
            return Err(Reject::InvalidId("harness name".into()).into());
        }
        parse_semver(&profile.file.version)?;
        if profile.file.instructions.trim().is_empty() {
            return Err(Reject::EmptyInput.into());
        }
        if profile.file.loop_budgets.max_iterations == 0
            || profile.file.loop_budgets.max_iterations > 200
            || profile.file.loop_budgets.max_tokens < 1_000
        {
            return Err(Reject::InvalidId("loop budgets".into()).into());
        }
        profile.id = id.clone();
        profile.file.id = id.clone();
        profile.name = name;
        profile.tagline = profile.tagline.trim().to_owned();
        profile.accent = normalize_accent(&profile.accent);
        profile.file.instructions = profile.file.instructions.trim().to_owned();
        profile.file.model_routing = if profile.file.model_routing.trim().is_empty() {
            "auto: default connected LLM".to_owned()
        } else {
            profile.file.model_routing.trim().to_owned()
        };
        profile.file.context_policy = if profile.file.context_policy.trim().is_empty() {
            "surgical".to_owned()
        } else {
            profile.file.context_policy.trim().to_owned()
        };
        profile.file.memory_policy = if profile.file.memory_policy.trim().is_empty() {
            "project-and-lessons".to_owned()
        } else {
            profile.file.memory_policy.trim().to_owned()
        };
        profile.file.skills = dedupe_clean(&profile.file.skills);
        profile.file.tools = dedupe_clean(&profile.file.tools);
        profile.file.permissions = dedupe_clean(&profile.file.permissions);
        profile.file.stop_conditions = dedupe_clean(&profile.file.stop_conditions);

        profile.task_match.task_types = dedupe_lower(&profile.task_match.task_types);
        profile.task_match.keywords = dedupe_lower(&profile.task_match.keywords);
        profile.task_match.path_patterns = dedupe_clean(&profile.task_match.path_patterns);
        profile.task_match.lanes = dedupe_lower(&profile.task_match.lanes);
        profile.task_match.sizes = dedupe_upper(&profile.task_match.sizes);
        profile.task_match.priority = profile.task_match.priority.clamp(0, 100);
        profile.builtin = is_builtin_id(&id);
        profile.updated_at_ms = now_ms();

        self.commit(CatalogKind::ProfileSaved {
            profile: Box::new(profile.clone()),
        })?;
        Ok(profile)
    }

    /// Removes a custom profile, or resets a modified built-in back to defaults.
    pub fn delete_or_reset_profile(&mut self, id: &str) -> Result<bool, StudioError> {
        let slug = normalize_slug(id)?;
        if !self.state.profiles.contains_key(&slug) {
            return Err(Reject::InvalidId("unknown harness profile".into()).into());
        }
        self.commit(CatalogKind::ProfileDeleted { id: slug })?;
        Ok(true)
    }

    pub fn set_auto_select(&mut self, enabled: bool) -> Result<bool, StudioError> {
        self.commit(CatalogKind::AutoSelectToggled { enabled })?;
        Ok(enabled)
    }

    pub fn pin_card(
        &mut self,
        card_id: &str,
        harness_id: Option<&str>,
    ) -> Result<Option<String>, StudioError> {
        validate_card_id(card_id)?;
        let resolved = match harness_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
        {
            Some(id) => {
                let slug = normalize_slug(id)?;
                if !self.state.profiles.contains_key(&slug) {
                    return Err(Reject::InvalidId(format!("unknown harness '{slug}'")).into());
                }
                Some(slug)
            }
            None => None,
        };
        self.commit(CatalogKind::CardPinned {
            card_id: card_id.to_owned(),
            harness_id: resolved.clone(),
        })?;
        Ok(resolved)
    }

    /// Select the best harness automatically for the given task, honoring manual pins.
    pub fn select_for_task(
        &self,
        req: &TaskSelectionRequest,
        rollout_version: Option<String>,
    ) -> Result<TaskSelectionResult, StudioError> {
        if self.state.profiles.is_empty() {
            return Err(StudioError::Store("no harness profiles configured".into()));
        }

        let card_pin = req
            .card_id
            .as_deref()
            .and_then(|cid| self.state.card_pins.get(cid))
            .cloned();

        let explicit_override = req
            .override_harness_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
            .map(ToOwned::to_owned);

        let pinned_on_card = card_pin.is_some();

        // Always compute ranked candidates so the user can inspect alternatives even on manual override.
        let mut evaluations: Vec<ProfileEval> = self
            .state
            .profiles
            .values()
            .map(|profile| score_profile(profile, req))
            .collect();

        evaluations.sort_by(|a, b| {
            b.profile
                .task_match
                .enabled
                .cmp(&a.profile.task_match.enabled)
                .then_with(|| b.total_score.cmp(&a.total_score))
                .then_with(|| b.signal_score.cmp(&a.signal_score))
                .then_with(|| {
                    b.profile
                        .task_match
                        .priority
                        .cmp(&a.profile.task_match.priority)
                })
                .then_with(|| a.profile.id.cmp(&b.profile.id))
        });

        let candidates: Vec<RankedCandidate> = evaluations
            .iter()
            .take(6)
            .map(|ev| RankedCandidate {
                id: ev.profile.id.clone(),
                name: ev.profile.name.clone(),
                version: ev.profile.file.version.clone(),
                accent: ev.profile.accent.clone(),
                score: ev.total_score,
                confidence: ev.confidence,
                enabled: ev.profile.task_match.enabled,
                reasons: ev.reasons.clone(),
            })
            .collect();

        if let Some(override_id) = explicit_override.or(card_pin) {
            if let Some(profile) = self.state.profiles.get(&override_id).cloned() {
                let reason = if pinned_on_card && req.override_harness_id.is_none() {
                    format!("Pinned on card to '{}'", profile.name)
                } else {
                    format!("Manual override selected '{}'", profile.name)
                };
                return Ok(TaskSelectionResult {
                    selected: profile,
                    selection_mode: "manual_override".to_owned(),
                    confidence: 100,
                    score: 100,
                    reasons: vec![reason],
                    matched_signals: MatchedSignals::default(),
                    candidates,
                    pinned_on_card,
                    rollout_version,
                });
            }
        }

        if !self.state.auto_select_enabled {
            let fallback = self.default_profile();
            return Ok(TaskSelectionResult {
                selected: fallback,
                selection_mode: "fallback".to_owned(),
                confidence: 50,
                score: 0,
                reasons: vec!["Automatic harness routing is paused; using default harness".into()],
                matched_signals: MatchedSignals::default(),
                candidates,
                pinned_on_card: false,
                rollout_version,
            });
        }

        if let Some(best) = evaluations
            .iter()
            .find(|ev| ev.profile.task_match.enabled && ev.signal_score > 0)
        {
            return Ok(TaskSelectionResult {
                selected: best.profile.clone(),
                selection_mode: "auto".to_owned(),
                confidence: best.confidence,
                score: best.total_score,
                reasons: best.reasons.clone(),
                matched_signals: best.signals.clone(),
                candidates,
                pinned_on_card: false,
                rollout_version,
            });
        }

        let fallback = self.default_profile();
        Ok(TaskSelectionResult {
            selected: fallback,
            selection_mode: "fallback".to_owned(),
            confidence: 45,
            score: 0,
            reasons: vec!["Default project harness (no specialized task signals matched)".into()],
            matched_signals: MatchedSignals::default(),
            candidates,
            pinned_on_card: false,
            rollout_version,
        })
    }

    fn default_harness_id(&self) -> String {
        if let Some(profile) = self.state.profiles.get("feature-builder") {
            if profile.task_match.enabled {
                return profile.id.clone();
            }
        }
        self.state
            .profiles
            .values()
            .find(|p| p.task_match.enabled)
            .or_else(|| self.state.profiles.values().next())
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "feature-builder".to_owned())
    }

    fn default_profile(&self) -> HarnessProfile {
        let id = self.default_harness_id();
        self.state
            .profiles
            .get(&id)
            .cloned()
            .unwrap_or_else(|| builtin_profiles().remove(0))
    }

    fn commit(&mut self, kind: CatalogKind) -> Result<(), StudioError> {
        let seq = self.state.seq + 1;
        let event = CatalogEvent {
            seq,
            ts_ms: now_ms(),
            kind,
        };
        let line =
            serde_json::to_string(&event).map_err(|err| StudioError::Store(err.to_string()))?;
        let mut file = OpenOptions::new().append(true).open(self.log_path())?;
        writeln!(file, "{line}")?;
        file.sync_all()?;
        self.apply(&event);
        self.state.seq = seq;
        Ok(())
    }

    fn replay_log(&mut self) -> Result<(), StudioError> {
        let text = fs::read_to_string(self.log_path())?;
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let event: CatalogEvent = serde_json::from_str(line)
                .map_err(|err| StudioError::Store(format!("profiles line {}: {err}", index + 1)))?;
            self.apply(&event);
            self.state.seq = event.seq;
        }
        Ok(())
    }

    fn apply(&mut self, event: &CatalogEvent) {
        match &event.kind {
            CatalogKind::ProfileSaved { profile } => {
                self.state
                    .profiles
                    .insert(profile.id.clone(), (**profile).clone());
            }
            CatalogKind::ProfileDeleted { id } => {
                if let Some(default) = builtin_profiles().into_iter().find(|p| p.id == *id) {
                    self.state.profiles.insert(id.clone(), default);
                } else {
                    self.state.profiles.remove(id);
                    self.state.card_pins.retain(|_, pinned| pinned != id);
                }
            }
            CatalogKind::CardPinned {
                card_id,
                harness_id,
            } => {
                if let Some(id) = harness_id {
                    self.state.card_pins.insert(card_id.clone(), id.clone());
                } else {
                    self.state.card_pins.remove(card_id);
                }
            }
            CatalogKind::AutoSelectToggled { enabled } => {
                self.state.auto_select_enabled = *enabled;
            }
        }
    }

    fn log_path(&self) -> PathBuf {
        self.root.join("profiles.jsonl")
    }
}

struct ProfileEval {
    profile: HarnessProfile,
    signal_score: i32,
    total_score: i32,
    confidence: u8,
    reasons: Vec<String>,
    signals: MatchedSignals,
}

fn score_profile(profile: &HarnessProfile, req: &TaskSelectionRequest) -> ProfileEval {
    if !profile.task_match.enabled {
        return ProfileEval {
            profile: profile.clone(),
            signal_score: 0,
            total_score: 0,
            confidence: 0,
            reasons: vec!["Auto-select disabled for this harness".into()],
            signals: MatchedSignals::default(),
        };
    }

    let mut signal_score: i32 = 0;
    let mut reasons = Vec::new();
    let mut signals = MatchedSignals::default();

    // 1. Exact task type match (+45)
    if let Some(task_type) = req
        .task_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let lower = task_type.to_ascii_lowercase();
        if profile.task_match.task_types.iter().any(|t| t == &lower) {
            signal_score += 45;
            signals.task_types.push(lower.clone());
            reasons.push(format!("Task type '{lower}' matches harness specialty"));
        }
    }

    // 2. Board lane affinity (+24)
    if let Some(lane) = req.lane.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let lower = lane.to_ascii_lowercase();
        if profile.task_match.lanes.iter().any(|l| l == &lower) {
            signal_score += 24;
            signals.lanes.push(lower.clone());
            reasons.push(format!("Board lane '{lower}' matches harness lane rule"));
        }
    }

    // 3. Touched file path patterns (+18 per unique pattern, capped at +36)
    let mut path_points = 0;
    for pattern in &profile.task_match.path_patterns {
        let clean_pat = pattern.trim().trim_matches('*').to_ascii_lowercase();
        if clean_pat.is_empty() {
            continue;
        }
        if let Some(matched_path) = req
            .touched_paths
            .iter()
            .find(|path| path.to_ascii_lowercase().contains(&clean_pat))
        {
            if !signals.paths.contains(pattern) {
                signals.paths.push(pattern.clone());
                if path_points < 36 {
                    path_points += 18;
                }
                reasons.push(format!("Path '{matched_path}' matches '{pattern}'"));
            }
        }
    }
    signal_score += path_points;

    // 4. Title & description keywords (+15 title, +8 description, capped at +45)
    let title_lower = req.title.to_ascii_lowercase();
    let desc_lower = req.description.to_ascii_lowercase();
    let title_tokens = tokenize(&title_lower);
    let desc_tokens = tokenize(&desc_lower);

    let mut keyword_points = 0;
    let mut matched_title_kws = Vec::new();
    let mut matched_desc_kws = Vec::new();
    for kw in &profile.task_match.keywords {
        let kw_lower = kw.trim().to_ascii_lowercase();
        if kw_lower.is_empty() {
            continue;
        }
        let in_title = matches_keyword(&title_lower, &title_tokens, &kw_lower);
        let in_desc = !in_title && matches_keyword(&desc_lower, &desc_tokens, &kw_lower);
        if in_title {
            signals.keywords.push(kw_lower.clone());
            matched_title_kws.push(kw_lower);
            keyword_points += 15;
        } else if in_desc {
            signals.keywords.push(kw_lower.clone());
            matched_desc_kws.push(kw_lower);
            keyword_points += 8;
        }
    }
    let capped_kw = keyword_points.min(45);
    signal_score += capped_kw;
    if !matched_title_kws.is_empty() {
        reasons.push(format!(
            "Title matches keywords: {}",
            matched_title_kws.join(", ")
        ));
    }
    if !matched_desc_kws.is_empty() {
        reasons.push(format!(
            "Details match keywords: {}",
            matched_desc_kws.join(", ")
        ));
    }

    // 5. Card size affinity (+8)
    if let Some(size) = req.size.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let upper = size.to_ascii_uppercase();
        if profile.task_match.sizes.iter().any(|s| s == &upper) {
            signal_score += 8;
            signals.sizes.push(upper.clone());
            reasons.push(format!("Task size '{upper}' matches harness sizing"));
        }
    }

    let priority_bonus = if signal_score > 0 {
        profile.task_match.priority / 10
    } else {
        0
    };
    let total_score = signal_score + priority_bonus;

    let confidence = if signal_score == 0 {
        0
    } else {
        let scaled = 45 + ((signal_score.min(100) * 54) / 90);
        u8::try_from(scaled.clamp(50, 99)).unwrap_or(99)
    };

    ProfileEval {
        profile: profile.clone(),
        signal_score,
        total_score,
        confidence,
        reasons,
        signals,
    }
}

fn tokenize(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .filter(|tok| !tok.is_empty())
        .collect()
}

fn matches_keyword(full_lower: &str, tokens: &BTreeSet<&str>, keyword: &str) -> bool {
    if keyword.contains(' ') {
        return full_lower.contains(keyword);
    }
    if tokens.contains(keyword) {
        return true;
    }
    // Allow prefix match for 4+ char stems (e.g. "refactor" matches "refactoring", "crash" matches "crashes")
    if keyword.len() >= 4 {
        tokens.iter().any(|tok| tok.starts_with(keyword))
    } else {
        false
    }
}

pub fn supported_task_types() -> Vec<String> {
    vec![
        "feature",
        "bugfix",
        "ui",
        "security",
        "review",
        "refactor",
        "testing",
        "devops",
        "docs",
        "research",
        "performance",
    ]
    .into_iter()
    .map(ToOwned::to_owned)
    .collect()
}

pub fn builtin_profiles() -> Vec<HarnessProfile> {
    vec![
        HarnessProfile {
            id: "feature-builder".into(),
            name: "Feature Builder".into(),
            tagline: "End-to-end feature implementation with balanced edits, tests, and typechecks."
                .into(),
            accent: "blue".into(),
            file: HarnessFile {
                id: "feature-builder".into(),
                version: "1.0.0".into(),
                instructions: "Plan the minimal clean change, implement across backend and UI, add unit + integration tests, and run the full build gate before finishing.".into(),
                model_routing: "frontier: plan & implement · fast: lint & format".into(),
                context_policy: "surgical".into(),
                memory_policy: "project-and-lessons".into(),
                skills: vec!["plan".into(), "edit".into(), "test".into(), "typecheck".into()],
                tools: vec![
                    "filesystem".into(),
                    "shell".into(),
                    "git".into(),
                    "search".into(),
                ],
                permissions: vec![
                    "workspace-write".into(),
                    "run-tests".into(),
                    "git-branch".into(),
                ],
                loop_budgets: LoopBudgets {
                    max_iterations: 12,
                    max_tokens: 64_000,
                },
                stop_conditions: vec![
                    "tests-pass".into(),
                    "typecheck-pass".into(),
                    "clippy-clean".into(),
                ],
            },
            task_match: TaskMatchRules {
                task_types: vec!["feature".into()],
                keywords: vec![
                    "implement".into(),
                    "add".into(),
                    "build".into(),
                    "create".into(),
                    "feature".into(),
                    "endpoint".into(),
                    "integrate".into(),
                    "support".into(),
                ],
                path_patterns: vec!["crates/".into(), "src/".into()],
                lanes: vec!["ready".into(), "working".into()],
                sizes: vec!["M".into(), "L".into()],
                priority: 50,
                enabled: true,
            },
            builtin: true,
            updated_at_ms: 0,
        },
        HarnessProfile {
            id: "bug-hunter".into(),
            name: "Bug Hunter & Triage".into(),
            tagline: "Reproduction-first debugging harness that isolates root causes and locks in regression tests.".into(),
            accent: "amber".into(),
            file: HarnessFile {
                id: "bug-hunter".into(),
                version: "1.0.0".into(),
                instructions: "Reproduce the failure deterministically first, isolate root cause via minimal diffs, fix the bug cleanly, and add a targeted regression test proving the fix.".into(),
                model_routing: "reasoning: root-cause · frontier: minimal patch".into(),
                context_policy: "surgical".into(),
                memory_policy: "project-and-lessons".into(),
                skills: vec![
                    "reproduce-first".into(),
                    "root-cause".into(),
                    "bisect".into(),
                    "test".into(),
                ],
                tools: vec![
                    "filesystem".into(),
                    "shell".into(),
                    "git".into(),
                    "logs".into(),
                    "search".into(),
                ],
                permissions: vec!["workspace-write".into(), "run-tests".into()],
                loop_budgets: LoopBudgets {
                    max_iterations: 10,
                    max_tokens: 48_000,
                },
                stop_conditions: vec!["regression-test-added".into(), "tests-pass".into()],
            },
            task_match: TaskMatchRules {
                task_types: vec!["bugfix".into()],
                keywords: vec![
                    "bug".into(),
                    "fix".into(),
                    "crash".into(),
                    "panic".into(),
                    "broken".into(),
                    "error".into(),
                    "race".into(),
                    "flaky".into(),
                    "regression".into(),
                    "500".into(),
                    "fail".into(),
                    "leak".into(),
                ],
                path_patterns: vec!["tests/".into()],
                lanes: vec!["ready".into(), "working".into()],
                sizes: vec!["S".into(), "M".into()],
                priority: 62,
                enabled: true,
            },
            builtin: true,
            updated_at_ms: 0,
        },
        HarnessProfile {
            id: "ui-craftsman".into(),
            name: "UI & UX Craftsman".into(),
            tagline: "Visual layout, theme tokens, interactive canvas, and live browser QA harness."
                .into(),
            accent: "violet".into(),
            file: HarnessFile {
                id: "ui-craftsman".into(),
                version: "1.0.0".into(),
                instructions: "Craft crisp dark & light mode interfaces using the design system tokens, verify keyboard accessibility, and visually inspect screenshots across desktop and mobile viewports.".into(),
                model_routing: "frontier: layout & polish · vision: visual QA".into(),
                context_policy: "full-file".into(),
                memory_policy: "project-and-lessons".into(),
                skills: vec![
                    "design-system".into(),
                    "accessibility".into(),
                    "browser-qa".into(),
                    "edit".into(),
                ],
                tools: vec![
                    "filesystem".into(),
                    "browser".into(),
                    "screenshot".into(),
                    "shell".into(),
                ],
                permissions: vec!["workspace-write".into(), "run-tests".into()],
                loop_budgets: LoopBudgets {
                    max_iterations: 10,
                    max_tokens: 56_000,
                },
                stop_conditions: vec![
                    "typecheck-pass".into(),
                    "visual-qa-clean".into(),
                    "no-console-errors".into(),
                ],
            },
            task_match: TaskMatchRules {
                task_types: vec!["ui".into()],
                keywords: vec![
                    "ui".into(),
                    "ux".into(),
                    "css".into(),
                    "layout".into(),
                    "theme".into(),
                    "dark".into(),
                    "light".into(),
                    "canvas".into(),
                    "drag".into(),
                    "modal".into(),
                    "responsive".into(),
                    "design".into(),
                    "visual".into(),
                    "component".into(),
                    "dashboard".into(),
                ],
                path_patterns: vec!["apps/web/".into(), ".tsx".into(), ".css".into()],
                lanes: vec!["ready".into(), "working".into()],
                sizes: vec!["S".into(), "M".into()],
                priority: 60,
                enabled: true,
            },
            builtin: true,
            updated_at_ms: 0,
        },
        HarnessProfile {
            id: "security-auditor".into(),
            name: "Security & Auth Hardener".into(),
            tagline: "Strict least-privilege harness for auth, secrets, RBAC, and input sanitization."
                .into(),
            accent: "rose".into(),
            file: HarnessFile {
                id: "security-auditor".into(),
                version: "1.0.0".into(),
                instructions: "Enforce defense-in-depth, zero plaintext credential persistence, strict input validation, and outbound secret redaction. Verify every boundary with negative security tests.".into(),
                model_routing: "reasoning: threat-model & audit".into(),
                context_policy: "full-file".into(),
                memory_policy: "security-lessons".into(),
                skills: vec![
                    "threat-model".into(),
                    "diff-audit".into(),
                    "test".into(),
                ],
                tools: vec!["filesystem".into(), "search".into(), "git".into(), "shell".into()],
                permissions: vec![
                    "workspace-write".into(),
                    "no-network-exfil".into(),
                    "redact-secrets".into(),
                ],
                loop_budgets: LoopBudgets {
                    max_iterations: 12,
                    max_tokens: 60_000,
                },
                stop_conditions: vec![
                    "zero-secret-leaks".into(),
                    "security-tests-pass".into(),
                    "clippy-clean".into(),
                ],
            },
            task_match: TaskMatchRules {
                task_types: vec!["security".into()],
                keywords: vec![
                    "security".into(),
                    "auth".into(),
                    "oauth".into(),
                    "token".into(),
                    "secret".into(),
                    "keychain".into(),
                    "rbac".into(),
                    "permission".into(),
                    "xss".into(),
                    "csrf".into(),
                    "encrypt".into(),
                    "sanitize".into(),
                    "vulnerability".into(),
                ],
                path_patterns: vec![
                    "rbac".into(),
                    "auth".into(),
                    "credentials".into(),
                    "privacy".into(),
                    "security".into(),
                ],
                lanes: vec!["ready".into(), "working".into(), "review".into()],
                sizes: vec!["S".into(), "M".into(), "L".into()],
                priority: 78,
                enabled: true,
            },
            builtin: true,
            updated_at_ms: 0,
        },
        HarnessProfile {
            id: "cross-family-reviewer".into(),
            name: "Cross-Family PR Reviewer".into(),
            tagline: "Read-only adversarial reviewer verifying spec criteria, diffs, and gate output.".into(),
            accent: "cyan".into(),
            file: HarnessFile {
                id: "cross-family-reviewer".into(),
                version: "1.0.0".into(),
                instructions: "Inspect the exact commit diff against acceptance criteria, check for fake tests, secret leaks, and out-of-scope edits without modifying files, and issue a concrete PASS/FAIL verdict.".into(),
                model_routing: "cross-family: opposite of author family".into(),
                context_policy: "diff-only".into(),
                memory_policy: "read-only-history".into(),
                skills: vec!["diff-audit".into(), "spec-conformance".into()],
                tools: vec!["git".into(), "diff".into(), "search".into()],
                permissions: vec!["read-only".into()],
                loop_budgets: LoopBudgets {
                    max_iterations: 6,
                    max_tokens: 32_000,
                },
                stop_conditions: vec!["verdict-issued".into()],
            },
            task_match: TaskMatchRules {
                task_types: vec!["review".into(), "refactor".into()],
                keywords: vec![
                    "review".into(),
                    "audit".into(),
                    "pr".into(),
                    "diff".into(),
                    "verify".into(),
                    "architecture".into(),
                ],
                path_patterns: Vec::new(),
                lanes: vec!["review".into()],
                sizes: vec!["S".into(), "M".into(), "L".into()],
                priority: 70,
                enabled: true,
            },
            builtin: true,
            updated_at_ms: 0,
        },
        HarnessProfile {
            id: "qa-verifier".into(),
            name: "QA & Verification".into(),
            tagline: "End-to-end Playwright, integration gates, CI verification, and release checks.".into(),
            accent: "emerald".into(),
            file: HarnessFile {
                id: "qa-verifier".into(),
                version: "1.0.0".into(),
                instructions: "Run end-to-end user journeys in a real browser and against real daemon processes, assert measured evidence, and record reproducible test output with zero mocked success claims.".into(),
                model_routing: "fast: test execution · frontier: flaky triage".into(),
                context_policy: "repo-map".into(),
                memory_policy: "project-and-lessons".into(),
                skills: vec![
                    "e2e-playwright".into(),
                    "test".into(),
                    "browser-qa".into(),
                ],
                tools: vec![
                    "shell".into(),
                    "browser".into(),
                    "screenshot".into(),
                    "git".into(),
                ],
                permissions: vec!["workspace-write".into(), "run-tests".into()],
                loop_budgets: LoopBudgets {
                    max_iterations: 8,
                    max_tokens: 40_000,
                },
                stop_conditions: vec!["all-gates-green".into(), "tests-pass".into()],
            },
            task_match: TaskMatchRules {
                task_types: vec!["testing".into(), "devops".into()],
                keywords: vec![
                    "test".into(),
                    "qa".into(),
                    "e2e".into(),
                    "playwright".into(),
                    "ci".into(),
                    "benchmark".into(),
                    "coverage".into(),
                    "smoke".into(),
                    "pipeline".into(),
                    "release".into(),
                ],
                path_patterns: vec![
                    "scripts/".into(),
                    ".github/workflows/".into(),
                    "tests/".into(),
                ],
                lanes: vec!["qa".into(), "ready_to_merge".into()],
                sizes: vec!["S".into(), "M".into()],
                priority: 65,
                enabled: true,
            },
            builtin: true,
            updated_at_ms: 0,
        },
    ]
}

fn is_builtin_id(id: &str) -> bool {
    builtin_profiles().iter().any(|p| p.id == id)
}

fn normalize_slug(raw: &str) -> Result<String, Reject> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
    {
        Err(Reject::InvalidId("harness id".into()))
    } else {
        Ok(trimmed)
    }
}

fn validate_card_id(card_id: &str) -> Result<(), Reject> {
    if card_id.is_empty()
        || card_id.len() > 128
        || !card_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Err(Reject::InvalidId("card id".into()))
    } else {
        Ok(())
    }
}

fn normalize_accent(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if VALID_ACCENTS.contains(&lower.as_str()) {
        lower
    } else {
        "blue".to_owned()
    }
}

fn dedupe_clean(items: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn dedupe_lower(items: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in items {
        let lower = item.trim().to_ascii_lowercase();
        if !lower.is_empty() && seen.insert(lower.clone()) {
            out.push(lower);
        }
    }
    out
}

fn dedupe_upper(items: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in items {
        let upper = item.trim().to_ascii_uppercase();
        if !upper.is_empty() && seen.insert(upper.clone()) {
            out.push(upper);
        }
    }
    out
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
