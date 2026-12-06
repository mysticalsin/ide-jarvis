//! Build the Linux desktop package: a `.deb` and an AppDir.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("linux desktop packaging runs on linux");
        return ExitCode::from(2);
    }
    #[cfg(target_os = "linux")]
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("jarvis-linux-pack: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(target_os = "linux")]
fn run() -> Result<String, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help") {
        return Err(usage());
    }
    let desktop_bin = PathBuf::from(flag(&args, "--desktop-bin")?);
    let daemon_bin = PathBuf::from(flag(&args, "--daemon-bin")?);
    let icon_32 = PathBuf::from(flag(&args, "--icon-32")?);
    let icon_128 = PathBuf::from(flag(&args, "--icon-128")?);
    let out_dir = PathBuf::from(flag(&args, "--out-dir")?);
    let version = flag(&args, "--version")?;
    let arch = flag(&args, "--arch")?;
    let inputs = jarvis_package::PackageInputs {
        version,
        arch,
        desktop_bin: &desktop_bin,
        daemon_bin: &daemon_bin,
        icon_32: &icon_32,
        icon_128: &icon_128,
        out_dir: &out_dir,
    };
    let staged = jarvis_package::stage(&inputs)?;
    jarvis_package::build_deb(&staged)?;
    Ok(format!(
        "deb: {}\nappdir: {}",
        staged.deb_path.display(),
        staged.appdir.display()
    ))
}

#[cfg(target_os = "linux")]
fn flag<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    let known = [
        "--desktop-bin",
        "--daemon-bin",
        "--icon-32",
        "--icon-128",
        "--version",
        "--arch",
        "--out-dir",
    ];
    let mut index = 0;
    while index < args.len() {
        if !known.contains(&args[index].as_str()) {
            return Err(format!("unknown argument {}", args[index]));
        }
        if args.get(index + 1).is_none() {
            return Err(format!("missing value for {}", args[index]));
        }
        index += 2;
    }
    let mut found = None;
    let mut index = 0;
    while index < args.len() {
        if args[index] == name {
            let value = args
                .get(index + 1)
                .ok_or_else(|| format!("missing value for {name}"))?;
            if value.starts_with("--") {
                return Err(format!("missing value for {name}"));
            }
            if found.is_some() {
                return Err(format!("duplicate {name}"));
            }
            found = Some(value.as_str());
        }
        index += 2;
    }
    found.ok_or_else(|| format!("missing {name}"))
}

#[cfg(target_os = "linux")]
fn usage() -> String {
    "usage: jarvis-linux-pack --desktop-bin PATH --daemon-bin PATH --icon-32 PATH --icon-128 PATH --version MAJOR.MINOR.PATCH --arch amd64|arm64 --out-dir DIR".into()
}
