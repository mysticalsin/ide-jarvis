//! Jarvis desktop shell. Bundles the web client and attaches to `jarvisd`.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

static STARTED: OnceLock<Instant> = OnceLock::new();

pub fn run() {
    let _ = STARTED.set(Instant::now());
    tauri::Builder::default()
        .setup(|app| {
            let session = jarvisd::ensure_daemon(&jarvisd_bin(), jarvisd::default_port())
                .map_err(|err| -> Box<dyn std::error::Error> { err.into() })?;
            let port = session.port();
            app.manage(session);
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

fn jarvisd_bin() -> PathBuf {
    if let Some(path) = std::env::var_os("JARVISD_BIN") {
        return PathBuf::from(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("jarvisd");
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    PathBuf::from("jarvisd")
}
