//! `jarvisd` — localhost Jarvis daemon.
//!
//! Binds `127.0.0.1:7341` unless `--port` is set. `GET /v1/health` returns
//! the crate version. If the port is already taken, the process exits 2 and
//! prints `port <port> in use`.

use std::io::ErrorKind;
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
    let port =
        parse_port(std::env::args().skip(1)).map_err(|message| Failure { code: 2, message })?;
    let addr = jarvisd::listen_addr(port);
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

    axum::serve(listener, jarvisd::router())
        .await
        .map_err(|err| Failure {
            code: 1,
            message: format!("server error: {err}"),
        })
}

/// `None` means the default port. `--port <n>` and `--port=<n>` override it.
fn parse_port<I, S>(args: I) -> Result<Option<u16>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut chosen: Option<u16> = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if arg == "--port" {
            let Some(value) = args.next() else {
                return Err("missing value for --port".to_owned());
            };
            chosen = Some(parse_port_value(value.as_ref())?);
        } else if let Some(value) = arg.strip_prefix("--port=") {
            chosen = Some(parse_port_value(value)?);
        } else {
            return Err(format!("unknown argument: {arg}"));
        }
    }
    Ok(chosen)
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
