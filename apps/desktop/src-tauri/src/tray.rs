//! Tray menu stub for the desktop shell.
//!
//! The menu is the command list a status item would show. This build does not
//! install a system tray icon. Every visible title carries [`MOCK_LABEL`].
//! [`dispatch`] returns a window effect and does not append a board event.
//! Adapters never write the event log; this module does not either.

use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Manager, Runtime};

/// Visible marker. A screen that shows this menu is showing a stub.
pub const MOCK_LABEL: &str = "MOCK";

/// Id the live status item would use. No icon is created with this id here.
pub const TRAY_ID: &str = "jarvis-tray";

pub const SHOW_ID: &str = "show";
pub const HIDE_ID: &str = "hide";
pub const QUIT_ID: &str = "quit";

/// Env value that asks setup to build the Tauri menu object.
///
/// Any other value, including an unset variable, leaves the menu as data.
/// Building the object still does not install a system tray icon.
pub const LIVE_MENU_ENV: &str = "JARVIS_TRAY_LIVE";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    HideWindow,
    Quit,
}

/// What the shell does with a menu action. Not a board envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEffect {
    RevealMainWindow,
    ConcealMainWindow,
    ExitProcess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenuItem {
    pub id: &'static str,
    pub title: &'static str,
    pub action: TrayAction,
}

pub const MENU_ITEMS: [TrayMenuItem; 3] = [
    TrayMenuItem {
        id: SHOW_ID,
        title: "Show Jarvis · MOCK",
        action: TrayAction::ShowWindow,
    },
    TrayMenuItem {
        id: HIDE_ID,
        title: "Hide window · MOCK",
        action: TrayAction::HideWindow,
    },
    TrayMenuItem {
        id: QUIT_ID,
        title: "Quit Jarvis · MOCK",
        action: TrayAction::Quit,
    },
];

#[must_use]
pub fn menu_items() -> &'static [TrayMenuItem] {
    &MENU_ITEMS
}

/// `Some("1")` is the only request to build the Tauri menu object.
#[must_use]
pub fn live_menu_requested_from(value: Option<&str>) -> bool {
    value == Some("1")
}

#[must_use]
pub fn dispatch(id: &str) -> Option<TrayAction> {
    menu_items()
        .iter()
        .find(|item| item.id == id)
        .map(|item| item.action)
}

#[must_use]
pub fn effect(action: TrayAction) -> TrayEffect {
    match action {
        TrayAction::ShowWindow => TrayEffect::RevealMainWindow,
        TrayAction::HideWindow => TrayEffect::ConcealMainWindow,
        TrayAction::Quit => TrayEffect::ExitProcess,
    }
}

/// Recorded by the shell. `installed` stays false: no tray icon was created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayInstallStatus {
    pub tray_id: &'static str,
    pub installed: bool,
    pub label: &'static str,
    pub reason: &'static str,
    pub item_ids: Vec<&'static str>,
    /// Always false. This module has no event-log handle.
    pub events_appended: bool,
}

#[must_use]
pub fn install_status() -> TrayInstallStatus {
    TrayInstallStatus {
        tray_id: TRAY_ID,
        installed: false,
        label: MOCK_LABEL,
        reason: "MOCK tray menu stub; no system tray icon was installed",
        item_ids: menu_items().iter().map(|item| item.id).collect(),
        events_appended: false,
    }
}

/// Build the Tauri menu from [`MENU_ITEMS`]. Does not install a tray icon.
pub fn build_menu<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<Menu<R>> {
    let show = MenuItem::with_id(
        manager,
        MENU_ITEMS[0].id,
        MENU_ITEMS[0].title,
        true,
        None::<&str>,
    )?;
    let hide = MenuItem::with_id(
        manager,
        MENU_ITEMS[1].id,
        MENU_ITEMS[1].title,
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(
        manager,
        MENU_ITEMS[2].id,
        MENU_ITEMS[2].title,
        true,
        None::<&str>,
    )?;
    Menu::with_items(manager, &[&show, &hide, &quit])
}

/// Apply a menu action to the main window, or leave the process.
pub fn apply<R: Runtime>(app: &AppHandle<R>, action: TrayAction) {
    match effect(action) {
        TrayEffect::RevealMainWindow => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        TrayEffect::ConcealMainWindow => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }
        }
        TrayEffect::ExitProcess => app.exit(0),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        dispatch, effect, install_status, live_menu_requested_from, menu_items, TrayAction,
        TrayEffect, HIDE_ID, MOCK_LABEL, QUIT_ID, SHOW_ID, TRAY_ID,
    };

    #[test]
    fn tray_menu_stub_lists_show_hide_and_quit_each_labeled_mock() {
        let items = menu_items();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].id, SHOW_ID);
        assert_eq!(items[0].title, "Show Jarvis · MOCK");
        assert_eq!(items[0].action, TrayAction::ShowWindow);
        assert_eq!(items[1].id, HIDE_ID);
        assert_eq!(items[1].title, "Hide window · MOCK");
        assert_eq!(items[1].action, TrayAction::HideWindow);
        assert_eq!(items[2].id, QUIT_ID);
        assert_eq!(items[2].title, "Quit Jarvis · MOCK");
        assert_eq!(items[2].action, TrayAction::Quit);
        for item in items {
            assert!(
                item.title.contains(MOCK_LABEL),
                "title {} must show {MOCK_LABEL}",
                item.title
            );
        }
    }

    #[test]
    fn given_show_hide_or_quit_when_dispatched_then_the_effect_matches() {
        assert_eq!(
            effect(dispatch(SHOW_ID).expect("show")),
            TrayEffect::RevealMainWindow
        );
        assert_eq!(
            effect(dispatch(HIDE_ID).expect("hide")),
            TrayEffect::ConcealMainWindow
        );
        assert_eq!(
            effect(dispatch(QUIT_ID).expect("quit")),
            TrayEffect::ExitProcess
        );
    }

    #[test]
    fn given_an_unknown_id_when_dispatched_then_there_is_no_effect() {
        assert_eq!(dispatch("missing"), None);
        assert_eq!(dispatch(""), None);
        assert_eq!(dispatch(TRAY_ID), None);
    }

    #[test]
    fn install_status_says_mock_and_that_no_system_tray_icon_was_installed() {
        let status = install_status();
        assert_eq!(status.tray_id, TRAY_ID);
        assert!(!status.installed);
        assert_eq!(status.label, MOCK_LABEL);
        assert!(status.reason.contains(MOCK_LABEL));
        assert!(status.reason.contains("no system tray icon was installed"));
        assert_eq!(
            status.item_ids,
            menu_items().iter().map(|item| item.id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_stub_does_not_record_a_board_event() {
        let status = install_status();
        assert!(!status.events_appended);
        assert!(dispatch(SHOW_ID).is_some());
        assert!(!install_status().events_appended);
    }

    #[test]
    fn live_menu_builds_only_when_the_request_is_exactly_one() {
        assert!(live_menu_requested_from(Some("1")));
        assert!(!live_menu_requested_from(None));
        assert!(!live_menu_requested_from(Some("0")));
        assert!(!live_menu_requested_from(Some("true")));
        assert!(!live_menu_requested_from(Some("")));
    }
}
