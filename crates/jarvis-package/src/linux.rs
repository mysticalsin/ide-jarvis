use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct PackageInputs<'a> {
    pub version: &'a str,
    pub arch: &'a str,
    pub desktop_bin: &'a Path,
    pub daemon_bin: &'a Path,
    pub icon_32: &'a Path,
    pub icon_128: &'a Path,
    pub out_dir: &'a Path,
}

#[derive(Debug)]
pub struct StagedPackage {
    pub deb_root: PathBuf,
    pub appdir: PathBuf,
    pub deb_path: PathBuf,
}

pub fn stage(inputs: &PackageInputs<'_>) -> Result<StagedPackage, String> {
    validate(inputs)?;
    let deb_root = inputs.out_dir.join("deb-root");
    let appdir = inputs.out_dir.join("Jarvis.AppDir");
    let deb_path = inputs
        .out_dir
        .join(format!("jarvis_{}_{}.deb", inputs.version, inputs.arch));
    reset_dir(&deb_root)?;
    reset_dir(&appdir)?;

    let desktop_dest = deb_root.join("usr/lib/jarvis/jarvis-desktop");
    let daemon_dest = deb_root.join("usr/lib/jarvis/jarvisd");
    copy_exe(inputs.desktop_bin, &desktop_dest)?;
    copy_exe(inputs.daemon_bin, &daemon_dest)?;
    fs::create_dir_all(deb_root.join("usr/bin"))
        .map_err(|err| io(&deb_root.join("usr/bin"), err))?;
    symlink(
        "../lib/jarvis/jarvis-desktop",
        deb_root.join("usr/bin/jarvis"),
    )
    .map_err(|err| format!("cannot link usr/bin/jarvis: {err}"))?;
    copy_file(
        inputs.icon_32,
        &deb_root.join("usr/share/icons/hicolor/32x32/apps/jarvis.png"),
    )?;
    copy_file(
        inputs.icon_128,
        &deb_root.join("usr/share/icons/hicolor/128x128/apps/jarvis.png"),
    )?;
    write_text(
        &deb_root.join("usr/share/applications/jarvis.desktop"),
        &menu_entry("jarvis"),
        0o644,
    )?;
    write_text(
        &deb_root.join("DEBIAN/postinst"),
        "#!/bin/sh\nset -eu\nif command -v gtk-update-icon-cache >/dev/null 2>&1; then\n  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true\nfi\n",
        0o755,
    )?;
    let kib = installed_kib(&deb_root.join("usr"))?;
    write_text(
        &deb_root.join("DEBIAN/control"),
        &control(inputs.version, inputs.arch, kib),
        0o644,
    )?;

    copy_exe(inputs.desktop_bin, &appdir.join("usr/bin/jarvis-desktop"))?;
    copy_exe(inputs.daemon_bin, &appdir.join("usr/bin/jarvisd"))?;
    copy_file(inputs.icon_128, &appdir.join("jarvis.png"))?;
    write_text(
        &appdir.join("jarvis.desktop"),
        &menu_entry("jarvis-desktop"),
        0o644,
    )?;
    write_text(
        &appdir.join("AppRun"),
        "#!/bin/sh\nset -eu\nHERE=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\nexport JARVISD_BIN=\"$HERE/usr/bin/jarvisd\"\nexec \"$HERE/usr/bin/jarvis-desktop\" \"$@\"\n",
        0o755,
    )?;

    Ok(StagedPackage {
        deb_root,
        appdir,
        deb_path,
    })
}

pub fn build_deb(staged: &StagedPackage) -> Result<(), String> {
    if let Some(parent) = staged.deb_path.parent() {
        fs::create_dir_all(parent).map_err(|err| io(parent, err))?;
    }
    let output = Command::new("dpkg-deb")
        .args(["--root-owner-group", "-Zgzip", "--build"])
        .arg(&staged.deb_root)
        .arg(&staged.deb_path)
        .output()
        .map_err(|err| format!("dpkg-deb not available: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "dpkg-deb failed ({}) {}",
            output.status,
            stderr.trim()
        ));
    }
    if !staged.deb_path.is_file() {
        return Err(format!(
            "dpkg-deb did not write {}",
            staged.deb_path.display()
        ));
    }
    Ok(())
}

fn validate(inputs: &PackageInputs<'_>) -> Result<(), String> {
    if !valid_version(inputs.version) {
        return Err(format!(
            "version must be major.minor.patch, got {}",
            inputs.version
        ));
    }
    if !matches!(inputs.arch, "amd64" | "arm64") {
        return Err(format!("arch must be amd64 or arm64, got {}", inputs.arch));
    }
    require_file(inputs.desktop_bin, "desktop binary")?;
    require_file(inputs.daemon_bin, "daemon binary")?;
    require_file(inputs.icon_32, "32px icon")?;
    require_file(inputs.icon_128, "128px icon")?;
    if same_file(inputs.desktop_bin, inputs.daemon_bin) {
        return Err("desktop binary and daemon binary must be different files".into());
    }
    fs::create_dir_all(inputs.out_dir).map_err(|err| io(inputs.out_dir, err))?;
    Ok(())
}

fn valid_version(version: &str) -> bool {
    let mut parts = version.split('.');
    let three = parts.by_ref().take(3).collect::<Vec<_>>();
    three.len() == 3
        && parts.next().is_none()
        && three
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

fn require_file(path: &Path, label: &str) -> Result<(), String> {
    if path.is_file() {
        Ok(())
    } else {
        Err(format!("{label} missing: {}", path.display()))
    }
}

fn same_file(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn reset_dir(path: &Path) -> Result<(), String> {
    if path.exists() {
        fs::remove_dir_all(path)
            .map_err(|err| format!("cannot reset {}: {err}", path.display()))?;
    }
    fs::create_dir_all(path).map_err(|err| io(path, err))?;
    Ok(())
}

fn copy_exe(from: &Path, to: &Path) -> Result<(), String> {
    copy_file(from, to)?;
    set_mode(to, 0o755)
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|err| io(parent, err))?;
    }
    fs::copy(from, to)
        .map_err(|err| format!("cannot copy {} to {}: {err}", from.display(), to.display()))?;
    Ok(())
}

fn write_text(path: &Path, body: &str, mode: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| io(parent, err))?;
    }
    fs::write(path, body).map_err(|err| io(path, err))?;
    set_mode(path, mode)
}

fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    let mut perms = fs::metadata(path)
        .map_err(|err| io(path, err))?
        .permissions();
    perms.set_mode(mode);
    fs::set_permissions(path, perms).map_err(|err| io(path, err))
}

fn installed_kib(usr: &Path) -> Result<u64, String> {
    let mut bytes = 0u64;
    walk(usr, &mut bytes)?;
    Ok(bytes.div_ceil(1024))
}

fn walk(dir: &Path, bytes: &mut u64) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|err| io(dir, err))? {
        let entry = entry.map_err(|err| io(dir, err))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|err| io(&path, err))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk(&path, bytes)?;
        } else {
            *bytes += meta.len();
        }
    }
    Ok(())
}

fn control(version: &str, arch: &str, installed_kib: u64) -> String {
    format!(
        "\
Package: jarvis
Version: {version}
Section: devel
Priority: optional
Architecture: {arch}
Depends: libwebkit2gtk-4.1-0, libgtk-3-0
Installed-Size: {installed_kib}
Maintainer: Jarvis Packaging <noreply@localhost>
Description: Jarvis agentic IDE
 The desktop shell and the local jarvisd daemon.
"
    )
}

fn menu_entry(exec: &str) -> String {
    format!(
        "\
[Desktop Entry]
Version=1.0
Type=Application
Name=Jarvis
GenericName=Agentic IDE
Comment=Fleet board, terminals, and local daemon
Exec={exec}
Icon=jarvis
Terminal=false
Categories=Development;IDE;
StartupNotify=true
"
    )
}

fn io(path: &Path, err: std::io::Error) -> String {
    format!("{}: {err}", path.display())
}
