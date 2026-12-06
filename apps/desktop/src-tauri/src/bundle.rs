//! Installable Mac bundle contract and `jarvisd` path resolution.
//!
//! The contract is the Tauri config on disk. Tests read that file. They do not
//! invent a built `.app` or `.dmg`.

use std::path::{Path, PathBuf};

pub const WINDOW_TITLE: &str = "Jarvis";
pub const WINDOW_WIDTH: f64 = 1280.0;
pub const WINDOW_HEIGHT: f64 = 800.0;
pub const MIN_WIDTH: f64 = 960.0;
pub const MIN_HEIGHT: f64 = 640.0;
/// Design-system `--bg` (`#050508`).
pub const BACKGROUND: (u8, u8, u8, u8) = (5, 5, 8, 255);
/// macOS traffic lights sit in the rail brand, clear of the Jarvis mark.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAFFIC_LIGHT_X: f64 = 14.0;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAFFIC_LIGHT_Y: f64 = 16.0;

pub fn host_triple() -> &'static str {
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_arch = "x86_64", target_os = "macos"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(all(target_arch = "aarch64", target_os = "linux", target_env = "gnu"))]
    {
        "aarch64-unknown-linux-gnu"
    }
    #[cfg(not(any(
        all(target_arch = "aarch64", target_os = "macos"),
        all(target_arch = "x86_64", target_os = "macos"),
        all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"),
        all(target_arch = "aarch64", target_os = "linux", target_env = "gnu"),
    )))]
    {
        "unknown"
    }
}

/// Resolve the daemon binary the desktop shell should start.
///
/// Order: explicit override, sibling `jarvisd`, sibling `jarvisd-<triple>`,
/// `binaries/jarvisd` under the resource directory, the triple-suffixed file
/// there, then the name `jarvisd` for `PATH`.
pub fn resolve_jarvisd(
    explicit: Option<&Path>,
    current_exe: Option<&Path>,
    resource_dir: Option<&Path>,
    triple: &str,
) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    if let Some(found) = find_sidecar(current_exe.and_then(|path| path.parent()), triple) {
        return found;
    }
    if let Some(found) = find_sidecar(
        resource_dir.map(|path| path.join("binaries")).as_deref(),
        triple,
    ) {
        return found;
    }
    PathBuf::from("jarvisd")
}

fn find_sidecar(dir: Option<&Path>, triple: &str) -> Option<PathBuf> {
    let dir = dir?;
    let plain = dir.join("jarvisd");
    if plain.is_file() {
        return Some(plain);
    }
    let named = dir.join(format!("jarvisd-{triple}"));
    if named.is_file() {
        return Some(named);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use serde_json::Value;

    const PRODUCT_NAME: &str = "Jarvis";
    const BUNDLE_ID: &str = "computer.jarvis.desktop";
    const MINIMUM_MACOS: &str = "12.0";
    const RAIL_BRAND_HEIGHT: f64 = 48.0;
    const RAIL_BRAND_PADDING_LEFT: f64 = 78.0;
    const APPLE_SIDECAR_TRIPLES: &[&str] = &["aarch64-apple-darwin", "x86_64-apple-darwin"];

    fn manifest_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn config_path() -> PathBuf {
        manifest_dir().join("tauri.conf.json")
    }

    fn load_config() -> Value {
        let text = fs::read_to_string(config_path()).expect("tauri.conf.json");
        serde_json::from_str(&text).expect("tauri.conf.json is json")
    }

    /// Patterns live only in `scripts/check-no-t3-branding.sh`, which the
    /// branding grep excludes. Distributed sources must not repeat them.
    fn brand_patterns() -> Vec<String> {
        let script =
            fs::read_to_string(manifest_dir().join("../../../scripts/check-no-t3-branding.sh"))
                .expect("branding script");
        let line = script
            .lines()
            .find(|line| line.starts_with("pattern="))
            .expect("pattern");
        let raw = line.trim_start_matches("pattern=");
        assert!(raw.starts_with('\''), "pattern is single quoted");
        let mut parsed = String::new();
        let mut index = 1;
        while index < raw.len() {
            if raw.as_bytes()[index] == b'\'' {
                if raw[index..].starts_with("'\"'\"'") {
                    parsed.push('\'');
                    index += 5;
                    continue;
                }
                break;
            }
            let ch = raw[index..].chars().next().expect("pattern char");
            parsed.push(ch);
            index += ch.len_utf8();
        }
        parsed
            .split('|')
            .map(str::to_string)
            .filter(|item| !item.is_empty())
            .collect()
    }

    fn contains_upstream_brand(text: &str) -> bool {
        brand_patterns()
            .iter()
            .any(|pattern| text.contains(pattern))
    }

    fn config() -> Value {
        load_config()
    }

    /// The Tauri 2 bundle is active and targets the Mac application bundle and disk image.
    #[test]
    fn installable_mac_bundle_is_active_and_targets_app_and_dmg() {
        let config = config();
        assert_eq!(config["bundle"]["active"], true);
        let targets: Vec<&str> = config["bundle"]["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .map(|value| value.as_str().expect("target"))
            .collect();
        assert!(targets.contains(&"app"), "mac app target");
        assert!(targets.contains(&"dmg"), "mac disk image target");
        assert!(targets.contains(&"deb"), "linux deb target");
        assert_eq!(config["bundle"]["createUpdaterArtifacts"], false);
    }

    /// The disk image layout places the app beside the Applications folder.
    #[test]
    fn dmg_layout_places_the_app_beside_the_applications_folder() {
        let dmg = &config()["bundle"]["macOS"]["dmg"];
        assert_eq!(dmg["appPosition"]["x"], 180);
        assert_eq!(dmg["appPosition"]["y"], 170);
        assert_eq!(dmg["applicationFolderPosition"]["x"], 480);
        assert_eq!(dmg["applicationFolderPosition"]["y"], 170);
        assert!(
            dmg["applicationFolderPosition"]["x"].as_f64().unwrap()
                > dmg["appPosition"]["x"].as_f64().unwrap()
        );
        assert_eq!(dmg["windowSize"]["width"], 660);
        assert_eq!(dmg["windowSize"]["height"], 400);
    }

    /// The product name is Jarvis and the bundle carries no upstream editor brand.
    #[test]
    fn bundle_metadata_names_jarvis_and_carries_no_upstream_editor_brand() {
        let config = config();
        assert_eq!(config["productName"], PRODUCT_NAME);
        assert_eq!(config["identifier"], BUNDLE_ID);
        assert_eq!(config["bundle"]["macOS"]["infoPlist"], "Info.plist");
        let plist = fs::read_to_string(manifest_dir().join("Info.plist")).unwrap();
        assert!(plist.contains("<key>CFBundleDisplayName</key>"));
        assert!(plist.contains("<string>Jarvis</string>"));
        assert!(!contains_upstream_brand(&plist));
        let text = fs::read_to_string(config_path()).unwrap();
        assert!(
            !brand_patterns().is_empty(),
            "branding script yielded no patterns"
        );
        assert!(
            !contains_upstream_brand(&text),
            "bundle config names the upstream editor"
        );
        let entitlements = fs::read_to_string(manifest_dir().join("entitlements.plist")).unwrap();
        assert!(!contains_upstream_brand(&entitlements));
        let lib = fs::read_to_string(manifest_dir().join("src/lib.rs")).unwrap();
        assert!(!contains_upstream_brand(&lib));
        for icon in config["bundle"]["icon"].as_array().unwrap() {
            let path = manifest_dir().join(icon.as_str().unwrap());
            let bytes =
                fs::read(&path).unwrap_or_else(|_| panic!("missing icon {}", path.display()));
            assert!(bytes.len() > 32, "{}", path.display());
        }
        let icon = fs::read(manifest_dir().join("icons/icon.png")).unwrap();
        assert!(icon.starts_with(b"\x89PNG"), "icon.png is a png");
        let icns = fs::read(manifest_dir().join("icons/icon.icns")).unwrap();
        assert!(icns.starts_with(b"icns"), "icon.icns is an icns");
    }

    /// macOS minimum system version is 12.0 and the category is DeveloperTool.
    #[test]
    fn macos_minimum_version_and_developer_tool_category_are_set() {
        let config = config();
        assert_eq!(config["bundle"]["category"], "DeveloperTool");
        assert_eq!(
            config["bundle"]["macOS"]["minimumSystemVersion"],
            MINIMUM_MACOS
        );
        let plist = fs::read_to_string(manifest_dir().join("Info.plist")).unwrap();
        assert!(plist.contains("public.app-category.developer-tools"));
        assert!(plist.contains("NSHighResolutionCapable"));
        assert_eq!(config["bundle"]["macOS"]["hardenedRuntime"], true);
        let entitlements = fs::read_to_string(manifest_dir().join("entitlements.plist")).unwrap();
        assert!(entitlements.contains("com.apple.security.network.client"));
        assert!(entitlements.contains("com.apple.security.network.server"));
        assert!(
            !entitlements.contains("com.apple.security.app-sandbox"),
            "the shell starts jarvisd, so the entitlements do not claim the app sandbox"
        );
    }

    /// The signing identity is unset, so the config does not claim an Apple-signed installer.
    #[test]
    fn signing_identity_is_unset_so_a_signed_installer_is_not_claimed() {
        let macos = &config()["bundle"]["macOS"];
        assert!(macos["signingIdentity"].is_null());
        assert!(macos["providerShortName"].is_null());
    }

    /// The window frame is an IDE size with the design-system background.
    #[test]
    fn window_chrome_is_an_ide_frame() {
        let title = WINDOW_TITLE.to_string();
        let width = WINDOW_WIDTH;
        let height = WINDOW_HEIGHT;
        let min_width = MIN_WIDTH;
        let min_height = MIN_HEIGHT;
        let background = BACKGROUND;
        assert_eq!(title, "Jarvis");
        assert_eq!(width, 1280.0);
        assert_eq!(height, 800.0);
        assert!(min_width >= 960.0 && min_width < width);
        assert!(min_height >= 640.0 && min_height < height);
        assert_eq!(background, (5, 5, 8, 255));
    }

    /// On macOS the title bar is an overlay and the traffic lights sit in the rail.
    #[test]
    fn macos_title_bar_is_an_overlay_with_traffic_lights_in_the_rail() {
        let traffic_x = TRAFFIC_LIGHT_X;
        let traffic_y = TRAFFIC_LIGHT_Y;
        let brand_height = RAIL_BRAND_HEIGHT;
        let padding_left = RAIL_BRAND_PADDING_LEFT;
        assert!(traffic_x < 24.0);
        assert!(traffic_y < brand_height);
        assert!(padding_left > traffic_x + 48.0);
        let lib = fs::read_to_string(manifest_dir().join("src/lib.rs")).unwrap();
        assert!(lib.contains("TitleBarStyle::Overlay"));
        assert!(lib.contains("traffic_light_position"));
        assert!(lib.contains("target_os = \"macos\""));
    }

    /// The Mac bundle builds the web client before packaging.
    #[test]
    fn mac_bundle_builds_the_web_client_before_packaging() {
        let loaded = config();
        let command = loaded["build"]["beforeBuildCommand"]
            .as_str()
            .expect("beforeBuildCommand");
        assert!(
            command.contains("build-desktop-frontend.sh"),
            "linux package hook stays the before-build command"
        );
        let script = fs::read_to_string(manifest_dir().join("build-web.sh")).unwrap();
        assert!(script.contains("pnpm --dir apps/web build"));
        assert_eq!(config()["build"]["frontendDist"], "../../web/dist");
    }

    /// `jarvisd` resolves from the override, then a sibling, then a triple-suffixed sidecar.
    #[test]
    fn sidecar_resolver_prefers_override_then_sibling_then_triple() {
        let root = std::env::temp_dir().join(format!(
            "jarvis-sidecar-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("MacOS")).unwrap();
        fs::create_dir_all(root.join("Resources/binaries")).unwrap();
        let exe = root.join("MacOS/jarvis-desktop");
        fs::write(&exe, b"exe").unwrap();
        let triple = "aarch64-apple-darwin";

        let override_path = root.join("custom-jarvisd");
        let resolved = resolve_jarvisd(Some(&override_path), Some(&exe), None, triple);
        assert_eq!(resolved, override_path);

        let named = root.join(format!("MacOS/jarvisd-{triple}"));
        fs::write(&named, b"triple").unwrap();
        let resolved = resolve_jarvisd(None, Some(&exe), None, triple);
        assert_eq!(resolved, named);

        let sibling = root.join("MacOS/jarvisd");
        fs::write(&sibling, b"plain").unwrap();
        let resolved = resolve_jarvisd(None, Some(&exe), None, triple);
        assert_eq!(resolved, sibling);

        fs::remove_file(&sibling).unwrap();
        fs::remove_file(&named).unwrap();
        let resource_named = root.join(format!("Resources/binaries/jarvisd-{triple}"));
        fs::write(&resource_named, b"resource").unwrap();
        let resolved = resolve_jarvisd(None, Some(&exe), Some(&root.join("Resources")), triple);
        assert_eq!(resolved, resource_named);

        fs::remove_file(&resource_named).unwrap();
        let resolved = resolve_jarvisd(None, Some(&exe), Some(&root.join("Resources")), triple);
        assert_eq!(resolved, PathBuf::from("jarvisd"));

        let _ = fs::remove_dir_all(&root);
    }

    /// Apple sidecar file names use the two Darwin triples.
    #[test]
    fn apple_sidecar_names_use_the_darwin_triples() {
        let names: Vec<String> = APPLE_SIDECAR_TRIPLES
            .iter()
            .map(|triple| format!("jarvisd-{triple}"))
            .collect();
        assert_eq!(
            names,
            vec![
                "jarvisd-aarch64-apple-darwin".to_string(),
                "jarvisd-x86_64-apple-darwin".to_string(),
            ]
        );
    }
}
