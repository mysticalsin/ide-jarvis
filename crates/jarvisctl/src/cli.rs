//! Command line for `jarvisctl`.
//!
//! Help and version go to stdout and exit 0. A command line that does not
//! name a real command, log, or flag goes to stderr and exits 2. Reading and
//! parsing the log are not decided here.

/// Top-level usage line printed under usage errors.
pub const USAGE_TOP: &str = "usage: jarvisctl <command> [options]";

/// Usage line for `board`.
///
/// The prefix through `[--json]` is the line `board` help has always printed.
/// Snapshot flags extend it.
pub const USAGE_BOARD: &str = "usage: jarvisctl board <events.jsonl> [--now <ms>] [--json] [--snapshot] [--project <id>] [--out <file>]";

/// Usage line for `replay`.
pub const USAGE_REPLAY: &str = "usage: jarvisctl replay <events.jsonl> [--now <ms>] [--json]";

/// What the process was asked to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    /// Print help for this topic.
    Help(HelpTopic),
    /// Print `CARGO_PKG_VERSION`.
    Version,
    /// Replay a log.
    Run(Run),
}

/// Which help page to print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    /// Commands, exit codes, and where to go next.
    Overview,
    /// `board` arguments.
    Board,
    /// `replay` arguments.
    Replay,
    /// `version` arguments.
    Version,
}

/// A parsed `board` or `replay` invocation.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    /// Which projection to print.
    pub action: Action,
    /// Path of the JSONL event log. Existence is checked when the file is opened.
    pub log_path: String,
    /// Clock for time-in-lane and ETA. `None` means the latest `ts_ms` in the log.
    pub now_ms: Option<i64>,
    /// Pretty-print JSON instead of the text projection.
    pub json: bool,
    /// Pretty-print the stable snapshot JSON. `board` only. Mutually exclusive with `json`.
    pub snapshot: bool,
    /// Project id written on a snapshot. `None` uses the first event's project id.
    pub project_id: Option<String>,
    /// Write the snapshot bytes to this path as well as stdout. Requires `snapshot`.
    pub out_path: Option<String>,
}

/// The two projections of one log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Lane board only.
    Board,
    /// One line per event, then the lane board.
    Replay,
}

/// Parse `std::env::args()` without the program name.
pub fn parse<I, S>(args: I) -> Result<Invocation, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    if args.is_empty() {
        return Ok(Invocation::Help(HelpTopic::Overview));
    }
    match args[0].as_str() {
        "help" | "--help" | "-h" => parse_help(&args[1..]),
        "version" | "--version" | "-V" => parse_version(&args[1..]),
        "board" => parse_run(Action::Board, &args[1..]),
        "replay" => parse_run(Action::Replay, &args[1..]),
        other => Err(usage_error(
            &format!("unknown command: {other}"),
            &format!("{USAGE_TOP}\nrun `jarvisctl help` for commands"),
        )),
    }
}

/// Help page. The string ends with a newline.
pub fn help_text(topic: HelpTopic) -> String {
    let body = match topic {
        HelpTopic::Overview => format!(
            "\
jarvisctl — replay an event log and print the board

Usage:
  {USAGE_TOP}
  jarvisctl help [command]

Commands:
  board      Print the 12-lane board projected from an event log
  replay     Print each event as it is applied, then the same board
  help       Show help for a command
  version    Print the crate version

Options:
  -h, --help       Show help
  -V, --version    Print the crate version

Exit codes:
  0  the command printed its result
  1  the event log could not be read or parsed
  2  the command line was not valid

`board` prints the lane projection. `replay` prints one line per event
(accepted lane, or the rejection and the lane the card stayed in) and
then that same board. Both commands read an append-only JSONL log.
"
        ),
        HelpTopic::Board => format!(
            "\
jarvisctl board — print the lane projection of an event log

Usage:
  {USAGE_BOARD}

Arguments:
  <events.jsonl>  Append-only log, one event envelope per line

Options:
  --now <ms>      Clock for time-in-lane and ETA, in milliseconds.
                  Default: the latest ts_ms in the log. `--now=<ms>` is
                  the same flag. The last --now wins. Zero and negative
                  values are valid clocks.
  --json          Pretty-print the internal board as JSON
  --snapshot      Pretty-print the stable snapshot JSON
                  (`jarvis.board.snapshot/v1`). Not with --json.
  --project <id>  Project id on the snapshot. Default: the first event.
  --out <file>    Also write the snapshot bytes to this file. Requires
                  --snapshot. The file matches stdout.
  -h, --help      Show this help

Exit codes:
  0  the board was printed
  1  the log could not be read or parsed
  2  the command line was not valid

Flags may come before or after the log path. `--` ends flags so a path
that starts with '-' is a file. A parse error names the file line.
"
        ),
        HelpTopic::Replay => format!(
            "\
jarvisctl replay — print each event, then the lane board

Usage:
  {USAGE_REPLAY}

Arguments:
  <events.jsonl>  Append-only log, one event envelope per line

Options:
  --now <ms>      Clock for the board section. Same rules as `board`.
  --json          Pretty-print steps and the board as JSON
  -h, --help      Show this help

Exit codes:
  0  the replay was printed
  1  the log could not be read or parsed
  2  the command line was not valid

Each text line is `id seq ts card kind accepted lane <lane>` or
`id seq ts card kind rejected <reason> lane <lane>`. A rejection for
an unknown card has no lane. The board under the trace matches `board`
for the same log and the same --now.
"
        ),
        HelpTopic::Version => "\
jarvisctl version — print the crate version

Usage:
  jarvisctl version
  jarvisctl --version
  jarvisctl -V

Prints the jarvisctl crate version and exits 0.
"
        .to_owned(),
    };
    if body.ends_with('\n') {
        body
    } else {
        format!("{body}\n")
    }
}

fn parse_help(rest: &[String]) -> Result<Invocation, String> {
    if rest.is_empty() {
        return Ok(Invocation::Help(HelpTopic::Overview));
    }
    if rest.len() > 1 {
        return Err(usage_error(
            &format!("unexpected argument: {}", rest[1]),
            "usage: jarvisctl help [command]",
        ));
    }
    let topic = match rest[0].as_str() {
        "board" => HelpTopic::Board,
        "replay" => HelpTopic::Replay,
        "version" => HelpTopic::Version,
        "help" => HelpTopic::Overview,
        other => {
            return Err(usage_error(
                &format!("unknown command: {other}"),
                "usage: jarvisctl help [board|replay|version]",
            ));
        }
    };
    Ok(Invocation::Help(topic))
}

fn parse_version(rest: &[String]) -> Result<Invocation, String> {
    if rest.is_empty() {
        Ok(Invocation::Version)
    } else {
        Err(usage_error(
            &format!("unexpected argument: {}", rest[0]),
            "usage: jarvisctl version",
        ))
    }
}

fn parse_run(action: Action, args: &[String]) -> Result<Invocation, String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        let topic = match action {
            Action::Board => HelpTopic::Board,
            Action::Replay => HelpTopic::Replay,
        };
        return Ok(Invocation::Help(topic));
    }

    let usage = match action {
        Action::Board => USAGE_BOARD,
        Action::Replay => USAGE_REPLAY,
    };
    let mut log_path: Option<String> = None;
    let mut now_ms: Option<i64> = None;
    let mut json = false;
    let mut snapshot = false;
    let mut project_id: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut ended = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if !ended && arg == "--" {
            ended = true;
            continue;
        }
        if !ended && arg == "--json" {
            json = true;
            continue;
        }
        if !ended && arg == "--snapshot" {
            if action != Action::Board {
                return Err(usage_error(&format!("unknown argument: {arg}"), usage));
            }
            snapshot = true;
            continue;
        }
        if !ended && (arg == "--now" || arg.starts_with("--now=")) {
            let value = flag_value("--now", arg, &mut iter, usage)?;
            match value.parse::<i64>() {
                Ok(ms) => now_ms = Some(ms),
                Err(_) => {
                    return Err(usage_error(
                        &format!("invalid --now: {value} (expected integer milliseconds)"),
                        usage,
                    ));
                }
            }
            continue;
        }
        if !ended && (arg == "--project" || arg.starts_with("--project=")) {
            if action != Action::Board {
                return Err(usage_error(&format!("unknown argument: {arg}"), usage));
            }
            project_id = Some(flag_value("--project", arg, &mut iter, usage)?);
            continue;
        }
        if !ended && (arg == "--out" || arg.starts_with("--out=")) {
            if action != Action::Board {
                return Err(usage_error(&format!("unknown argument: {arg}"), usage));
            }
            out_path = Some(flag_value("--out", arg, &mut iter, usage)?);
            continue;
        }
        if !ended && arg.starts_with('-') {
            return Err(usage_error(&format!("unknown argument: {arg}"), usage));
        }
        if log_path.is_some() {
            return Err(usage_error(&format!("unexpected argument: {arg}"), usage));
        }
        log_path = Some(arg.clone());
    }
    if json && snapshot {
        return Err(usage_error("pass only one of --json or --snapshot", usage));
    }
    if out_path.is_some() && !snapshot {
        return Err(usage_error("--out writes a --snapshot file", usage));
    }

    let Some(log_path) = log_path else {
        let name = match action {
            Action::Board => "board",
            Action::Replay => "replay",
        };
        return Err(usage_error(
            &format!("jarvisctl {name}: missing <events.jsonl>"),
            usage,
        ));
    };
    Ok(Invocation::Run(Run {
        action,
        log_path,
        now_ms,
        json,
        snapshot,
        project_id,
        out_path,
    }))
}

fn flag_value<'a, I>(name: &str, arg: &str, iter: &mut I, usage: &str) -> Result<String, String>
where
    I: Iterator<Item = &'a String>,
{
    let inline = format!("{name}=");
    if let Some(value) = arg.strip_prefix(&inline) {
        if value.is_empty() {
            return Err(usage_error(&format!("missing value for {name}"), usage));
        }
        return Ok(value.to_owned());
    }
    match iter.next() {
        Some(next) if !next.is_empty() => Ok(next.clone()),
        _ => Err(usage_error(&format!("missing value for {name}"), usage)),
    }
}

fn usage_error(problem: &str, usage: &str) -> String {
    format!("{problem}\n{usage}")
}
