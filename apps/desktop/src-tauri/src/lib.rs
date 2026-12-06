//! Jarvis desktop shell. Bundles the web client and attaches to `jarvisd`.
//!
//! A packaged Mac app keeps `jarvisd` beside this executable
//! (`Jarvis.app/Contents/MacOS/jarvisd`). `scripts/package-mac.sh` is what
//! produces that layout. `JARVISD_BIN` overrides the path.

mod bundle;
mod tray;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use tauri::menu::{Menu, PredefinedMenuItem, Submenu};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use crate::bundle::{
    resolve_jarvisd, BACKGROUND, MIN_HEIGHT, MIN_WIDTH, WINDOW_HEIGHT, WINDOW_TITLE, WINDOW_WIDTH,
};
#[cfg(target_os = "macos")]
use crate::bundle::{TRAFFIC_LIGHT_X, TRAFFIC_LIGHT_Y};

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
            let session = jarvisd::ensure_daemon(&jarvisd_bin(app), jarvisd::default_port())
                .map_err(|err| -> Box<dyn std::error::Error> { err.into() })?;
            let port = session.port();
            app.manage(session);
            attach_tray_stub(app);
            install_menu(app).map_err(|err| -> Box<dyn std::error::Error> { Box::new(err) })?;
            let script = desktop_init_script(port);
            let measure = std::env::var("JARVIS_DESKTOP_MEASURE").ok().as_deref() == Some("1");
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title(WINDOW_TITLE)
                    .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
                    .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
                    .resizable(true)
                    .center()
                    .theme(Some(tauri::Theme::Dark))
                    .background_color(tauri::window::Color(
                        BACKGROUND.0,
                        BACKGROUND.1,
                        BACKGROUND.2,
                        BACKGROUND.3,
                    ))
                    .accept_first_mouse(true)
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
                    });
            #[cfg(target_os = "macos")]
            let window = window
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true)
                .decorations(true)
                .traffic_light_position(tauri::LogicalPosition::new(
                    TRAFFIC_LIGHT_X,
                    TRAFFIC_LIGHT_Y,
                ));
            let window = window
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
/// which `App` already understands. `dataset.shell` marks the desktop shell.
fn desktop_init_script(port: u16) -> String {
    format!(
        r#"window.__JARVIS_DAEMON__ = "http://127.0.0.1:{port}";
document.documentElement.dataset.shell = "desktop";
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

fn jarvisd_bin(app: &tauri::App) -> PathBuf {
    let explicit = std::env::var_os("JARVISD_BIN").map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    let resource = app.path().resource_dir().ok();
    resolve_jarvisd(
        explicit.as_deref(),
        exe.as_deref(),
        resource.as_deref(),
        bundle::host_triple(),
    )
}

fn install_menu(app: &tauri::App) -> tauri::Result<()> {
    let app_menu = Submenu::with_items(
        app,
        "Jarvis",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About Jarvis"), None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some("Hide Jarvis"))?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, Some("Quit Jarvis"))?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, Some("Close Window"))?,
        ],
    )?;
    let menu = Menu::with_items(app, &[&app_menu, &edit, &window])?;
    app.set_menu(menu)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::bundle::resolve_jarvisd;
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
        let resolved = resolve_jarvisd(None, Some(&exe), None, "aarch64-apple-darwin");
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
        let resolved = resolve_jarvisd(
            Some(&override_path),
            Some(&exe),
            None,
            "aarch64-apple-darwin",
        );
        assert_eq!(resolved, override_path);
        let _ = fs::remove_dir_all(&dir);
    }
}
