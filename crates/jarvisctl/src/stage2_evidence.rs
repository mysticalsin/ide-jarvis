//! Stage 2 evidence pack.
//!
//! A run directory records the stage gate. FAIL and NOT_RUN are complete
//! records. PASS is accepted only when each criterion cites stored output
//! with exit 0 and an event log the board replays to that criterion.
//! This module never writes a verdict.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jarvis_board::{Board, Lane, LaneVisit};
use jarvis_events::{parse_jsonl, Envelope, EventKind};
use serde::Deserialize;

const README_PHRASES: &[&str] = &[
    "FAIL is a complete record",
    "A missing run is not a pass",
    "NOT_RUN means the criterion was not part of this run.",
    "exit: 0",
];

const FULL_TEMPLATE_ID: &str = "full_template";
const FULL_TEMPLATE: &str = "One ticket runs the Software factory 12-stage template end to end";
const QA_RETURN_ID: &str = "qa_failure_returns_to_build";
const QA_RETURN: &str = "A QA failure returns work to the build stage";

const FORWARD: [Lane; 10] = [
    Lane::Ideas,
    Lane::Specced,
    Lane::Ready,
    Lane::Working,
    Lane::Review,
    Lane::Qa,
    Lane::ReadyToMerge,
    Lane::Merged,
    Lane::Shipped,
    Lane::Learned,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum Verdict {
    #[serde(rename = "PASS")]
    Pass,
    #[serde(rename = "FAIL")]
    Fail,
    #[serde(rename = "NOT_RUN")]
    NotRun,
}

impl Verdict {
    fn as_str(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::NotRun => "NOT_RUN",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema_version: u64,
    run_id: String,
    recorded_on: String,
    base_commit: String,
    branch: String,
    verdict: Verdict,
    reason: String,
    what_works: String,
    what_does_not: String,
    what_was_not_checked: String,
    owner_decisions: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CriteriaFile {
    criteria: Vec<Criterion>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Criterion {
    id: String,
    statement: String,
    status: Verdict,
    reason: String,
    artifact: Option<String>,
}

pub struct RunRecord {
    pub id: String,
    pub verdict: String,
}

pub struct PackReport {
    pub runs: Vec<RunRecord>,
    pub errors: Vec<String>,
}

impl PackReport {
    pub fn is_well_formed(&self) -> bool {
        self.errors.is_empty() && !self.runs.is_empty()
    }

    pub fn render(&self) -> String {
        let mut lines = Vec::new();
        for run in &self.runs {
            lines.push(format!("run {} verdict={}", run.id, run.verdict));
        }
        lines.extend(self.errors.iter().cloned());
        if self.is_well_formed() {
            lines.push("stage-2 evidence pack is well-formed".to_string());
            lines.push("recorded verdicts were left as written".to_string());
        } else {
            lines.push("stage-2 evidence pack is not well-formed".to_string());
        }
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}

struct RunFailure {
    id: String,
    verdict: Option<String>,
    errors: Vec<String>,
}

pub fn run(args: &[String]) -> ExitCode {
    match execute(args) {
        Ok(report) => {
            println!("{}", report.render());
            if report.is_well_formed() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

pub fn execute(args: &[String]) -> Result<PackReport, String> {
    if args.get(2).map(String::as_str) != Some("stage2") {
        return Err("usage: jarvisctl evidence stage2 [--root <path>]".to_string());
    }
    let root = parse_root(args)?;
    Ok(check_pack(&root))
}

fn parse_root(args: &[String]) -> Result<PathBuf, String> {
    let mut root: Option<PathBuf> = None;
    let mut index = 3;
    while index < args.len() {
        if args[index] == "--root" {
            let Some(value) = args.get(index + 1) else {
                return Err("usage: jarvisctl evidence stage2 [--root <path>]".to_string());
            };
            if root.is_some() {
                return Err("--root given twice".to_string());
            }
            root = Some(PathBuf::from(value));
            index += 2;
            continue;
        }
        return Err(format!("unknown argument {}", args[index]));
    }
    if let Some(path) = root {
        return Ok(path);
    }
    default_root()
}

fn default_root() -> Result<PathBuf, String> {
    let mut dir = std::env::current_dir().map_err(|err| err.to_string())?;
    loop {
        let candidate = dir.join("docs/evidence/stage-2");
        if candidate.is_dir() {
            return Ok(candidate);
        }
        if !dir.pop() {
            break;
        }
    }
    Err("docs/evidence/stage-2 not found from the current directory; pass --root".to_string())
}

pub fn check_pack(root: &Path) -> PackReport {
    let mut report = PackReport {
        runs: Vec::new(),
        errors: Vec::new(),
    };
    check_contract(root, &mut report.errors);
    scan_loose_pass_claims(root, &mut report.errors);
    let runs_dir = root.join("runs");
    if !runs_dir.is_dir() {
        report.errors.push("runs directory is missing".to_string());
        return report;
    }
    let mut dirs = Vec::new();
    let read = match fs::read_dir(&runs_dir) {
        Ok(read) => read,
        Err(err) => {
            report
                .errors
                .push(format!("cannot read {}: {err}", runs_dir.display()));
            return report;
        }
    };
    for entry in read {
        let Ok(entry) = entry else {
            report.errors.push("cannot read a runs entry".to_string());
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            report
                .errors
                .push("a run directory name is not utf-8".to_string());
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            report
                .errors
                .push(format!("{} is not a run directory", path.display()));
            continue;
        }
        dirs.push(path);
    }
    dirs.sort();
    if dirs.is_empty() {
        report.errors.push("runs directory has no run".to_string());
    }
    for dir in dirs {
        match check_run(&dir) {
            Ok(record) => report.runs.push(record),
            Err(failure) => {
                if let Some(verdict) = failure.verdict {
                    report.runs.push(RunRecord {
                        id: failure.id.clone(),
                        verdict,
                    });
                }
                for error in failure.errors {
                    report.errors.push(format!("run {}: {error}", failure.id));
                }
            }
        }
    }
    report
}

fn check_contract(root: &Path, errors: &mut Vec<String>) {
    let path = root.join("README.md");
    let Ok(text) = fs::read_to_string(&path) else {
        errors.push("README.md is missing".to_string());
        return;
    };
    for phrase in README_PHRASES {
        if !text.contains(phrase) {
            errors.push(format!(
                "README.md is missing the contract phrase: {phrase}"
            ));
        }
    }
}

fn scan_loose_pass_claims(root: &Path, errors: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(root) else {
        return;
    };
    for entry in read.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == "runs" || name == "README.md" || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            errors.push(format!("cannot read {}", path.display()));
            continue;
        };
        if text.contains("\"verdict\": \"PASS\"") || text.contains("verdict=PASS") {
            errors.push(format!(
                "{} claims PASS outside a run directory",
                path.display()
            ));
        }
    }
}

fn check_run(dir: &Path) -> Result<RunRecord, RunFailure> {
    let id = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let mut errors = Vec::new();
    if !valid_run_id(&id) {
        errors.push(format!(
            "run id {id} must match [a-z0-9][a-z0-9._-]* and be at most 64 characters"
        ));
    }
    let manifest = match read_json::<Manifest>(&dir.join("manifest.json")) {
        Ok(manifest) => manifest,
        Err(message) => {
            errors.push(message);
            return Err(RunFailure {
                id,
                verdict: None,
                errors,
            });
        }
    };
    let verdict = manifest.verdict.as_str().to_string();
    if manifest.schema_version != 1 {
        errors.push(format!(
            "schema_version is {}, want 1",
            manifest.schema_version
        ));
    }
    if manifest.run_id != id {
        errors.push(format!(
            "run_id {} does not match directory {id}",
            manifest.run_id
        ));
    }
    if !valid_date(&manifest.recorded_on) {
        errors.push(format!(
            "recorded_on {} is not YYYY-MM-DD",
            manifest.recorded_on
        ));
    }
    if !valid_commit(&manifest.base_commit) {
        errors.push("base_commit must be 40 lowercase hex characters".to_string());
    }
    if manifest.branch.is_empty() || manifest.branch.chars().any(char::is_whitespace) {
        errors.push("branch is empty or contains whitespace".to_string());
    }
    require_text("reason", &manifest.reason, &mut errors);
    require_text("what_works", &manifest.what_works, &mut errors);
    require_text("what_does_not", &manifest.what_does_not, &mut errors);
    require_text(
        "what_was_not_checked",
        &manifest.what_was_not_checked,
        &mut errors,
    );
    require_text("owner_decisions", &manifest.owner_decisions, &mut errors);

    match fs::read_to_string(dir.join("notes.md")) {
        Ok(notes) => check_notes(&notes, &manifest, &mut errors),
        Err(err) => errors.push(format!("notes.md: {err}")),
    }

    let criteria = match read_json::<CriteriaFile>(&dir.join("criteria.json")) {
        Ok(file) => file.criteria,
        Err(message) => {
            errors.push(message);
            return Err(RunFailure {
                id,
                verdict: Some(verdict),
                errors,
            });
        }
    };
    let full = criteria
        .iter()
        .filter(|item| item.id == FULL_TEMPLATE_ID)
        .count();
    let qa = criteria
        .iter()
        .filter(|item| item.id == QA_RETURN_ID)
        .count();
    if criteria.len() != 2 || full != 1 || qa != 1 {
        errors.push(
            "criteria.json must contain full_template and qa_failure_returns_to_build exactly once"
                .to_string(),
        );
    }
    for item in &criteria {
        check_criterion(dir, item, &mut errors);
    }
    if full == 1 && qa == 1 && criteria.len() == 2 {
        let computed = computed_verdict(&criteria);
        if computed != manifest.verdict {
            errors.push(format!(
                "verdict is {} but the criteria require {}",
                manifest.verdict.as_str(),
                computed.as_str()
            ));
        }
    }

    if errors.is_empty() {
        Ok(RunRecord { id, verdict })
    } else {
        Err(RunFailure {
            id,
            verdict: Some(verdict),
            errors,
        })
    }
}

fn computed_verdict(criteria: &[Criterion]) -> Verdict {
    if criteria.iter().all(|item| item.status == Verdict::Pass) {
        Verdict::Pass
    } else if criteria.iter().all(|item| item.status == Verdict::NotRun) {
        Verdict::NotRun
    } else {
        Verdict::Fail
    }
}

fn check_criterion(dir: &Path, item: &Criterion, errors: &mut Vec<String>) {
    let expected = match item.id.as_str() {
        FULL_TEMPLATE_ID => Some(FULL_TEMPLATE),
        QA_RETURN_ID => Some(QA_RETURN),
        _ => None,
    };
    let Some(expected) = expected else {
        errors.push(format!("unknown criterion {}", item.id));
        return;
    };
    if item.statement != expected {
        errors.push(format!(
            "{} statement does not match the stage gate",
            item.id
        ));
    }
    if item.reason.trim().is_empty() {
        errors.push(format!("{} reason is empty", item.id));
    }
    match item.status {
        Verdict::Pass => match &item.artifact {
            Some(relative) => {
                if let Err(message) = prove_pass(dir, &item.id, relative) {
                    errors.push(format!("{}: {message}", item.id));
                }
            }
            None => errors.push(format!("{} artifact is missing", item.id)),
        },
        Verdict::Fail | Verdict::NotRun => {
            if item.artifact.is_some() {
                errors.push(format!(
                    "{} status {} must not cite an artifact",
                    item.id,
                    item.status.as_str()
                ));
            }
        }
    }
}

fn prove_pass(dir: &Path, criterion: &str, relative: &str) -> Result<(), String> {
    let text = fs::read_to_string(inside(dir, relative)?)
        .map_err(|err| format!("cannot read {relative}: {err}"))?;
    if text.contains("MOCK") {
        return Err("artifact contains MOCK".to_string());
    }
    let exits: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("exit:"))
        .map(str::trim)
        .collect();
    if exits != ["exit: 0"] {
        return Err(format!(
            "artifact must record a single line exit: 0, found {exits:?}"
        ));
    }
    let body_ok = text
        .split_once("\n---\n")
        .is_some_and(|(_, rest)| rest.lines().any(|line| !line.trim().is_empty()));
    if !body_ok {
        return Err("artifact has no stored output after ---".to_string());
    }
    let event_log = field_line(&text, "event_log:")?;
    let card = field_line(&text, "card:")?;
    let (events, board) = load_log(dir, &event_log)?;
    let card_ids: Vec<_> = events
        .iter()
        .filter(|event| event.corr.card_id == card)
        .map(|event| event.id.as_str())
        .collect();
    if card_ids.is_empty() {
        return Err(format!("event log has no events for {card}"));
    }
    if let Some((rejected_id, reason)) = board
        .rejected
        .iter()
        .find(|(rejected_id, _)| card_ids.contains(&rejected_id.as_str()))
    {
        return Err(format!("event log rejected {rejected_id}: {reason:?}"));
    }
    let Some(projected) = board.cards.get(&card) else {
        return Err(format!("replay has no card {card}"));
    };
    match criterion {
        FULL_TEMPLATE_ID => {
            require_exact_line(&text, "lane: Learned")?;
            if projected.lane != Lane::Learned {
                return Err(format!(
                    "replay of {card} did not end in Learned (lane is {})",
                    projected.lane.label()
                ));
            }
            if !visited_in_order(&projected.history, &FORWARD) {
                return Err(format!(
                    "replay of {card} did not visit the template forward path"
                ));
            }
        }
        QA_RETURN_ID => {
            require_exact_line(&text, "event: qa_result")?;
            require_exact_line(&text, "passed: false")?;
            require_exact_line(&text, "lane_after: Working")?;
            let history = &projected.history;
            let returned = projected.lane == Lane::Working
                && history.len() >= 2
                && history[history.len() - 1].lane == Lane::Working
                && history[history.len() - 2].lane == Lane::Qa;
            if !returned {
                return Err(format!(
                    "replay of {card} did not return to Working from QA"
                ));
            }
            let failed = events.iter().any(|event| {
                event.corr.card_id == card
                    && matches!(event.kind, EventKind::QaResult { passed: false, .. })
            });
            if !failed {
                return Err(format!("event log has no failed qa_result for {card}"));
            }
        }
        _ => return Err(format!("unknown criterion {criterion}")),
    }
    Ok(())
}

fn load_log(dir: &Path, relative: &str) -> Result<(Vec<Envelope>, Board), String> {
    let path = inside(dir, relative)?;
    let raw = fs::read_to_string(&path).map_err(|err| format!("cannot read {relative}: {err}"))?;
    if raw.contains("MOCK") {
        return Err(format!("{relative} contains MOCK"));
    }
    let events = parse_jsonl(&raw).map_err(|err| format!("{relative}: {err}"))?;
    if events.is_empty() {
        return Err(format!("{relative} has no events"));
    }
    let mut board = Board::default();
    board.apply_all(&events);
    Ok((events, board))
}

fn visited_in_order(history: &[LaneVisit], want: &[Lane]) -> bool {
    let mut index = 0;
    for visit in history {
        if index < want.len() && visit.lane == want[index] {
            index += 1;
        }
    }
    index == want.len()
}

fn field_line(text: &str, prefix: &str) -> Result<String, String> {
    let mut found = None;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(prefix) else {
            continue;
        };
        let value = rest.trim();
        if value.is_empty() {
            return Err(format!("{prefix} is empty"));
        }
        if found.is_some() {
            return Err(format!("duplicate {prefix}"));
        }
        found = Some(value.to_string());
    }
    found.ok_or_else(|| format!("missing {prefix}"))
}

fn require_exact_line(text: &str, line: &str) -> Result<(), String> {
    if text.lines().any(|candidate| candidate == line) {
        Ok(())
    } else {
        Err(format!("artifact missing {line}"))
    }
}

fn inside(dir: &Path, relative: &str) -> Result<PathBuf, String> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.contains('\\')
        || Path::new(relative).is_absolute()
        || relative
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!(
            "path {relative} must stay inside the run directory"
        ));
    }
    Ok(dir.join(relative))
}

fn check_notes(notes: &str, manifest: &Manifest, errors: &mut Vec<String>) {
    for (heading, text) in [
        ("What works", manifest.what_works.as_str()),
        ("What does not", manifest.what_does_not.as_str()),
        (
            "What was not checked",
            manifest.what_was_not_checked.as_str(),
        ),
        ("Owner decisions", manifest.owner_decisions.as_str()),
    ] {
        match section(notes, heading) {
            Ok(body) if body.contains(text) => {}
            Ok(_) => errors.push(format!(
                "notes.md section {heading} does not contain the manifest text"
            )),
            Err(message) => errors.push(message),
        }
    }
}

fn section<'a>(notes: &'a str, heading: &str) -> Result<&'a str, String> {
    let marker = format!("## {heading}\n");
    let Some(start) = notes.find(&marker) else {
        return Err(format!("notes.md missing heading {heading}"));
    };
    let rest = &notes[start + marker.len()..];
    let body = rest.split("\n## ").next().unwrap_or(rest);
    if body.trim().is_empty() {
        return Err(format!("notes.md section {heading} is empty"));
    }
    Ok(body)
}

fn require_text(field: &str, value: &str, errors: &mut Vec<String>) {
    if value.trim().is_empty() {
        errors.push(format!("{field} is empty"));
    }
}

fn valid_run_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn valid_date(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return false;
    }
    let Ok(year) = parts[0].parse::<u16>() else {
        return false;
    };
    let Ok(month) = parts[1].parse::<u8>() else {
        return false;
    };
    let Ok(day) = parts[2].parse::<u8>() else {
        return false;
    };
    (2024..=2100).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn valid_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let text =
        fs::read_to_string(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    const COMMIT: &str = "b8719ce1c0ef8c0efdfced0261c119681d03d19a";

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn stage2_root() -> PathBuf {
        repo_root().join("docs/evidence/stage-2")
    }

    fn contract() -> String {
        format!(
            "{}\n{}\n{}\nArtifact records {} when the observation succeeded.\n",
            README_PHRASES[0], README_PHRASES[1], README_PHRASES[2], README_PHRASES[3]
        )
    }

    fn temp_pack(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("jarvis-stage2-{name}-{nanos}"));
        fs::create_dir_all(path.join("runs")).unwrap();
        fs::write(path.join("README.md"), contract()).unwrap();
        path
    }

    fn write_run(
        root: &Path,
        id: &str,
        verdict: &str,
        statuses: (&str, &str),
        artifacts: (Option<&str>, Option<&str>),
    ) {
        let dir = root.join("runs").join(id);
        fs::create_dir_all(&dir).unwrap();
        let manifest = json!({
            "schema_version": 1,
            "run_id": id,
            "recorded_on": "2026-12-06",
            "base_commit": COMMIT,
            "branch": "jarvis/stage2-evidence-pack",
            "verdict": verdict,
            "reason": format!("reason for {id}"),
            "what_works": format!("works for {id}"),
            "what_does_not": format!("does not for {id}"),
            "what_was_not_checked": format!("unchecked for {id}"),
            "owner_decisions": format!("decisions for {id}")
        });
        fs::write(
            dir.join("manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let criteria = json!({
            "criteria": [
                {
                    "id": FULL_TEMPLATE_ID,
                    "statement": FULL_TEMPLATE,
                    "status": statuses.0,
                    "reason": format!("full template reason for {id}"),
                    "artifact": artifacts.0
                },
                {
                    "id": QA_RETURN_ID,
                    "statement": QA_RETURN,
                    "status": statuses.1,
                    "reason": format!("qa reason for {id}"),
                    "artifact": artifacts.1
                }
            ]
        });
        fs::write(
            dir.join("criteria.json"),
            serde_json::to_string_pretty(&criteria).unwrap(),
        )
        .unwrap();
        let notes = format!(
            "# {id}\n\n## What works\n\nworks for {id}\n\n## What does not\n\ndoes not for {id}\n\n## What was not checked\n\nunchecked for {id}\n\n## Owner decisions\n\ndecisions for {id}\n"
        );
        fs::write(dir.join("notes.md"), notes).unwrap();
    }

    fn event(seq: u64, card: &str, kind: serde_json::Value) -> String {
        json!({
            "id": format!("e{seq}"),
            "seq": seq,
            "ts_ms": seq * 1000,
            "org_id": "amaris",
            "project_id": "jarvis",
            "card_id": card,
            "kind": kind
        })
        .to_string()
    }

    fn through_review(card: &str, reviewer: &str) -> Vec<String> {
        vec![
            event(1, card, json!({"type": "idea_captured", "title": card})),
            event(
                2,
                card,
                json!({"type": "spec_approved", "spec_ref": format!("specs/{card}.md"), "size": "m"}),
            ),
            event(3, card, json!({"type": "task_ready"})),
            event(
                4,
                card,
                json!({
                    "type": "agent_started",
                    "family": "anthropic",
                    "workspace": {"kind": "worktree", "path": format!("/tmp/{card}")},
                    "branch": format!("jarvis/{card}")
                }),
            ),
            event(5, card, json!({"type": "agent_finished"})),
            event(
                6,
                card,
                json!({
                    "type": "review_verdict",
                    "family": reviewer,
                    "passed": true,
                    "head_sha": "abc123"
                }),
            ),
        ]
    }

    fn happy_log() -> String {
        let mut lines = through_review("ticket", "open_ai");
        lines.push(event(
            7,
            "ticket",
            json!({"type": "qa_result", "passed": true, "evidence": "qa/ticket"}),
        ));
        lines.push(event(
            8,
            "ticket",
            json!({"type": "ci_result", "passed": true}),
        ));
        lines.push(event(
            9,
            "ticket",
            json!({"type": "merge_approved", "by": "tony"}),
        ));
        lines.push(event(
            10,
            "ticket",
            json!({"type": "merged", "sha": "def456"}),
        ));
        lines.push(event(
            11,
            "ticket",
            json!({"type": "deployed", "env": "prod"}),
        ));
        lines.push(event(
            12,
            "ticket",
            json!({"type": "lesson_captured", "lesson_id": "L-1"}),
        ));
        lines.join("\n") + "\n"
    }

    fn qa_fail_log() -> String {
        let mut lines = through_review("qa-ticket", "open_ai");
        lines.push(event(
            7,
            "qa-ticket",
            json!({"type": "qa_result", "passed": false, "evidence": "qa/fail"}),
        ));
        lines.join("\n") + "\n"
    }

    fn replay(log: &str) -> Board {
        let events = parse_jsonl(log).expect("fixture log");
        let mut board = Board::default();
        board.apply_all(&events);
        board
    }

    fn full_artifact(log_name: &str, card: &str) -> String {
        format!(
            "command: replay event log\nrecorded_on: 2026-12-06\nevent_log: {log_name}\ncard: {card}\nlane: Learned\nexit: 0\n---\nreplay stored the forward path\n"
        )
    }

    fn qa_artifact(log_name: &str, card: &str) -> String {
        format!(
            "command: replay qa failure\nrecorded_on: 2026-12-06\nevent_log: {log_name}\ncard: {card}\nevent: qa_result\npassed: false\nlane_after: Working\nexit: 0\n---\nreplay stored the return to Working\n"
        )
    }

    /// Honest FAIL is a complete Stage 2 evidence record.
    #[test]
    fn honest_fail_is_a_complete_stage2_evidence_record() {
        let root = temp_pack("honest-fail");
        write_run(
            &root,
            "2026-12-06-unrun",
            "FAIL",
            ("FAIL", "FAIL"),
            (None, None),
        );
        let report = check_pack(&root);
        assert!(report.is_well_formed(), "{}", report.render());
        let rendered = report.render();
        assert!(rendered.contains("verdict=FAIL"));
        assert!(!rendered.contains("verdict=PASS"), "{rendered}");
        let _ = fs::remove_dir_all(root);
    }

    /// NOT_RUN is a complete record when every criterion was skipped.
    #[test]
    fn not_run_is_a_complete_record_when_every_criterion_was_skipped() {
        let root = temp_pack("not-run");
        write_run(
            &root,
            "2026-12-06-skipped",
            "NOT_RUN",
            ("NOT_RUN", "NOT_RUN"),
            (None, None),
        );
        let report = check_pack(&root);
        assert!(report.is_well_formed(), "{}", report.render());
        assert!(report.render().contains("verdict=NOT_RUN"));
        let _ = fs::remove_dir_all(root);
    }

    /// The checker does not upgrade a FAIL record to PASS.
    #[test]
    fn the_checker_does_not_upgrade_a_fail_record_to_pass() {
        let root = temp_pack("no-upgrade");
        write_run(
            &root,
            "2026-12-06-stay",
            "FAIL",
            ("FAIL", "FAIL"),
            (None, None),
        );
        let manifest_path = root.join("runs/2026-12-06-stay/manifest.json");
        let before = fs::read(&manifest_path).unwrap();
        let report = check_pack(&root);
        let after = fs::read(&manifest_path).unwrap();
        assert_eq!(before, after);
        assert!(report.is_well_formed(), "{}", report.render());
        assert!(!report.render().contains("verdict=PASS"));
        let value: serde_json::Value = serde_json::from_slice(&after).unwrap();
        assert_eq!(value["verdict"], "FAIL");
        let _ = fs::remove_dir_all(root);
    }

    /// A PASS verdict without an exit 0 artifact is rejected.
    #[test]
    fn a_pass_verdict_without_an_exit_0_artifact_is_rejected() {
        let root = temp_pack("missing-artifact");
        write_run(
            &root,
            "2026-12-06-claim",
            "PASS",
            ("PASS", "PASS"),
            (None, None),
        );
        let report = check_pack(&root);
        assert!(!report.is_well_formed(), "{}", report.render());
        let rendered = report.render();
        assert!(rendered.contains("artifact is missing"), "{rendered}");
        assert!(rendered.contains("not well-formed"), "{rendered}");
        let _ = fs::remove_dir_all(root);
    }

    /// full_template PASS requires a replayed event log that ends Learned.
    #[test]
    fn full_template_pass_requires_a_replayed_event_log_that_ends_learned() {
        let log = happy_log();
        let board = replay(&log);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        assert_eq!(board.cards.get("ticket").expect("card").lane, Lane::Learned);

        let short: String = log.lines().take(11).collect::<Vec<_>>().join("\n") + "\n";
        let short_board = replay(&short);
        assert_ne!(
            short_board.cards.get("ticket").expect("card").lane,
            Lane::Learned
        );

        let root = temp_pack("short-template");
        write_run(
            &root,
            "2026-12-06-short",
            "PASS",
            ("PASS", "PASS"),
            (Some("full.txt"), Some("qa.txt")),
        );
        let dir = root.join("runs/2026-12-06-short");
        fs::write(dir.join("events.jsonl"), short).unwrap();
        fs::write(dir.join("qa-events.jsonl"), qa_fail_log()).unwrap();
        fs::write(
            dir.join("full.txt"),
            full_artifact("events.jsonl", "ticket"),
        )
        .unwrap();
        fs::write(
            dir.join("qa.txt"),
            qa_artifact("qa-events.jsonl", "qa-ticket"),
        )
        .unwrap();
        let report = check_pack(&root);
        assert!(!report.is_well_formed(), "{}", report.render());
        assert!(
            report.render().contains("did not end in Learned"),
            "{}",
            report.render()
        );
        let _ = fs::remove_dir_all(root);
    }

    /// A same-family review is not a full-template pass, even with exit 0.
    #[test]
    fn full_template_pass_rejects_a_same_family_review_even_with_exit_0() {
        let mut lines = through_review("ticket", "anthropic");
        lines.push(event(
            7,
            "ticket",
            json!({"type": "qa_result", "passed": true, "evidence": "qa/ticket"}),
        ));
        lines.push(event(
            8,
            "ticket",
            json!({"type": "ci_result", "passed": true}),
        ));
        lines.push(event(
            9,
            "ticket",
            json!({"type": "merge_approved", "by": "tony"}),
        ));
        lines.push(event(
            10,
            "ticket",
            json!({"type": "merged", "sha": "def456"}),
        ));
        lines.push(event(
            11,
            "ticket",
            json!({"type": "deployed", "env": "prod"}),
        ));
        lines.push(event(
            12,
            "ticket",
            json!({"type": "lesson_captured", "lesson_id": "L-1"}),
        ));
        let log = lines.join("\n") + "\n";
        let board = replay(&log);
        assert!(
            board
                .rejected
                .iter()
                .any(|(_, reason)| { matches!(reason, jarvis_board::Rejection::SameFamilyReview) }),
            "{:?}",
            board.rejected
        );

        let root = temp_pack("same-family");
        write_run(
            &root,
            "2026-12-06-family",
            "PASS",
            ("PASS", "PASS"),
            (Some("full.txt"), Some("qa.txt")),
        );
        let dir = root.join("runs/2026-12-06-family");
        fs::write(dir.join("events.jsonl"), log).unwrap();
        fs::write(dir.join("qa-events.jsonl"), qa_fail_log()).unwrap();
        fs::write(
            dir.join("full.txt"),
            full_artifact("events.jsonl", "ticket"),
        )
        .unwrap();
        fs::write(
            dir.join("qa.txt"),
            qa_artifact("qa-events.jsonl", "qa-ticket"),
        )
        .unwrap();
        let report = check_pack(&root);
        assert!(!report.is_well_formed(), "{}", report.render());
        assert!(
            report.render().contains("SameFamilyReview"),
            "{}",
            report.render()
        );
        let _ = fs::remove_dir_all(root);
    }

    /// qa_failure_returns_to_build PASS requires a replayed qa_result failure.
    #[test]
    fn qa_failure_returns_to_build_pass_requires_a_replayed_qa_result_failure() {
        let fail_log = qa_fail_log();
        let board = replay(&fail_log);
        assert!(board.rejected.is_empty(), "{:?}", board.rejected);
        let card = board.cards.get("qa-ticket").expect("card");
        assert_eq!(card.lane, Lane::Working);
        assert_eq!(card.history[card.history.len() - 2].lane, Lane::Qa);

        let passed = happy_log();
        let root = temp_pack("qa-pass");
        write_run(
            &root,
            "2026-12-06-qa",
            "PASS",
            ("PASS", "PASS"),
            (Some("full.txt"), Some("qa.txt")),
        );
        let dir = root.join("runs/2026-12-06-qa");
        fs::write(dir.join("events.jsonl"), &passed).unwrap();
        fs::write(dir.join("qa-events.jsonl"), &passed).unwrap();
        fs::write(
            dir.join("full.txt"),
            full_artifact("events.jsonl", "ticket"),
        )
        .unwrap();
        fs::write(dir.join("qa.txt"), qa_artifact("qa-events.jsonl", "ticket")).unwrap();
        let report = check_pack(&root);
        assert!(!report.is_well_formed(), "{}", report.render());
        assert!(
            report
                .render()
                .contains("did not return to Working from QA"),
            "{}",
            report.render()
        );
        let _ = fs::remove_dir_all(root);
    }

    /// A PASS record is accepted only when both criteria replay with exit 0.
    #[test]
    fn a_pass_record_is_accepted_only_when_both_criteria_replay_with_exit_0() {
        let happy = happy_log();
        let failed = qa_fail_log();
        assert_eq!(replay(&happy).cards["ticket"].lane, Lane::Learned);
        assert_eq!(replay(&failed).cards["qa-ticket"].lane, Lane::Working);

        let root = temp_pack("real-pass");
        write_run(
            &root,
            "2026-12-06-measured",
            "PASS",
            ("PASS", "PASS"),
            (Some("full.txt"), Some("qa.txt")),
        );
        let dir = root.join("runs/2026-12-06-measured");
        fs::write(dir.join("events.jsonl"), happy).unwrap();
        fs::write(dir.join("qa-events.jsonl"), failed).unwrap();
        fs::write(
            dir.join("full.txt"),
            full_artifact("events.jsonl", "ticket"),
        )
        .unwrap();
        fs::write(
            dir.join("qa.txt"),
            qa_artifact("qa-events.jsonl", "qa-ticket"),
        )
        .unwrap();
        let report = check_pack(&root);
        assert!(report.is_well_formed(), "{}", report.render());
        assert!(report.render().contains("verdict=PASS"));

        let committed =
            fs::read_to_string(stage2_root().join("runs/2026-12-06-stage2-gate/manifest.json"))
                .unwrap();
        assert!(committed.contains("\"verdict\": \"FAIL\""));
        assert!(!stage2_root()
            .join("runs/2026-12-06-stage2-gate/events.jsonl")
            .exists());
        let _ = fs::remove_dir_all(root);
    }

    /// The committed Stage 2 run records FAIL and leaves US-011, US-014, and US-023 unpassed.
    #[test]
    fn committed_stage2_run_records_fail_and_leaves_us011_us014_and_us023_unpassed() {
        let root = stage2_root();
        let manifest_path = root.join("runs/2026-12-06-stage2-gate/manifest.json");
        let before = fs::read(&manifest_path).unwrap();
        let report = check_pack(&root);
        let after = fs::read(&manifest_path).unwrap();
        assert_eq!(before, after, "checker must not rewrite the committed run");
        assert!(report.is_well_formed(), "{}", report.render());
        let rendered = report.render();
        assert!(
            rendered.contains("run 2026-12-06-stage2-gate verdict=FAIL"),
            "{rendered}"
        );
        assert!(!rendered.contains("verdict=PASS"), "{rendered}");

        let manifest: serde_json::Value = serde_json::from_slice(&before).unwrap();
        assert_eq!(manifest["verdict"], "FAIL");
        assert_eq!(manifest["branch"], "jarvis/stage2-evidence-pack");
        assert_ne!(manifest["branch"], "main");
        assert_eq!(manifest["base_commit"], COMMIT);

        let criteria: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(root.join("runs/2026-12-06-stage2-gate/criteria.json")).unwrap(),
        )
        .unwrap();
        let items = criteria["criteria"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        for item in items {
            assert_eq!(item["status"], "FAIL");
            assert!(item["artifact"].is_null());
        }

        let notes = fs::read_to_string(root.join("runs/2026-12-06-stage2-gate/notes.md")).unwrap();
        for id in ["US-011", "US-014", "US-023"] {
            assert!(notes.contains(id), "{id} missing from notes");
        }
        assert!(notes.contains("pull request 30"));
        assert!(notes.contains("not a pass"));

        let prd: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(repo_root().join("docs/pack/prd.json")).unwrap(),
        )
        .unwrap();
        for story in prd["userStories"].as_array().unwrap() {
            let id = story["id"].as_str().unwrap();
            if id == "US-011" || id == "US-014" || id == "US-023" {
                assert_eq!(story["passes"], false, "{id}");
            }
        }

        let command = [
            "jarvisctl".to_string(),
            "evidence".to_string(),
            "stage2".to_string(),
            "--root".to_string(),
            root.to_string_lossy().into_owned(),
        ];
        let executed = execute(&command).expect("cli");
        assert!(executed.is_well_formed(), "{}", executed.render());
        assert!(execute(&["jarvisctl".into(), "evidence".into()]).is_err());
    }
}
