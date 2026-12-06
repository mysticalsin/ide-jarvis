//! Mac packaging contract. These tests do not build a .app.
//!
//! `scripts/package-mac.sh` is the packaging path. On non-macOS it must fail
//! clearly and write nothing. The toolchain list lives in
//! `docs/desktop/PACKAGE_MAC.md`.

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// CI-friendly check: package-mac fails clearly when not on macOS and does not invent a binary.
#[test]
fn package_mac_fails_clearly_when_not_on_macos_rather_than_inventing_a_binary() {
    if cfg!(target_os = "macos") {
        // The refusal is the non-mac contract. On macOS, scripts/package-mac.sh builds or writes a MOCK stub.
        return;
    }
    let root = repo_root();
    let output = Command::new("bash")
        .arg(root.join("scripts/package-mac.sh"))
        .current_dir(&root)
        .output()
        .expect("run package-mac.sh");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "expected exit 2, stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("refusing"),
        "refusal must say refusing:\n{stderr}"
    );
    assert!(
        stderr.contains("macOS"),
        "refusal must name macOS:\n{stderr}"
    );
    assert!(
        stderr.contains("does not produce a binary"),
        "refusal must say it does not produce a binary:\n{stderr}"
    );
    assert!(
        !root.join("dist/macos/Jarvis.app").exists(),
        "non-mac run invented Jarvis.app"
    );
    assert!(
        !root.join("dist/macos/MOCK-Jarvis.app").exists(),
        "non-mac run wrote a MOCK stub"
    );
}

/// docs/desktop/PACKAGE_MAC.md names Xcode, the Rust target, pnpm, and tauri-cli.
#[test]
fn package_mac_docs_list_xcode_command_line_tools_rust_target_pnpm_and_tauri_cli() {
    let doc = std::fs::read_to_string(repo_root().join("docs/desktop/PACKAGE_MAC.md"))
        .expect("read PACKAGE_MAC.md");
    for needle in [
        "Xcode",
        "Command Line Tools",
        "aarch64-apple-darwin",
        "pnpm@10.33.4",
        "tauri-cli 2.13.0",
        "MOCK",
        "jarvisd",
        "apps/web",
        "does not produce a binary",
    ] {
        assert!(doc.contains(needle), "PACKAGE_MAC.md missing {needle}");
    }
}

/// scripts/check-package-mac.sh stays green when the non-mac refusal holds.
#[test]
fn package_mac_check_script_passes_for_the_non_mac_path() {
    let root = repo_root();
    let output = Command::new("bash")
        .arg(root.join("scripts/check-package-mac.sh"))
        .current_dir(&root)
        .output()
        .expect("run check-package-mac.sh");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "check-package-mac.sh failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    if !cfg!(target_os = "macos") {
        assert!(
            stdout.contains("no binary"),
            "check script must report that no binary was produced:\n{stdout}"
        );
    }
}
