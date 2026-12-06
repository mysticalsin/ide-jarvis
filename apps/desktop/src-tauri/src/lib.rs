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
            let script = format!("window.__JARVIS_DAEMON__ = \"http://127.0.0.1:{port}\";");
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
