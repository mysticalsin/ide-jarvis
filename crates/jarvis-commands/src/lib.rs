//! Command catalog shared by the palette, the hotkey hub, and voice phrase resolve.
//!
//! The list lives in `apps/web/src/palette/commands.json`. Keyboard and voice
//! name the same ids. [`resolve`] only looks a phrase up. It does not run the
//! command and it does not write the event log. Adapters never write events.
//! A `mock` command is listed so it can be reached, and this build does not run it.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

const CATALOG_JSON: &str = include_str!("../../../apps/web/src/palette/commands.json");

/// Whether this build can run the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Live,
    Mock,
}

/// What the command does once it is allowed to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Navigate,
    Palette,
    Hotkeys,
    Dispatch,
    OneWay,
}

/// One action the palette, a hotkey, or a spoken phrase can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub title: String,
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_index: Option<u8>,
    pub phrases: Vec<String>,
    pub one_way_door: bool,
    #[serde(default)]
    pub needs_card: bool,
    pub availability: Availability,
    pub effect: Effect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// The full catalog, in palette order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub commands: Vec<Command>,
}

/// Why a phrase did not name one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    Unknown,
    Ambiguous { ids: Vec<String> },
}

/// Parse and check the committed catalog.
pub fn load() -> Result<Catalog, String> {
    let catalog: Catalog =
        serde_json::from_str(CATALOG_JSON).map_err(|err| format!("command catalog JSON: {err}"))?;
    validate(&catalog)?;
    Ok(catalog)
}

/// The catalog, parsed once.
pub fn catalog() -> &'static Catalog {
    static CELL: OnceLock<Catalog> = OnceLock::new();
    CELL.get_or_init(|| load().expect("command catalog"))
}

/// Collapse whitespace and case so "  Open   Board " matches the catalog.
pub fn normalize_phrase(phrase: &str) -> String {
    phrase
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Map a spoken phrase to the same command the palette lists.
///
/// Matching is exact after [`normalize_phrase`], against the title and `phrases`.
/// This function does not run the command.
pub fn resolve(phrase: &str) -> Result<&'static Command, ResolveError> {
    resolve_in(catalog(), phrase)
}

/// [`resolve`] against a caller-supplied catalog. Tests use this for ambiguity.
pub fn resolve_in<'a>(catalog: &'a Catalog, phrase: &str) -> Result<&'a Command, ResolveError> {
    let needle = normalize_phrase(phrase);
    if needle.is_empty() {
        return Err(ResolveError::Unknown);
    }
    let mut hits: Vec<&Command> = catalog
        .commands
        .iter()
        .filter(|command| {
            normalize_phrase(&command.title) == needle
                || command
                    .phrases
                    .iter()
                    .any(|phrase| normalize_phrase(phrase) == needle)
        })
        .collect();
    hits.sort_by(|left, right| left.id.cmp(&right.id));
    hits.dedup_by(|left, right| left.id == right.id);
    match hits.as_slice() {
        [] => Err(ResolveError::Unknown),
        [one] => Ok(*one),
        many => Err(ResolveError::Ambiguous {
            ids: many.iter().map(|command| command.id.clone()).collect(),
        }),
    }
}

fn validate(catalog: &Catalog) -> Result<(), String> {
    if catalog.commands.is_empty() {
        return Err("command catalog is empty".to_owned());
    }
    let mut claimed: BTreeMap<String, String> = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut modes = BTreeSet::new();
    for command in &catalog.commands {
        if command.id.is_empty() || command.title.trim().is_empty() {
            return Err(format!("command `{}` needs an id and a title", command.id));
        }
        if !ids.insert(command.id.clone()) {
            return Err(format!("duplicate command id {}", command.id));
        }
        claim(&mut claimed, &command.id, &command.title)?;
        for phrase in &command.phrases {
            claim(&mut claimed, &command.id, phrase)?;
        }
        if command.one_way_door != (command.effect == Effect::OneWay) {
            return Err(format!(
                "{} one_way_door must match effect one_way",
                command.id
            ));
        }
        if command.needs_card && command.effect != Effect::OneWay {
            return Err(format!(
                "{} needs_card is only for a one-way door",
                command.id
            ));
        }
        match command.effect {
            Effect::Navigate => match command.href.as_deref() {
                Some(href) if href.starts_with('/') => {}
                _ => return Err(format!("{} needs an href that starts with /", command.id)),
            },
            _ => {
                if command.href.is_some() {
                    return Err(format!("{} should not declare an href", command.id));
                }
            }
        }
        if let Some(index) = command.mode_index {
            if !(1..=8).contains(&index) {
                return Err(format!(
                    "{} mode_index {index} is outside 1..=8",
                    command.id
                ));
            }
            if !modes.insert(index) {
                return Err(format!("mode {index} is declared twice"));
            }
            let expected = format!("Mod+{index}");
            if command.shortcut.as_deref() != Some(expected.as_str()) {
                return Err(format!("{} shortcut must be {expected}", command.id));
            }
            if command.effect != Effect::Navigate {
                return Err(format!("{index} is a mode, so its effect is navigate"));
            }
        }
    }
    if modes != (1..=8).collect::<BTreeSet<_>>() {
        return Err(format!("modes must be exactly 1..=8, got {modes:?}"));
    }
    Ok(())
}

fn claim(claimed: &mut BTreeMap<String, String>, id: &str, text: &str) -> Result<(), String> {
    let normalized = normalize_phrase(text);
    if normalized.is_empty() {
        return Err(format!("{id} has an empty phrase"));
    }
    if let Some(owner) = claimed.get(&normalized) {
        if owner != id {
            return Err(format!("`{normalized}` belongs to both {owner} and {id}"));
        }
        return Ok(());
    }
    claimed.insert(normalized, id.to_owned());
    Ok(())
}
