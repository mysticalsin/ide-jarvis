//! `jarvisctl` replays an append-only event log.
//!
//! `board` prints the 12-lane projection. `replay` prints one line per event
//! and then that same board. `help` and `version` exit 0. Usage mistakes
//! exit 2. A log that cannot be read or parsed exits 1.
//!
//! `evidence stage2` checks the Stage 2 evidence pack. A well-formed pack may
//! record FAIL. The command does not change a verdict.

mod cli;
mod render;
mod stage2_evidence;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("evidence") {
        return stage2_evidence::run(&args);
    }
    let skipped: Vec<String> = args.into_iter().skip(1).collect();
    let library = skipped.first().map(String::as_str) == Some("canvas")
        || skipped
            .iter()
            .any(|arg| arg == "--project" || arg.ends_with(".sqlite"));
    if library {
        return match jarvisctl::run(skipped) {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(jarvisctl::RunError::Usage(text)) => {
                eprint!("{text}");
                ExitCode::from(2)
            }
            Err(jarvisctl::RunError::Failed(err)) => {
                eprintln!("{err}");
                ExitCode::from(1)
            }
        };
    }
    match cli::parse(skipped) {
        Ok(cli::Invocation::Help(topic)) => {
            print!("{}", cli::help_text(topic));
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Version) => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Run(run)) => {
            if let Ok(events) = jarvisctl::load_events(std::path::Path::new(&run.log_path)) {
                let now = run
                    .now_ms
                    .unwrap_or_else(|| events.iter().map(|event| event.ts_ms).max().unwrap_or(0));
                if let Err(err) = jarvisctl::project_events(&events, now, None) {
                    eprintln!("{err}");
                    return ExitCode::from(1);
                }
            }
            match render::run(&run) {
                Ok(output) => {
                    print!("{output}");
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::from(1)
                }
            }
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}
