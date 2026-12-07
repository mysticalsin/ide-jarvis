//! `jarvisd` — localhost Jarvis daemon.
//!
//! Binds `127.0.0.1:7341` unless `--port` is set. `GET /v1/health` returns
//! the crate version. `GET /healthz` is the readiness probe: 200 when the
//! event log, enterprise directory, and memory stub are readable, otherwise
//! 503. The event log lives under `--data-dir` (falling back to
//! `JARVIS_DATA_DIR`, or a per-process temp directory when unset). If the port
//! is already taken, the process exits 2 and prints `port <port> in use`.
//! `JARVIS_RATE_LIMIT` and `JARVIS_RATE_LIMIT_WINDOW_SECS` set the HTTP
//! quota. A value that is not an integer greater than or equal to 1 exits 2.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::ExitCode;

use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("{}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}

struct Failure {
    code: u8,
    message: String,
}

async fn run() -> Result<(), Failure> {
    let args =
        parse_args(std::env::args().skip(1)).map_err(|message| Failure { code: 2, message })?;
    let rate_limit =
        jarvisd::RateLimitPolicy::from_env().map_err(|message| Failure { code: 2, message })?;
    let data_dir = args
        .data_dir
        .or_else(data_dir_from_env)
        .unwrap_or_else(default_data_dir);
    jarvisd::init(data_dir.clone()).map_err(|message| Failure { code: 1, message })?;
    jarvisd::install_crash_note_hook(data_dir.clone());
    let addr = jarvisd::listen_addr(args.port);
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) if err.kind() == ErrorKind::AddrInUse => {
            let port = addr.port();
            return Err(Failure {
                code: 2,
                message: format!("port {port} in use"),
            });
        }
        Err(err) => {
            return Err(Failure {
                code: 1,
                message: format!("failed to bind {addr}: {err}"),
            });
        }
    };

    jarvisd::spawn_t4(data_dir);
    axum::serve(listener, jarvisd::router_with_rate_limit(rate_limit))
        .await
        .map_err(|err| Failure {
            code: 1,
            message: format!("server error: {err}"),
        })
}

struct Args {
    port: Option<u16>,
    data_dir: Option<PathBuf>,
}

/// `None` means the default port. `--port <n>` and `--port=<n>` override it.
/// `--data-dir <path>` selects the event log directory.
fn parse_args<I, S>(args: I) -> Result<Args, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut port: Option<u16> = None;
    let mut data_dir: Option<PathBuf> = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if arg == "--port" {
            let Some(value) = args.next() else {
                return Err("missing value for --port".to_owned());
            };
            port = Some(parse_port_value(value.as_ref())?);
        } else if let Some(value) = arg.strip_prefix("--port=") {
            port = Some(parse_port_value(value)?);
        } else if arg == "--data-dir" {
            let Some(value) = args.next() else {
                return Err("missing value for --data-dir".to_owned());
            };
            data_dir = Some(parse_data_dir(value.as_ref())?);
        } else if let Some(value) = arg.strip_prefix("--data-dir=") {
            data_dir = Some(parse_data_dir(value)?);
        } else {
            return Err(format!("unknown argument: {arg}"));
        }
    }
    Ok(Args { port, data_dir })
}

fn parse_data_dir(value: &str) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err("missing value for --data-dir".to_owned());
    }
    Ok(PathBuf::from(value))
}

fn data_dir_from_env() -> Option<PathBuf> {
    std::env::var("JARVIS_DATA_DIR")
        .ok()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn default_data_dir() -> PathBuf {
    std::env::temp_dir().join(format!("jarvisd-{}", std::process::id()))
}

fn parse_port_value(value: &str) -> Result<u16, String> {
    let port: u16 = value
        .parse()
        .map_err(|_| format!("invalid port: {value}"))?;
    if port == 0 {
        return Err("invalid port: 0".to_owned());
    }
    Ok(port)
}
