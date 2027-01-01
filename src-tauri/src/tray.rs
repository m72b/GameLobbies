// Tray icon, "Minimize to tray", "Close to tray" and the "Launch on boot" start mode.
//
// The tray icon exists only while "Minimize to tray" or "Close to tray" is on, and is removed
// when both are off (a permanent icon that does nothing would be clutter). Hiding the window
// never stops anything else: the playtime tracker and the scan timer are Rust tasks. Every real
// exit (tray "Quit", the app's Quit button, the updater) calls [`quit`] / [`allow_exit`] first,
// so the close handler never blocks it.

use crate::types::Settings;
use crate::windows::MAIN;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent};

const TRAY_ID: &str = "main";
const MENU_OPEN: &str = "open";
const MENU_QUIT: &str = "quit";
const HINT_MARKER: &str = "tray-hint-shown";

static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(false);
static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(false);
static TRAY_READY: AtomicBool = AtomicBool::new(false);
static QUITTING: AtomicBool = AtomicBool::new(false);
static HINT_PENDING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    Show,
    Minimized,
    Hidden,
}

pub fn wants_tray(settings: &Settings) -> bool {
    settings.minimize_to_tray || settings.close_to_tray
}

pub fn start_mode(autostart: bool, tray_ready: bool) -> StartMode {
    match (autostart, tray_ready) {
        (false, _) => StartMode::Show,
        (true, true) => StartMode::Hidden,
        (true, false) => StartMode::Minimized,
    }
}

fn hide_on_close(close_to_tray: bool, tray_ready: bool, quitting: bool) -> bool {
    close_to_tray && tray_ready && !quitting
}

fn hide_on_minimize(minimize_to_tray: bool, tray_ready: bool, quitting: bool) -> bool {
    minimize_to_tray && tray_ready && !quitting
}

pub fn allow_exit() {
    QUITTING.store(true, Ordering::SeqCst);
}

pub fn quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

pub fn cancel_exit() {
    QUITTING.store(false, Ordering::SeqCst);
}

pub fn quit(app: &AppHandle) {
    allow_exit();
    app.exit(0);
}

pub fn init(app: &AppHandle, settings: &Settings, autostart: bool) -> StartMode {
    store_flags(settings);
    if wants_tray(settings) {
        TRAY_READY.store(create_icon(app), Ordering::SeqCst);
    }
    start_mode(autostart, TRAY_READY.load(Ordering::SeqCst))
}

pub fn apply_settings(app: &AppHandle, settings: &Settings) {
    store_flags(settings);
    let want = wants_tray(settings);
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        let exists = handle.tray_by_id(TRAY_ID).is_some();
        if want && !exists {
            TRAY_READY.store(create_icon(&handle), Ordering::SeqCst);
        } else if want && exists {
            // the menu follows a change of language without a restart
            if let (Some(tray), Ok(menu)) = (handle.tray_by_id(TRAY_ID), build_menu(&handle)) {
                if let Err(e) = tray.set_menu(Some(menu)) {
                    log::warn!("Could not update the tray menu: {e}");
                }
            }
        } else if !want && exists {
            TRAY_READY.store(false, Ordering::SeqCst);
            let _ = handle.remove_tray_by_id(TRAY_ID);
            if let Err(e) = crate::windows::focus_main(&handle) {
                log::warn!("Could not show the main window: {e}");
            }
        }
    });
    if let Err(e) = queued {
        log::warn!("Could not update the tray icon: {e}");
    }
    sync_autostart(settings.launch_on_boot);
}

pub fn sync_autostart(enabled: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    if let Err(e) = crate::autostart::reconcile(enabled) {
        log::warn!("{e}");
    }
}

fn store_flags(settings: &Settings) {
    MINIMIZE_TO_TRAY.store(settings.minimize_to_tray, Ordering::SeqCst);
    CLOSE_TO_TRAY.store(settings.close_to_tray, Ordering::SeqCst);
}

fn create_icon(app: &AppHandle) -> bool {
    match build_icon(app) {
        Ok(()) => true,
        Err(e) => {
            log::error!("Could not create the tray icon: {e}");
            false
        }
    }
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(
        app,
        MENU_OPEN,
        crate::messages::word("Open GameLobbies"),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(
        app,
        MENU_QUIT,
        crate::messages::word("Quit"),
        true,
        None::<&str>,
    )?;
    Menu::with_items(app, &[&open, &quit])
}

fn build_icon(app: &AppHandle) -> tauri::Result<()> {
    let menu = build_menu(app)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("GameLobbies")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            MENU_OPEN => show_main(app),
            MENU_QUIT => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn show_main(app: &AppHandle) {
    if let Err(e) = crate::windows::focus_main(app) {
        log::warn!("Could not show the main window: {e}");
    }
}

fn quit_app(app: &AppHandle) {
    log::info!("Quit from the tray menu.");
    quit(app);
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    let ready = TRAY_READY.load(Ordering::SeqCst);
    let quitting = QUITTING.load(Ordering::SeqCst);
    match event {
        WindowEvent::CloseRequested { api, .. }
            if hide_on_close(CLOSE_TO_TRAY.load(Ordering::SeqCst), ready, quitting) =>
        {
            api.prevent_close();
            hide(window);
        }
        WindowEvent::Resized(_)
            if hide_on_minimize(MINIMIZE_TO_TRAY.load(Ordering::SeqCst), ready, quitting)
                && window.is_minimized().unwrap_or(false) =>
        {
            hide(window);
        }
        WindowEvent::Resized(_) | WindowEvent::Focused(true) => crate::idle::follow(window),
        _ => {}
    }
}

fn hide(window: &Window) {
    if window.is_fullscreen().unwrap_or(false) {
        let _ = window.set_fullscreen(false);
    }
    if let Err(e) = window.hide() {
        log::warn!("Could not hide the main window: {e}");
        return;
    }
    crate::idle::sleep(window.app_handle());
    note_first_hide(window.app_handle());
}

fn note_first_hide(app: &AppHandle) {
    let Some(state) = app.try_state::<crate::state::AppState>() else {
        return;
    };
    let marker = state.data_dir.join(HINT_MARKER);
    if marker.exists() {
        return;
    }
    if std::fs::write(&marker, b"").is_ok() {
        HINT_PENDING.store(true, Ordering::SeqCst);
    }
}

pub fn announce_if_pending(app: &AppHandle) {
    if HINT_PENDING.swap(false, Ordering::SeqCst) {
        let _ = app.emit_to(MAIN, "tray:hint", ());
    }
}

#[cfg(test)]
#[path = "tray.tests.rs"]
mod tests;
