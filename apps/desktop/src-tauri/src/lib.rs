//! Jarvis desktop shell. Bundles the web client and attaches to `jarvisd`.
//!
//! A packaged Mac app keeps `jarvisd` beside this executable
//! (`Jarvis.app/Contents/MacOS/jarvisd`). `scripts/package-mac.sh` is what
//! produces that layout. `JARVISD_BIN` overrides the path. A `/usr/bin`
//! entry point also checks `../lib/jarvis/jarvisd`.

#[cfg(not(feature = "custom-protocol"))]
compile_error!("jarvis-desktop embeds the web client only with the custom-protocol feature");

mod tray;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

static STARTED: OnceLock<Instant> = OnceLock::new();

pub fn run() {
    let _ = STARTED.set(Instant::now());
    tauri::Builder::default()
        .on_menu_event(|app, event| {
            if let Some(action) = tray::dispatch(event.id.as_ref()) {
                tray::apply(app, action);
            }
        })
        .setup(|app| {
            let session = jarvisd::ensure_daemon(&jarvisd_bin(), jarvisd::default_port())
                .map_err(|err| -> Box<dyn std::error::Error> { err.into() })?;
            let port = session.port();
            app.manage(session);
            attach_tray_stub(app);
            let script = desktop_init_script(port);
            let measure = std::env::var("JARVIS_DESKTOP_MEASURE").ok().as_deref() == Some("1");
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Jarvis")
                    .inner_size(1200.0, 800.0)
                    .initialization_script(&script)
                    .on_page_load(move |window, payload| {
                        if payload.event() != tauri::webview::PageLoadEvent::Finished {
                            return;
                        }
                        let started = STARTED.get().copied().unwrap_or_else(Instant::now);
                        println!("interactive_ms {}", started.elapsed().as_millis());
                        if measure {
                            window.app_handle().exit(0);
                        }
                    })
                    .build()
                    .map_err(|err| -> Box<dyn std::error::Error> { Box::new(err) })?;
            let _ = window;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Jarvis desktop failed");
}

/// Bridge the daemon and keep navigations on `index.html`.
///
/// The packaged webview serves the built client from the asset host. That host
/// does not fall back to `index.html` the way the Vite dev server does, so a
/// click on `/board` would leave the shell. Hash routes stay on `index.html`,
/// which `App` already understands.
fn desktop_init_script(port: u16) -> String {
    format!(
        r#"window.__JARVIS_DAEMON__ = "http://127.0.0.1:{port}";
document.addEventListener("click", function (event) {{
  var node = event.target;
  while (node && node.tagName !== "A") node = node.parentElement;
  if (!node) return;
  var href = node.getAttribute("href");
  if (!href || href.charAt(0) !== "/" || href.charAt(1) === "/") return;
  event.preventDefault();
  window.location.assign("index.html#" + href);
}}, true);"#,
    )
}

fn attach_tray_stub<R: tauri::Runtime, M: tauri::Manager<R>>(app: &M) {
    let live = tray::live_menu_requested_from(std::env::var(tray::LIVE_MENU_ENV).ok().as_deref());
    if live {
        match tray::build_menu(app) {
            Ok(menu) => {
                eprintln!(
                    "tray_menu label={} installed=false built=true id={}",
                    tray::MOCK_LABEL,
                    menu.id().as_ref()
                );
            }
            Err(err) => {
                eprintln!(
                    "tray_menu label={} installed=false built=false error={err}",
                    tray::MOCK_LABEL
                );
            }
        }
    }
    let status = tray::install_status();
    eprintln!(
        "tray_menu label={} installed={} events_appended={} reason={}",
        status.label, status.installed, status.events_appended, status.reason
    );
    app.manage(status);
}

fn jarvisd_bin() -> PathBuf {
    resolve_jarvisd_bin(
        std::env::var_os("JARVISD_BIN").as_deref(),
        std::env::current_exe().ok().as_deref(),
    )
}

/// `JARVISD_BIN` wins. Otherwise use a `jarvisd` file in the same directory as
/// the shell (the Mac bundle's `Contents/MacOS` folder, or `target/debug`).
/// A Debian entry point under `bin/` also checks `../lib/jarvis/jarvisd`.
fn resolve_jarvisd_bin(env_override: Option<&OsStr>, exe: Option<&Path>) -> PathBuf {
    jarvisd::resolve_daemon_bin(exe, env_override)
}

#[cfg(test)]
mod tests {
    use super::resolve_jarvisd_bin;
    use std::fs;

    #[test]
    fn bundled_macos_app_resolves_jarvisd_next_to_the_shell_binary() {
        let dir =
            std::env::temp_dir().join(format!("jarvis-desktop-sidecar-{}", std::process::id()));
        let macos = dir.join("Jarvis.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        let exe = macos.join("jarvis-desktop");
        let daemon = macos.join("jarvisd");
        fs::write(&exe, b"shell").unwrap();
        fs::write(&daemon, b"daemon").unwrap();
        let resolved = resolve_jarvisd_bin(None, Some(&exe));
        assert_eq!(resolved, daemon);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn jarvisd_bin_env_override_is_used_when_set() {
        let dir =
            std::env::temp_dir().join(format!("jarvis-desktop-override-{}", std::process::id()));
        let macos = dir.join("Jarvis.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        let exe = macos.join("jarvis-desktop");
        fs::write(&exe, b"shell").unwrap();
        fs::write(macos.join("jarvisd"), b"sibling").unwrap();
        let override_path = dir.join("custom-jarvisd");
        fs::write(&override_path, b"custom").unwrap();
        let resolved = resolve_jarvisd_bin(Some(override_path.as_os_str()), Some(&exe));
        assert_eq!(resolved, override_path);
        let _ = fs::remove_dir_all(&dir);
    }
}
