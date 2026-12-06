//! Honest sync of `docs/pack/prd.json` story status.
//!
//! A story is marked passing only when an evidence directory holds both:
//! - `verdict.txt` with an exact pass line, a named verifier, two different
//!   model families, and a commit sha
//! - `gate.txt` with `GATE_EXIT: 0` and at least one other line of output
//!
//! The command never synthesizes that pass line. Missing evidence leaves
//! `passes` as it is and is reported as unverified. `VERDICT: FAIL` records
//! a block. US-011, US-014, and US-023 are skipped unless the caller passes
//! a different skip list. Mock and stand-in evidence is labelled `MOCK` and
//! is not a pass.

use std::cmp::Reverse;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Stories the Stage 1 loop must not flip while Claude Code and Codex are absent.
pub const DEFAULT_SKIP: &[&str] = &["US-011", "US-014", "US-023"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncOptions<'a> {
    pub skip: &'a [String],
    pub require_known_commit: bool,
    pub repo_root: Option<&'a Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    Skip,
    Unverified,
    Proven,
    Fail,
    NotPass,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoryReport {
    pub id: String,
    pub disposition: Disposition,
    pub prd_passes_before: bool,
    pub prd_passes_after: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncOutcome {
    pub prd_text: String,
    pub reports: Vec<StoryReport>,
    pub would_change: bool,
}

#[derive(Clone, Debug)]
pub struct Cli {
    pub prd: PathBuf,
    pub evidence: PathBuf,
    pub apply: bool,
    pub skip: Vec<String>,
    pub report: Option<PathBuf>,
    pub require_known_commit: bool,
    pub repo_root: Option<PathBuf>,
}

#[derive(Debug)]
pub enum RunError {
    Usage(String),
    Io(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Usage(msg) | RunError::Io(msg) => f.write_str(msg),
        }
    }
}

struct Update {
    passes: bool,
    notes: String,
}

struct Planned {
    report: StoryReport,
    update: Option<Update>,
}

struct ParsedVerdict {
    story: Option<String>,
    verifier: String,
    verifier_family: String,
    builder_family: String,
    commit: String,
    saw_pass: bool,
    fail_reason: Option<String>,
    mock: bool,
}

pub fn default_skip() -> Vec<String> {
    DEFAULT_SKIP.iter().map(|id| (*id).to_string()).collect()
}

pub fn usage() -> &'static str {
    "\
usage: jarvisctl prd-sync [--prd <file>] [--evidence <dir>] [--apply] [--skip <id,id,...>] [--report <file>]

Reads verdict.txt and gate.txt under the evidence dir. Dry-run unless --apply.
Default --prd is docs/pack/prd.json. Default --evidence is docs/evidence/prd-sync.
Default skip is US-011,US-014,US-023. Pass --skip with an empty value to skip none.
There is no flag that marks a story passing."
}

/// Parse `prd-sync` arguments. The slice is everything after the subcommand.
pub fn parse_args(args: &[String]) -> Result<Cli, RunError> {
    for arg in args {
        let name = arg.split('=').next().unwrap_or(arg.as_str());
        if is_force_flag(name) {
            return Err(RunError::Usage(
                "cannot force a pass: this command never invents one".into(),
            ));
        }
    }

    let mut prd = PathBuf::from("docs/pack/prd.json");
    let mut evidence = PathBuf::from("docs/evidence/prd-sync");
    let mut apply = false;
    let mut skip = default_skip();
    let mut report = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--apply" => apply = true,
            "--prd" | "--evidence" | "--skip" | "--report" => {
                let value = args.get(i + 1).ok_or_else(|| {
                    RunError::Usage(format!("missing value for {arg}\n{}", usage()))
                })?;
                match arg {
                    "--prd" => prd = PathBuf::from(value),
                    "--evidence" => evidence = PathBuf::from(value),
                    "--report" => report = Some(PathBuf::from(value)),
                    "--skip" => {
                        skip = parse_skip(value);
                    }
                    _ => unreachable!(),
                }
                i += 1;
            }
            other if other.starts_with("--skip=") => {
                skip = parse_skip(other.trim_start_matches("--skip="));
            }
            other if other.starts_with('-') => {
                return Err(RunError::Usage(format!(
                    "unknown argument {other}\n{}",
                    usage()
                )));
            }
            other => {
                return Err(RunError::Usage(format!(
                    "unexpected argument {other}\n{}",
                    usage()
                )));
            }
        }
        i += 1;
    }
    Ok(Cli {
        prd,
        evidence,
        apply,
        skip,
        report,
        require_known_commit: true,
        repo_root: None,
    })
}

pub fn run_from_args(args: &[String]) -> Result<u8, RunError> {
    let cli = parse_args(args)?;
    run(&cli)
}

pub fn run(cli: &Cli) -> Result<u8, RunError> {
    let prd_text = fs::read_to_string(&cli.prd)
        .map_err(|err| RunError::Io(format!("cannot read {}: {err}", cli.prd.display())))?;
    let repo = if cli.require_known_commit {
        cli.repo_root
            .clone()
            .or_else(|| find_repo(&cli.prd))
            .or_else(|| std::env::current_dir().ok().and_then(|dir| find_repo(&dir)))
    } else {
        None
    };
    let opts = SyncOptions {
        skip: &cli.skip,
        require_known_commit: cli.require_known_commit,
        repo_root: repo.as_deref(),
    };
    let outcome = sync_text(&prd_text, &cli.evidence, &opts).map_err(RunError::Io)?;
    let report = format_report(&outcome, cli.apply);
    if contains_exact_pass_line(&report) {
        return Err(RunError::Io(
            "refusing to print an invented pass verdict".into(),
        ));
    }
    println!("{report}");
    if let Some(path) = &cli.report {
        fs::write(path, format!("{report}\n"))
            .map_err(|err| RunError::Io(format!("cannot write {}: {err}", path.display())))?;
    }
    if cli.apply && outcome.would_change {
        fs::write(&cli.prd, &outcome.prd_text)
            .map_err(|err| RunError::Io(format!("cannot write {}: {err}", cli.prd.display())))?;
    } else if outcome.would_change {
        eprintln!("dry-run: prd.json not written");
    }
    Ok(0)
}

pub fn sync_text(
    prd_text: &str,
    evidence_dir: &Path,
    opts: &SyncOptions<'_>,
) -> Result<SyncOutcome, String> {
    let value: serde_json::Value =
        serde_json::from_str(prd_text).map_err(|err| format!("prd.json: {err}"))?;
    let stories = value
        .get("userStories")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "prd.json has no userStories array".to_string())?;
    let spans = story_spans(prd_text)?;
    if spans.len() != stories.len() {
        return Err("story scan did not match userStories".into());
    }

    let mut reports = Vec::new();
    let mut patches: Vec<(usize, usize, String)> = Vec::new();
    for (story, span) in stories.iter().zip(spans.iter()) {
        let id = story
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "story missing id".to_string())?;
        if id != span.0 {
            return Err(format!("story id {id} did not match the file scan"));
        }
        let passes = story
            .get("passes")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| format!("{id} missing boolean passes"))?;
        let notes = story.get("notes").and_then(|v| v.as_str()).unwrap_or("");
        let planned = plan_story(id, passes, notes, evidence_dir, opts)?;
        if contains_exact_pass_line(&planned.report.detail) {
            return Err(format!("{id}: refusing to record an invented pass verdict"));
        }
        if let Some(update) = &planned.update {
            if contains_exact_pass_line(&update.notes) {
                return Err(format!("{id}: refusing to write an invented pass verdict"));
            }
            let object = &prd_text[span.1..span.2];
            let rewritten = rewrite_story(object, update.passes, &update.notes)?;
            patches.push((span.1, span.2, rewritten));
        }
        reports.push(planned.report);
    }

    let mut text = prd_text.to_string();
    patches.sort_by_key(|patch| Reverse(patch.0));
    for (start, end, object) in patches {
        text.replace_range(start..end, &object);
    }
    // A second parse proves the patch is still the same document.
    let _check: serde_json::Value =
        serde_json::from_str(&text).map_err(|err| format!("patched prd.json: {err}"))?;
    Ok(SyncOutcome {
        would_change: text != prd_text,
        prd_text: text,
        reports,
    })
}

pub fn format_report(outcome: &SyncOutcome, applied: bool) -> String {
    let mut proven = 0;
    let mut unverified = 0;
    let mut fail = 0;
    let mut not_pass = 0;
    let mut skip = 0;
    let mut lines = Vec::new();
    for report in &outcome.reports {
        let label = match report.disposition {
            Disposition::Skip => {
                skip += 1;
                "SKIP"
            }
            Disposition::Unverified => {
                unverified += 1;
                "UNVERIFIED"
            }
            Disposition::Proven => {
                proven += 1;
                "PROVEN"
            }
            Disposition::Fail => {
                fail += 1;
                "FAIL"
            }
            Disposition::NotPass => {
                not_pass += 1;
                "NOT_PASS"
            }
        };
        lines.push(format!(
            "{} {label} prd_passes={} -> {} {}",
            report.id, report.prd_passes_before, report.prd_passes_after, report.detail
        ));
    }
    let applied_flag = applied && outcome.would_change;
    lines.push(format!(
        "prd-sync proven={proven} unverified={unverified} fail={fail} not_pass={not_pass} skip={skip} would_change={} applied={applied_flag}",
        outcome.would_change
    ));
    lines.join("\n")
}

fn plan_story(
    id: &str,
    passes: bool,
    notes: &str,
    evidence_dir: &Path,
    opts: &SyncOptions<'_>,
) -> Result<Planned, String> {
    if opts.skip.iter().any(|skip| skip == id) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::Skip,
            "skipped; evidence is not applied",
        ));
    }
    if !safe_story_id(id) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: story id is not a single path segment",
        ));
    }

    let verdict_path = evidence_dir.join(id).join("verdict.txt");
    let gate_path = evidence_dir.join(id).join("gate.txt");
    let verdict_text = read_optional(&verdict_path)?;
    let Some(verdict_text) = verdict_text else {
        return Ok(unchanged(
            id,
            passes,
            Disposition::Unverified,
            "no verdict file; passes left unchanged",
        ));
    };
    let parsed = parse_verdict(&verdict_text);
    if parsed.story.as_deref().is_some_and(|story| story != id) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: story id does not match evidence",
        ));
    }
    if let Some(reason) = parsed.fail_reason {
        return Ok(record_fail(id, passes, notes, &reason));
    }
    if parsed.mock {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "MOCK evidence is not a pass",
        ));
    }
    if !parsed.saw_pass {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: no exact pass verdict",
        ));
    }

    let verifier = sanitize_written(&parsed.verifier);
    let verifier_family = sanitize_written(&parsed.verifier_family);
    let builder_family = sanitize_written(&parsed.builder_family);
    let commit = sanitize_written(&parsed.commit).to_ascii_lowercase();
    if verifier.is_empty() {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: verifier missing",
        ));
    }
    if verifier_family.is_empty() || builder_family.is_empty() {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: model family missing",
        ));
    }
    if verifier_family.eq_ignore_ascii_case(&builder_family) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: same model family",
        ));
    }
    if !valid_commit(&commit) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: commit missing",
        ));
    }
    if opts.require_known_commit && !commit_known(opts.repo_root, &commit) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: commit not in this repo",
        ));
    }

    let gate_text = read_optional(&gate_path)?;
    let Some(gate_text) = gate_text else {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: gate output not stored",
        ));
    };
    if looks_like_mock(&gate_text) {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "MOCK evidence is not a pass",
        ));
    }
    let gate = parse_gate(&gate_text);
    if gate.conflict {
        return Ok(unchanged(
            id,
            passes,
            Disposition::NotPass,
            "not a pass: conflicting gate exit",
        ));
    }
    if gate.exit != Some(0) || !gate.stored_output {
        let detail = match gate.exit {
            Some(code) if code != 0 => format!("not a pass: gate exit {code}"),
            _ => "not a pass: gate output not stored".to_string(),
        };
        return Ok(unchanged(id, passes, Disposition::NotPass, &detail));
    }

    let new_notes = format!(
        "verified by {verifier} ({verifier_family}) at {commit}; evidence {id}/verdict.txt; gate exit 0"
    );
    let update = if passes && notes == new_notes {
        None
    } else {
        Some(Update {
            passes: true,
            notes: new_notes.clone(),
        })
    };
    Ok(Planned {
        report: StoryReport {
            id: id.to_string(),
            disposition: Disposition::Proven,
            prd_passes_before: passes,
            prd_passes_after: true,
            detail: sanitize_written(&format!(
                "verified by {verifier} ({verifier_family}) at {commit}; gate exit 0"
            )),
        },
        update,
    })
}

fn record_fail(id: &str, passes: bool, notes: &str, reason: &str) -> Planned {
    let reason = sanitize_written(reason);
    let new_notes = if reason.is_empty() {
        format!("BLOCKED: verifier recorded a fail. evidence {id}/verdict.txt")
    } else {
        format!("BLOCKED: {reason}. evidence {id}/verdict.txt")
    };
    let update = if !passes && notes == new_notes {
        None
    } else {
        Some(Update {
            passes: false,
            notes: new_notes,
        })
    };
    Planned {
        report: StoryReport {
            id: id.to_string(),
            disposition: Disposition::Fail,
            prd_passes_before: passes,
            prd_passes_after: false,
            detail: if reason.is_empty() {
                "fail recorded".to_string()
            } else {
                format!("fail: {reason}")
            },
        },
        update,
    }
}

fn unchanged(id: &str, passes: bool, disposition: Disposition, detail: &str) -> Planned {
    Planned {
        report: StoryReport {
            id: id.to_string(),
            disposition,
            prd_passes_before: passes,
            prd_passes_after: passes,
            detail: sanitize_written(detail),
        },
        update: None,
    }
}

fn parse_verdict(text: &str) -> ParsedVerdict {
    let pass_line = pass_token();
    let fail_prefix = format!("{}: {}", "VERDICT", "FAIL");
    let mut parsed = ParsedVerdict {
        story: None,
        verifier: String::new(),
        verifier_family: String::new(),
        builder_family: String::new(),
        commit: String::new(),
        saw_pass: false,
        fail_reason: None,
        mock: looks_like_mock(text),
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line == pass_line {
            parsed.saw_pass = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix(&fail_prefix) {
            parsed.fail_reason = Some(rest.trim().to_string());
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim();
            let value = value.trim();
            match key {
                "story" => parsed.story = Some(value.to_string()),
                "verifier" => parsed.verifier = value.to_string(),
                "verifier_family" => parsed.verifier_family = value.to_string(),
                "builder_family" => parsed.builder_family = value.to_string(),
                "commit" => parsed.commit = value.to_string(),
                _ => {}
            }
        }
    }
    parsed
}

struct GateParse {
    exit: Option<i32>,
    stored_output: bool,
    conflict: bool,
}

fn parse_gate(text: &str) -> GateParse {
    let mut exit = None;
    let mut stored_output = false;
    let mut conflict = false;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("GATE_EXIT:") {
            match rest.trim().parse::<i32>() {
                Ok(code) => match exit {
                    Some(prev) if prev != code => conflict = true,
                    Some(_) => {}
                    None => exit = Some(code),
                },
                Err(_) => conflict = true,
            }
        } else if !line.is_empty() {
            stored_output = true;
        }
    }
    GateParse {
        exit,
        stored_output,
        conflict,
    }
}

fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

fn safe_story_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_commit(sha: &str) -> bool {
    (7..=40).contains(&sha.len()) && sha.chars().all(|c| c.is_ascii_hexdigit())
}

fn commit_known(repo: Option<&Path>, sha: &str) -> bool {
    let Some(repo) = repo else {
        return false;
    };
    let spec = format!("{sha}^{{commit}}");
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("cat-file")
        .arg("-e")
        .arg(spec)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn find_repo(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    loop {
        if cur.join(".git").exists() {
            return Some(cur);
        }
        if !cur.pop() {
            return None;
        }
    }
}

fn looks_like_mock(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("mock")
        || lower.contains("stand-in")
        || lower.contains("standin")
        || lower.contains("fake")
        || lower.contains("simulated")
}

fn pass_token() -> String {
    format!("{}: {}", "VERDICT", "PASS")
}

fn contains_exact_pass_line(text: &str) -> bool {
    let token = pass_token();
    text.lines().any(|line| line.trim() == token)
}

fn brand_phrases() -> Vec<String> {
    let upper = "T3";
    let lower = "t3";
    vec![
        format!("{upper} {}", "Code"),
        format!("{upper}'s"),
        format!("{lower}{}", "code"),
        format!("{upper} {}", "logo"),
        format!("{upper} {}", "name"),
        format!("{}/{}", "pingdotgg", format!("{lower}{}", "code")),
    ]
}

fn strip_brand(input: &str) -> String {
    let mut out = input.to_string();
    for phrase in brand_phrases() {
        let needle = phrase.to_ascii_lowercase();
        loop {
            let lower = out.to_ascii_lowercase();
            if let Some(pos) = lower.find(&needle) {
                out.replace_range(pos..pos + phrase.len(), "");
            } else {
                break;
            }
        }
    }
    out
}

fn sanitize_written(input: &str) -> String {
    let mut out = strip_brand(input);
    let banned = pass_token();
    while let Some(pos) = out.find(&banned) {
        out.replace_range(pos..pos + banned.len(), "");
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_force_flag(name: &str) -> bool {
    matches!(
        name,
        "--pass" | "--passes" | "--force" | "--verdict" | "--mark-pass" | "--set-passes"
    ) || name.starts_with("--pass=")
        || name.starts_with("--force=")
        || name.starts_with("--verdict=")
}

fn parse_skip(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

fn story_spans(text: &str) -> Result<Vec<(String, usize, usize)>, String> {
    let bytes = text.as_bytes();
    let key_at = text
        .find("\"userStories\"")
        .ok_or_else(|| "prd.json has no userStories".to_string())?;
    let mut i = key_at + "\"userStories\"".len();
    i = skip_ws(bytes, i);
    if bytes.get(i) != Some(&b':') {
        return Err("userStories is missing a colon".into());
    }
    i += 1;
    i = skip_ws(bytes, i);
    if bytes.get(i) != Some(&b'[') {
        return Err("userStories is not an array".into());
    }
    i += 1;
    let mut spans = Vec::new();
    loop {
        i = skip_ws(bytes, i);
        if bytes.get(i) == Some(&b']') {
            break;
        }
        if bytes.get(i) != Some(&b'{') {
            return Err("expected a story object".into());
        }
        let start = i;
        let end = skip_value(bytes, i)?;
        let id = top_level_string(&text[start..end], "id")?;
        spans.push((id, start, end));
        i = skip_ws(bytes, end);
        if bytes.get(i) == Some(&b',') {
            i += 1;
            continue;
        }
        if bytes.get(i) == Some(&b']') {
            break;
        }
        return Err("expected a comma or the end of userStories".into());
    }
    Ok(spans)
}

fn top_level_string(object: &str, key: &str) -> Result<String, String> {
    let (start, end) = field_value_span(object, key)?;
    let raw = &object[start..end];
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|err| format!("{key}: {err}"))?;
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("{key} is not a string"))
}

fn rewrite_story(object: &str, passes: bool, notes: &str) -> Result<String, String> {
    let passes_span = field_value_span(object, "passes")?;
    let notes_span = field_value_span(object, "notes")?;
    let passes_lit = if passes { "true" } else { "false" };
    let notes_lit = serde_json::to_string(notes).map_err(|err| err.to_string())?;
    let mut reps = [
        (passes_span.0, passes_span.1, passes_lit.to_string()),
        (notes_span.0, notes_span.1, notes_lit),
    ];
    reps.sort_by_key(|rep| Reverse(rep.0));
    let mut obj = object.to_string();
    for (start, end, lit) in reps {
        obj.replace_range(start..end, &lit);
    }
    Ok(obj)
}

fn field_value_span(object: &str, key: &str) -> Result<(usize, usize), String> {
    let bytes = object.as_bytes();
    if bytes.first() != Some(&b'{') {
        return Err("story is not an object".into());
    }
    let mut i = 1;
    loop {
        i = skip_ws(bytes, i);
        if bytes.get(i) == Some(&b'}') {
            return Err(format!("story is missing {key}"));
        }
        if bytes.get(i) != Some(&b'"') {
            return Err("expected a story field".into());
        }
        let key_len = skip_string(&bytes[i..])?;
        let parsed: serde_json::Value = serde_json::from_str(&object[i..i + key_len])
            .map_err(|err| format!("story field: {err}"))?;
        let field = parsed
            .as_str()
            .ok_or_else(|| "story field is not a string".to_string())?;
        i += key_len;
        i = skip_ws(bytes, i);
        if bytes.get(i) != Some(&b':') {
            return Err("expected a colon after a story field".into());
        }
        i += 1;
        let value_start = skip_ws(bytes, i);
        let value_end = skip_value(bytes, value_start)?;
        if field == key {
            return Ok((value_start, value_end));
        }
        i = skip_ws(bytes, value_end);
        if bytes.get(i) == Some(&b',') {
            i += 1;
            continue;
        }
        if bytes.get(i) == Some(&b'}') {
            return Err(format!("story is missing {key}"));
        }
        return Err("expected a comma or the end of a story".into());
    }
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_value(bytes: &[u8], i: usize) -> Result<usize, String> {
    let i = skip_ws(bytes, i);
    if i >= bytes.len() {
        return Err("unexpected end of prd.json".into());
    }
    match bytes[i] {
        b'"' => Ok(i + skip_string(&bytes[i..])?),
        b'{' => skip_container(bytes, i, b'{', b'}'),
        b'[' => skip_container(bytes, i, b'[', b']'),
        b't' => skip_lit(bytes, i, b"true"),
        b'f' => skip_lit(bytes, i, b"false"),
        b'n' => skip_lit(bytes, i, b"null"),
        b'-' | b'0'..=b'9' => skip_number(bytes, i),
        _ => Err(format!("bad json at byte {i}")),
    }
}

fn skip_container(bytes: &[u8], start: usize, open: u8, close: u8) -> Result<usize, String> {
    let mut i = start + 1;
    let mut depth = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => i += skip_string(&bytes[i..])?,
            ch if ch == open => {
                depth += 1;
                i += 1;
            }
            ch if ch == close => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => i += 1,
        }
    }
    Err("unterminated json value".into())
}

fn skip_string(bytes: &[u8]) -> Result<usize, String> {
    if bytes.first() != Some(&b'"') {
        return Err("expected a string".into());
    }
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Ok(i + 1),
            b'\\' => {
                if bytes.get(i + 1) == Some(&b'u') {
                    if i + 5 >= bytes.len() {
                        return Err("bad unicode escape".into());
                    }
                    i += 6;
                } else if i + 1 >= bytes.len() {
                    return Err("bad escape".into());
                } else {
                    i += 2;
                }
            }
            _ => i += 1,
        }
    }
    Err("unterminated string".into())
}

fn skip_lit(bytes: &[u8], i: usize, lit: &[u8]) -> Result<usize, String> {
    if bytes.get(i..i + lit.len()) == Some(lit) {
        Ok(i + lit.len())
    } else {
        Err(format!("bad literal at byte {i}"))
    }
}

fn skip_number(bytes: &[u8], start: usize) -> Result<usize, String> {
    let mut i = start;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    let mut saw_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        saw_digit = true;
        i += 1;
    }
    if !saw_digit {
        return Err("bad number".into());
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let mut frac = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            frac = true;
            i += 1;
        }
        if !frac {
            return Err("bad number".into());
        }
    }
    if bytes.get(i) == Some(&b'e') || bytes.get(i) == Some(&b'E') {
        i += 1;
        if bytes.get(i) == Some(&b'+') || bytes.get(i) == Some(&b'-') {
            i += 1;
        }
        let mut exp = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            exp = true;
            i += 1;
        }
        if !exp {
            return Err("bad number".into());
        }
    }
    Ok(i)
}
