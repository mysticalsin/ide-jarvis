//! MOCK voice channel. It maps text to the palette and to board and control hooks.
//!
//! This is not a live voice session. It does not open a socket, read a
//! microphone, call a provider, or write the event log. Every transcript line
//! is labeled [`MOCK_LABEL`]. One-way doors (merge, deploy, delete) and
//! Needs-you answers are read back and wait for an explicit confirmation.
//! Confirmation records a control-hook request and still does not run it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// On-screen and on-the-wire label for this stub. Not a live session.
pub const MOCK_LABEL: &str = "MOCK";

const STOP: &[&str] = &[
    "allow",
    "and",
    "approve",
    "barge",
    "capture",
    "card",
    "confirm",
    "delete",
    "deny",
    "deploy",
    "drop",
    "for",
    "from",
    "idea",
    "interrupt",
    "mark",
    "merge",
    "needs",
    "new",
    "please",
    "pool",
    "ready",
    "reject",
    "reply",
    "request",
    "spec",
    "stop",
    "talking",
    "that",
    "the",
    "this",
    "what",
    "with",
    "you",
];

/// Cards the board hook exposes. `lane` is the board lane name (`needs_you`, …).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceCard {
    pub id: String,
    pub title: String,
    pub agent_id: Option<String>,
    pub lane: String,
    pub ask: String,
}

/// Read-only board projection. The channel does not move cards.
pub trait BoardHook {
    fn cards(&self) -> &[VoiceCard];
}

/// Cards the caller already projected. `needs_you` is derived from `lane`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoardSnapshot {
    pub cards: Vec<VoiceCard>,
}

impl BoardHook for BoardSnapshot {
    fn cards(&self) -> &[VoiceCard] {
        &self.cards
    }
}

/// How a palette command treats confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Door {
    /// Same command the keyboard palette can issue. This stub still does not run it.
    Palette,
    /// Needs-you answer. Read it back and wait for an explicit yes.
    Confirm,
    /// Merge, deploy, or delete. Read it back and wait for an explicit yes.
    OneWay,
}

/// One command the keyboard palette and the voice channel share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PaletteCommand {
    pub id: &'static str,
    pub title: &'static str,
    pub door: Door,
}

/// Palette ids. Voice maps onto these strings. It does not invent a second vocabulary.
pub const PALETTE: &[PaletteCommand] = &[
    PaletteCommand {
        id: "idea",
        title: "Capture idea",
        door: Door::Palette,
    },
    PaletteCommand {
        id: "spec",
        title: "Approve spec",
        door: Door::Palette,
    },
    PaletteCommand {
        id: "ready",
        title: "Mark ready",
        door: Door::Palette,
    },
    PaletteCommand {
        id: "drop",
        title: "Drop card",
        door: Door::Palette,
    },
    PaletteCommand {
        id: "board.needs_you",
        title: "List needs you",
        door: Door::Palette,
    },
    PaletteCommand {
        id: "board.answer",
        title: "Answer needs you",
        door: Door::Confirm,
    },
    PaletteCommand {
        id: "merge",
        title: "Merge",
        door: Door::OneWay,
    },
    PaletteCommand {
        id: "deploy",
        title: "Deploy",
        door: Door::OneWay,
    },
    PaletteCommand {
        id: "delete",
        title: "Delete",
        door: Door::OneWay,
    },
];

pub fn palette() -> &'static [PaletteCommand] {
    PALETTE
}

pub fn door_of(command_id: &str) -> Option<Door> {
    PALETTE
        .iter()
        .find(|command| command.id == command_id)
        .map(|command| command.door)
}

/// A request the control hook may record. `executed` is never implied here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlRequest {
    pub command_id: String,
    pub card_id: Option<String>,
    pub detail: String,
    pub confirmed: bool,
}

/// What the control hook did with a request. This stub always leaves `executed` false.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlAck {
    pub label: &'static str,
    pub command_id: String,
    pub accepted: bool,
    pub executed: bool,
    pub detail: String,
}

/// Control surface the voice channel calls. Implementations must not be treated as a live run.
pub trait ControlHook {
    fn palette(&self) -> &'static [PaletteCommand] {
        PALETTE
    }

    fn submit(&mut self, request: &ControlRequest) -> ControlAck;
}

/// Records control requests and runs none of them.
#[derive(Debug, Default, Clone)]
pub struct StubControl {
    log: Vec<ControlRequest>,
}

impl StubControl {
    pub fn requests(&self) -> &[ControlRequest] {
        &self.log
    }
}

impl ControlHook for StubControl {
    fn submit(&mut self, request: &ControlRequest) -> ControlAck {
        let needs_yes = matches!(
            door_of(&request.command_id),
            Some(Door::Confirm | Door::OneWay)
        );
        if needs_yes && !request.confirmed {
            return ControlAck {
                label: MOCK_LABEL,
                command_id: request.command_id.clone(),
                accepted: false,
                executed: false,
                detail: format!(
                    "MOCK confirmation required for {}. The board was not changed.",
                    request.command_id
                ),
            };
        }
        self.log.push(request.clone());
        ControlAck {
            label: MOCK_LABEL,
            command_id: request.command_id.clone(),
            accepted: true,
            executed: false,
            detail: format!(
                "MOCK control hook recorded {}. The board was not changed.",
                request.command_id
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptRole {
    User,
    Jarvis,
    Control,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptLine {
    pub label: &'static str,
    pub role: TranscriptRole,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pending {
    pub command_id: String,
    pub card_id: Option<String>,
    pub detail: String,
    pub readback: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HearKind {
    Listed {
        sentences: Vec<String>,
    },
    ConfirmationRequired {
        command_id: String,
        card_id: Option<String>,
        readback: String,
    },
    Recorded {
        command_id: String,
        card_id: Option<String>,
        detail: String,
    },
    Cancelled,
    BargeIn,
    Unmapped {
        detail: String,
    },
    Ambiguous {
        card_ids: Vec<String>,
    },
}

impl HearKind {
    pub fn command_id(&self) -> Option<&str> {
        match self {
            Self::Listed { .. } => Some("board.needs_you"),
            Self::ConfirmationRequired { command_id, .. } | Self::Recorded { command_id, .. } => {
                Some(command_id)
            }
            Self::Cancelled | Self::BargeIn | Self::Unmapped { .. } | Self::Ambiguous { .. } => {
                None
            }
        }
    }

    /// Board hook for a Needs-you list. Control hook for a command record or readback.
    pub fn hook(&self) -> &'static str {
        match self {
            Self::Listed { .. } => "board",
            Self::ConfirmationRequired { .. } | Self::Recorded { .. } => "control",
            Self::Cancelled | Self::BargeIn | Self::Unmapped { .. } | Self::Ambiguous { .. } => {
                "none"
            }
        }
    }
}

/// Outcome of one text turn. `live` and `executed` are constants: this channel has no session and runs nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HearResult {
    pub kind: HearKind,
}

impl HearResult {
    pub const fn label(&self) -> &'static str {
        MOCK_LABEL
    }

    pub const fn live(&self) -> bool {
        false
    }

    pub const fn executed(&self) -> bool {
        false
    }

    fn new(kind: HearKind) -> Self {
        Self { kind }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelStatus {
    pub label: &'static str,
    pub live: bool,
    pub notifications: bool,
    pub playing: bool,
    pub pending: Option<Pending>,
    pub transcript: Vec<TranscriptLine>,
}

/// In-memory MOCK channel. `C` is the control hook. [`VoiceChannel::open`] uses [`StubControl`].
#[derive(Debug, Clone)]
pub struct VoiceChannel<C> {
    control: C,
    transcript: Vec<TranscriptLine>,
    pending: Option<Pending>,
    playing: bool,
    notifications: bool,
    announced: BTreeSet<String>,
}

impl VoiceChannel<StubControl> {
    /// A channel that records control requests and executes none of them.
    pub fn open() -> Self {
        Self::with_control(StubControl::default())
    }
}

impl<C: ControlHook> VoiceChannel<C> {
    pub fn with_control(control: C) -> Self {
        Self {
            control,
            transcript: Vec::new(),
            pending: None,
            playing: false,
            notifications: true,
            announced: BTreeSet::new(),
        }
    }

    pub fn control(&self) -> &C {
        &self.control
    }

    pub fn set_notifications(&mut self, on: bool) {
        self.notifications = on;
    }

    pub fn status(&self) -> ChannelStatus {
        ChannelStatus {
            label: MOCK_LABEL,
            live: false,
            notifications: self.notifications,
            playing: self.playing,
            pending: self.pending.clone(),
            transcript: self.transcript.clone(),
        }
    }

    /// FR-14.3: one sentence per Needs-you card that this scope has not announced yet.
    ///
    /// Notifications off yields an empty list. The sentence names the card, the agent, and the ask.
    pub fn announce(&mut self, scope: &str, board: &impl BoardHook) -> Vec<String> {
        if !self.notifications {
            return Vec::new();
        }
        let mut spoken = Vec::new();
        for card in needs_you(board) {
            let key = format!("{scope}\n{}\n{}", card.id, card.ask);
            if !self.announced.insert(key) {
                continue;
            }
            let sentence = needs_you_sentence(card);
            self.say(TranscriptRole::Jarvis, sentence.clone());
            spoken.push(sentence);
        }
        spoken
    }

    /// Map one utterance onto the palette. Does not write events and does not execute the command.
    pub fn hear(&mut self, text: &str, board: &impl BoardHook) -> HearResult {
        let utterance = normalize(text);
        self.say(TranscriptRole::User, text.trim().to_owned());
        if utterance.is_empty() {
            let detail = "MOCK empty utterance. The board was not changed.".to_owned();
            self.say(TranscriptRole::Jarvis, detail.clone());
            return HearResult::new(HearKind::Unmapped { detail });
        }
        if utterance.chars().count() > 2_000 {
            let detail = "MOCK utterance is too long. The board was not changed.".to_owned();
            self.say(TranscriptRole::Jarvis, detail.clone());
            return HearResult::new(HearKind::Unmapped { detail });
        }
        if is_barge_in(&utterance) {
            let detail = "MOCK barge-in. Playback stopped. No audio session was open.".to_owned();
            self.say(TranscriptRole::Jarvis, detail);
            self.playing = false;
            return HearResult::new(HearKind::BargeIn);
        }
        if is_confirm(&utterance) {
            return self.confirm();
        }
        if is_cancel(&utterance) {
            return self.cancel();
        }
        if is_list(&utterance) {
            return self.list_needs_you(board);
        }
        let Some(intent) = parse_command(&utterance) else {
            let detail =
                "MOCK that did not match a palette command. The board was not changed.".to_owned();
            self.say(TranscriptRole::Jarvis, detail.clone());
            return HearResult::new(HearKind::Unmapped { detail });
        };
        self.apply_command(intent, board)
    }

    fn list_needs_you(&mut self, board: &impl BoardHook) -> HearResult {
        let sentences: Vec<String> = needs_you(board).map(needs_you_sentence).collect();
        let sentences = if sentences.is_empty() {
            vec!["Nothing needs you.".to_owned()]
        } else {
            sentences
        };
        for sentence in &sentences {
            self.say(TranscriptRole::Jarvis, sentence.clone());
        }
        HearResult::new(HearKind::Listed { sentences })
    }

    fn confirm(&mut self) -> HearResult {
        let Some(pending) = self.pending.take() else {
            let detail =
                "MOCK nothing is waiting for confirmation. The board was not changed.".to_owned();
            self.say(TranscriptRole::Jarvis, detail.clone());
            return HearResult::new(HearKind::Unmapped { detail });
        };
        let request = ControlRequest {
            command_id: pending.command_id.clone(),
            card_id: pending.card_id.clone(),
            detail: pending.detail.clone(),
            confirmed: true,
        };
        let ack = self.control.submit(&request);
        if !ack.accepted || ack.executed {
            self.pending = Some(pending);
            let detail = format!(
                "MOCK control hook did not record {}. The board was not changed.",
                request.command_id
            );
            self.say(TranscriptRole::Jarvis, detail.clone());
            return HearResult::new(HearKind::Unmapped { detail });
        }
        let detail = format!(
            "MOCK control hook recorded {}. The board was not changed.",
            request.command_id
        );
        self.say(TranscriptRole::Control, detail.clone());
        HearResult::new(HearKind::Recorded {
            command_id: request.command_id,
            card_id: request.card_id,
            detail,
        })
    }

    fn cancel(&mut self) -> HearResult {
        if self.pending.take().is_none() {
            let detail = "MOCK nothing is waiting to cancel. The board was not changed.".to_owned();
            self.say(TranscriptRole::Jarvis, detail.clone());
            return HearResult::new(HearKind::Unmapped { detail });
        }
        let detail = "MOCK confirmation cancelled. The board was not changed.".to_owned();
        self.say(TranscriptRole::Jarvis, detail);
        HearResult::new(HearKind::Cancelled)
    }

    fn apply_command(&mut self, intent: CommandIntent, board: &impl BoardHook) -> HearResult {
        if intent.command_id == "idea" {
            let title = intent.remainder.trim();
            if title.is_empty() {
                let detail = "MOCK idea needs a title. The board was not changed.".to_owned();
                self.say(TranscriptRole::Jarvis, detail.clone());
                return HearResult::new(HearKind::Unmapped { detail });
            }
            return self.record_palette("idea", None, title);
        }

        let pool: Vec<VoiceCard> = if intent.command_id == "board.answer" {
            needs_you(board).cloned().collect()
        } else {
            board.cards().to_vec()
        };
        if intent.command_id == "board.answer" {
            if let Some(card) = id_only(&intent.full, board.cards()) {
                if card.lane != "needs_you" {
                    let detail = format!(
                        "MOCK {} is not in Needs you. The board was not changed.",
                        card.id
                    );
                    self.say(TranscriptRole::Jarvis, detail.clone());
                    return HearResult::new(HearKind::Unmapped { detail });
                }
            }
        }
        match pick_card(&intent.full, &intent.remainder, &pool) {
            CardPick::None => {
                let detail = "MOCK no card matched. The board was not changed.".to_owned();
                self.say(TranscriptRole::Jarvis, detail.clone());
                HearResult::new(HearKind::Unmapped { detail })
            }
            CardPick::Many(card_ids) => {
                let detail = format!(
                    "MOCK more than one card matched: {}. The board was not changed.",
                    card_ids.join(", ")
                );
                self.say(TranscriptRole::Jarvis, detail);
                HearResult::new(HearKind::Ambiguous { card_ids })
            }
            CardPick::One(card) => self.stage(intent, &card),
        }
    }

    fn stage(&mut self, intent: CommandIntent, card: &VoiceCard) -> HearResult {
        let door = door_of(intent.command_id).unwrap_or(Door::Palette);
        let card_id = Some(card.id.clone());
        match door {
            Door::Palette => self.record_palette(intent.command_id, card_id, &card.title),
            Door::Confirm | Door::OneWay => {
                let readback = readback(intent.command_id, &intent.decision, card);
                self.pending = Some(Pending {
                    command_id: intent.command_id.to_owned(),
                    card_id: card_id.clone(),
                    detail: intent.decision,
                    readback: readback.clone(),
                });
                self.say(TranscriptRole::Jarvis, readback.clone());
                HearResult::new(HearKind::ConfirmationRequired {
                    command_id: intent.command_id.to_owned(),
                    card_id,
                    readback,
                })
            }
        }
    }

    fn record_palette(
        &mut self,
        command_id: &str,
        card_id: Option<String>,
        detail: &str,
    ) -> HearResult {
        let request = ControlRequest {
            command_id: command_id.to_owned(),
            card_id: card_id.clone(),
            detail: detail.to_owned(),
            confirmed: true,
        };
        let ack = self.control.submit(&request);
        if !ack.accepted || ack.executed {
            let spoken = format!(
                "MOCK control hook did not record {command_id}. The board was not changed."
            );
            self.say(TranscriptRole::Jarvis, spoken.clone());
            return HearResult::new(HearKind::Unmapped { detail: spoken });
        }
        let spoken = format!("MOCK control hook recorded {command_id}. The board was not changed.");
        self.say(TranscriptRole::Control, spoken.clone());
        HearResult::new(HearKind::Recorded {
            command_id: command_id.to_owned(),
            card_id,
            detail: spoken,
        })
    }

    fn say(&mut self, role: TranscriptRole, text: String) {
        if role != TranscriptRole::User {
            self.playing = true;
        }
        self.transcript.push(TranscriptLine {
            label: MOCK_LABEL,
            role,
            text,
        });
    }
}

/// One sentence: which card, which agent, and what it is asking.
pub fn needs_you_sentence(card: &VoiceCard) -> String {
    let agent = card
        .agent_id
        .as_deref()
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .unwrap_or("no agent");
    let ask = if card.ask.trim().is_empty() {
        "nothing named"
    } else {
        card.ask.trim()
    };
    format!(
        "Card {}, agent {agent}, is asking: {ask}.",
        card.title.trim()
    )
}

fn needs_you(board: &impl BoardHook) -> impl Iterator<Item = &VoiceCard> {
    board.cards().iter().filter(|card| card.lane == "needs_you")
}

struct CommandIntent<'a> {
    command_id: &'a str,
    decision: String,
    remainder: String,
    full: String,
}

/// Longer prefixes come first so `approve spec` is not read as `approve`.
const COMMAND_PREFIXES: &[(&str, &str, &str)] = &[
    ("approve spec", "spec", "spec"),
    ("spec", "spec", "spec"),
    ("capture idea", "idea", "idea"),
    ("new idea", "idea", "idea"),
    ("idea", "idea", "idea"),
    ("drop", "drop", "drop"),
    ("merge", "merge", "merge"),
    ("deploy", "deploy", "deploy"),
    ("delete", "delete", "delete"),
    ("approve", "board.answer", "approve"),
    ("allow", "board.answer", "approve"),
    ("deny", "board.answer", "deny"),
    ("reject", "board.answer", "deny"),
    ("reply", "board.answer", "reply"),
    ("ready", "ready", "ready"),
];

fn parse_command(utterance: &str) -> Option<CommandIntent<'_>> {
    if utterance.starts_with("mark ") && utterance.ends_with(" ready") {
        let middle = utterance
            .trim_start_matches("mark ")
            .trim_end_matches(" ready")
            .trim()
            .to_owned();
        return Some(command_intent(utterance, "ready", "ready", middle));
    }
    let (command_id, decision, remainder) =
        COMMAND_PREFIXES
            .iter()
            .find_map(|(prefix, command_id, decision)| {
                strip_prefix(utterance, prefix).map(|rest| (*command_id, *decision, rest))
            })?;
    Some(command_intent(utterance, command_id, decision, remainder))
}

fn command_intent<'a>(
    utterance: &'a str,
    command_id: &'a str,
    decision: &str,
    remainder: String,
) -> CommandIntent<'a> {
    CommandIntent {
        command_id,
        decision: decision.to_owned(),
        remainder,
        full: utterance.to_owned(),
    }
}

fn strip_prefix(utterance: &str, prefix: &str) -> Option<String> {
    if utterance == prefix {
        return Some(String::new());
    }
    utterance
        .strip_prefix(&format!("{prefix} "))
        .map(|rest| rest.trim().to_owned())
}

fn readback(command_id: &str, decision: &str, card: &VoiceCard) -> String {
    let ask = if card.ask.trim().is_empty() {
        "the request"
    } else {
        card.ask.trim()
    };
    match (command_id, decision) {
        ("board.answer", "deny") => {
            format!("Deny {ask} on {} ({})?", card.title, card.id)
        }
        ("board.answer", "reply") => format!("Reply to {} ({})?", card.title, card.id),
        ("board.answer", _) => format!("Approve {ask} on {} ({})?", card.title, card.id),
        ("merge", _) => format!("Merge {} ({})?", card.title, card.id),
        ("deploy", _) => format!("Deploy {} ({})?", card.title, card.id),
        ("delete", _) => format!("Delete {} ({})?", card.title, card.id),
        _ => format!("{command_id} {} ({})?", card.title, card.id),
    }
}

enum CardPick {
    None,
    One(VoiceCard),
    Many(Vec<String>),
}

fn pick_card(full: &str, remainder: &str, cards: &[VoiceCard]) -> CardPick {
    match id_hits(full, cards) {
        CardPick::None => token_hits(remainder, cards),
        other => other,
    }
}

fn id_only(full: &str, cards: &[VoiceCard]) -> Option<VoiceCard> {
    match id_hits(full, cards) {
        CardPick::One(card) => Some(card),
        _ => None,
    }
}

fn id_hits(utterance: &str, cards: &[VoiceCard]) -> CardPick {
    let mut hits: Vec<(usize, VoiceCard)> = cards
        .iter()
        .filter_map(|card| {
            let key = normalize(&card.id);
            if key.is_empty() || !contains_phrase(utterance, &key) {
                return None;
            }
            Some((key.len(), card.clone()))
        })
        .collect();
    if hits.is_empty() {
        return CardPick::None;
    }
    let best = hits.iter().map(|(len, _)| *len).max().unwrap_or(0);
    hits.retain(|(len, _)| *len == best);
    unique_hits(hits)
}

fn token_hits(remainder: &str, cards: &[VoiceCard]) -> CardPick {
    let tokens = content_tokens(remainder);
    if tokens.is_empty() {
        return CardPick::None;
    }
    let mut hits: Vec<(usize, VoiceCard)> = cards
        .iter()
        .filter_map(|card| {
            let hay = normalize(&format!("{} {}", card.title, card.ask));
            let score = tokens
                .iter()
                .filter(|token| contains_phrase(&hay, token))
                .count();
            if score == 0 {
                None
            } else {
                Some((score, card.clone()))
            }
        })
        .collect();
    if hits.is_empty() {
        return CardPick::None;
    }
    let best = hits.iter().map(|(score, _)| *score).max().unwrap_or(0);
    hits.retain(|(score, _)| *score == best);
    unique_hits(hits)
}

fn unique_hits(mut hits: Vec<(usize, VoiceCard)>) -> CardPick {
    let mut seen = BTreeSet::new();
    hits.retain(|(_, card)| seen.insert(card.id.clone()));
    match hits.len() {
        0 => CardPick::None,
        1 => CardPick::One(hits.remove(0).1),
        _ => CardPick::Many(hits.into_iter().map(|(_, card)| card.id).collect()),
    }
}

fn content_tokens(text: &str) -> Vec<String> {
    text.split(' ')
        .filter(|token| token.len() >= 4 && !STOP.contains(token))
        .map(str::to_owned)
        .collect()
}

fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let hay: Vec<&str> = haystack
        .split(' ')
        .filter(|part| !part.is_empty())
        .collect();
    let needle: Vec<&str> = needle.split(' ').filter(|part| !part.is_empty()).collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len())
        .any(|window| window == needle.as_slice())
}

fn is_list(utterance: &str) -> bool {
    const PHRASES: &[&str] = &[
        "what needs me",
        "what needs you",
        "whats waiting",
        "what is waiting",
        "who needs me",
    ];
    PHRASES
        .iter()
        .any(|phrase| utterance == *phrase || utterance.starts_with(&format!("{phrase} ")))
}

fn is_barge_in(utterance: &str) -> bool {
    const PHRASES: &[&str] = &["stop talking", "barge in", "interrupt"];
    PHRASES
        .iter()
        .any(|phrase| utterance == *phrase || utterance.starts_with(&format!("{phrase} ")))
        || utterance == "stop"
}

fn is_confirm(utterance: &str) -> bool {
    matches!(utterance, "yes" | "confirm" | "do it" | "yes confirm")
}

fn is_cancel(utterance: &str) -> bool {
    matches!(utterance, "no" | "cancel" | "nope")
}

fn normalize(text: &str) -> String {
    let mut raw = String::new();
    for ch in text.chars() {
        if ch == '\'' || ch == '\u{2019}' {
            continue;
        } else if ch.is_ascii_alphanumeric() {
            raw.push(ch.to_ascii_lowercase());
        } else {
            raw.push(' ');
        }
    }
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed == "jarvis" {
        String::new()
    } else if let Some(rest) = collapsed.strip_prefix("jarvis ") {
        rest.to_owned()
    } else {
        collapsed
    }
}
