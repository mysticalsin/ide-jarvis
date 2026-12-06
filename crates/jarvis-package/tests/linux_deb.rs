//! Acceptance tests for the Linux install package.
//! Each test name is one criterion of the packaging path.

#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use jarvis_package::{build_deb, stage, PackageInputs};

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "jarvis-linux-pack-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("scratch");
    dir
}

fn write_exe(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

fn icon(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/desktop/src-tauri/icons")
        .join(name)
}

struct Fixture {
    root: PathBuf,
    desktop: PathBuf,
    daemon: PathBuf,
    out: PathBuf,
    icon_32: PathBuf,
    icon_128: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = scratch();
        let desktop = root.join("jarvis-desktop");
        let daemon = root.join("jarvisd");
        write_exe(&desktop, "#!/bin/sh\necho jarvis-desktop-fixture\n");
        write_exe(&daemon, "#!/bin/sh\necho jarvisd-fixture\n");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        Self {
            root,
            desktop,
            daemon,
            out,
            icon_32: icon("32x32.png"),
            icon_128: icon("128x128.png"),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn inputs<'a>(fixture: &'a Fixture) -> PackageInputs<'a> {
    PackageInputs {
        version: "0.1.0",
        arch: "amd64",
        desktop_bin: &fixture.desktop,
        daemon_bin: &fixture.daemon,
        icon_32: &fixture.icon_32,
        icon_128: &fixture.icon_128,
        out_dir: &fixture.out,
    }
}

fn upstream_editor_markers() -> Vec<String> {
    vec![
        format!("{} {}", "T3", "Code"),
        format!("{}'s", "T3"),
        format!("{}{}", "t3", "code"),
        format!("{} {}", "T3", "logo"),
        format!("{} {}", "T3", "name"),
        format!("{}{}/{}{}", "ping", "dotgg", "t3", "code"),
    ]
}

fn assert_no_upstream_brand(text: &str) {
    for marker in upstream_editor_markers() {
        assert!(
            !text.contains(&marker),
            "packaged text contains upstream editor branding"
        );
    }
    assert!(
        !text.contains("MOCK"),
        "package metadata is not a mock screen"
    );
}

/// The .deb installs the desktop binary, jarvisd, a menu entry, and both icons.
#[test]
fn deb_contains_desktop_binary_daemon_menu_entry_and_icons() {
    let fixture = Fixture::new();
    let staged = stage(&inputs(&fixture)).expect("stage");
    build_deb(&staged).expect("deb");
    let extract = fixture.root.join("extract");
    fs::create_dir_all(&extract).unwrap();
    let status = Command::new("dpkg-deb")
        .args(["-x"])
        .arg(&staged.deb_path)
        .arg(&extract)
        .status()
        .unwrap();
    assert!(status.success());
    let desktop = fs::read(extract.join("usr/lib/jarvis/jarvis-desktop")).unwrap();
    let daemon = fs::read(extract.join("usr/lib/jarvis/jarvisd")).unwrap();
    assert_eq!(desktop, fs::read(&fixture.desktop).unwrap());
    assert_eq!(daemon, fs::read(&fixture.daemon).unwrap());
    assert!(extract
        .join("usr/share/applications/jarvis.desktop")
        .is_file());
    assert_eq!(
        fs::read(extract.join("usr/share/icons/hicolor/32x32/apps/jarvis.png")).unwrap(),
        fs::read(icon("32x32.png")).unwrap()
    );
    assert_eq!(
        fs::read(extract.join("usr/share/icons/hicolor/128x128/apps/jarvis.png")).unwrap(),
        fs::read(icon("128x128.png")).unwrap()
    );
    let listing = Command::new("dpkg-deb")
        .args(["-c"])
        .arg(&staged.deb_path)
        .output()
        .unwrap();
    let listing = String::from_utf8(listing.stdout).unwrap();
    assert!(listing.contains("usr/bin/jarvis"));
    assert!(listing.contains("usr/lib/jarvis/jarvis-desktop"));
    assert!(listing.contains("usr/lib/jarvis/jarvisd"));
}

/// The menu entry is named Jarvis and the control file carries no upstream editor brand.
#[test]
fn menu_entry_names_jarvis_and_carries_no_upstream_editor_brand() {
    let fixture = Fixture::new();
    let staged = stage(&inputs(&fixture)).expect("stage");
    build_deb(&staged).expect("deb");
    let menu = fs::read_to_string(
        staged
            .deb_root
            .join("usr/share/applications/jarvis.desktop"),
    )
    .unwrap();
    assert!(menu.contains("Name=Jarvis\n"));
    assert!(menu.contains("Exec=jarvis\n"));
    assert!(menu.contains("Icon=jarvis\n"));
    assert_no_upstream_brand(&menu);
    let info = Command::new("dpkg-deb")
        .args(["-I", staged.deb_path.to_str().unwrap(), "control"])
        .output()
        .unwrap();
    assert!(
        info.status.success(),
        "{}",
        String::from_utf8_lossy(&info.stderr)
    );
    let control = String::from_utf8(info.stdout).unwrap();
    assert!(control.contains("Package: jarvis\n"));
    assert!(control.contains("Version: 0.1.0\n"));
    assert_no_upstream_brand(&control);
    let app_menu = fs::read_to_string(staged.appdir.join("jarvis.desktop")).unwrap();
    assert!(app_menu.contains("Name=Jarvis\n"));
    assert_no_upstream_brand(&app_menu);
    let app_run = fs::read_to_string(staged.appdir.join("AppRun")).unwrap();
    assert_no_upstream_brand(&app_run);
}

/// After install, the shell's daemon lookup finds jarvisd beside the desktop binary.
#[test]
fn deb_layout_places_daemon_beside_desktop_binary_so_the_shell_can_start_it() {
    let fixture = Fixture::new();
    let staged = stage(&inputs(&fixture)).expect("stage");
    build_deb(&staged).expect("deb");
    let extract = fixture.root.join("extract");
    fs::create_dir_all(&extract).unwrap();
    assert!(Command::new("dpkg-deb")
        .args(["-x"])
        .arg(&staged.deb_path)
        .arg(&extract)
        .status()
        .unwrap()
        .success());
    let link = fs::read_link(extract.join("usr/bin/jarvis")).unwrap();
    assert_eq!(link, PathBuf::from("../lib/jarvis/jarvis-desktop"));
    let exe = fs::canonicalize(extract.join("usr/bin/jarvis")).unwrap();
    let resolved = jarvisd::resolve_daemon_bin(Some(&exe), None);
    let daemon = fs::canonicalize(extract.join("usr/lib/jarvis/jarvisd")).unwrap();
    assert_eq!(fs::canonicalize(&resolved).unwrap(), daemon);
    assert!(resolved.is_file());
}

/// The AppDir AppRun points at the desktop binary and exports the daemon path.
#[test]
fn appdir_apprun_points_at_the_desktop_binary_and_the_daemon() {
    let fixture = Fixture::new();
    let staged = stage(&inputs(&fixture)).expect("stage");
    let app_run = fs::read_to_string(staged.appdir.join("AppRun")).unwrap();
    assert!(app_run.starts_with("#!/bin/sh\n"));
    assert!(app_run.contains("JARVISD_BIN=\"$HERE/usr/bin/jarvisd\""));
    assert!(app_run.contains("exec \"$HERE/usr/bin/jarvis-desktop\""));
    assert_eq!(
        fs::metadata(staged.appdir.join("AppRun"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111,
        0o111
    );
    assert_eq!(
        fs::read(staged.appdir.join("usr/bin/jarvis-desktop")).unwrap(),
        fs::read(&fixture.desktop).unwrap()
    );
    assert_eq!(
        fs::read(staged.appdir.join("usr/bin/jarvisd")).unwrap(),
        fs::read(&fixture.daemon).unwrap()
    );
    let menu = fs::read_to_string(staged.appdir.join("jarvis.desktop")).unwrap();
    assert!(menu.contains("Exec=jarvis-desktop\n"));
    assert!(menu.contains("Icon=jarvis\n"));
}

/// A missing desktop binary does not produce a package.
#[test]
fn missing_desktop_binary_does_not_produce_a_package() {
    let fixture = Fixture::new();
    let mut spec = inputs(&fixture);
    let missing = fixture.root.join("no-such-desktop");
    spec.desktop_bin = &missing;
    let err = stage(&spec).expect_err("must refuse");
    assert!(err.starts_with("desktop binary missing:"), "{err}");
    assert!(fs::read_dir(&fixture.out).unwrap().next().is_none());
}

/// The control file depends on WebKitGTK and GTK so a desktop install can open the shell.
#[test]
fn control_file_depends_on_webkitgtk_and_gtk_for_a_desktop_install() {
    let fixture = Fixture::new();
    let staged = stage(&inputs(&fixture)).expect("stage");
    build_deb(&staged).expect("deb");
    let info = Command::new("dpkg-deb")
        .args(["-I"])
        .arg(&staged.deb_path)
        .output()
        .unwrap();
    assert!(info.status.success());
    let control = String::from_utf8(info.stdout).unwrap();
    assert!(control.contains("Depends: libwebkit2gtk-4.1-0, libgtk-3-0"));
    assert!(control.contains("Architecture: amd64"));
    assert!(control.contains("Package: jarvis"));
}

/// The pack command writes the same deb the library builds.
#[test]
fn jarvis_linux_pack_command_writes_the_deb_and_appdir() {
    let fixture = Fixture::new();
    let output = Command::new(env!("CARGO_BIN_EXE_jarvis-linux-pack"))
        .args([
            "--desktop-bin",
            fixture.desktop.to_str().unwrap(),
            "--daemon-bin",
            fixture.daemon.to_str().unwrap(),
            "--icon-32",
            icon("32x32.png").to_str().unwrap(),
            "--icon-128",
            icon("128x128.png").to_str().unwrap(),
            "--version",
            "0.1.0",
            "--arch",
            "amd64",
            "--out-dir",
            fixture.out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let deb = fixture.out.join("jarvis_0.1.0_amd64.deb");
    assert!(stdout.contains(&format!("deb: {}", deb.display())));
    assert!(deb.is_file());
    assert!(fixture.out.join("Jarvis.AppDir/AppRun").is_file());
    let info = Command::new("dpkg-deb")
        .args(["-I"])
        .arg(&deb)
        .output()
        .unwrap();
    let control = String::from_utf8(info.stdout).unwrap();
    assert!(control.contains("Package: jarvis\n"));
    assert_no_upstream_brand(&control);
}
