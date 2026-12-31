use super::*;

fn settings(minimize: bool, close: bool) -> Settings {
    Settings {
        minimize_to_tray: minimize,
        close_to_tray: close,
        ..Settings::default()
    }
}

#[test]
fn the_tray_is_wanted_when_either_option_is_on() {
    assert!(!wants_tray(&settings(false, false)));
    assert!(wants_tray(&settings(true, false)));
    assert!(wants_tray(&settings(false, true)));
    assert!(wants_tray(&settings(true, true)));
    assert!(!wants_tray(&Settings::default()));
}

#[test]
fn a_normal_start_shows_the_window_and_an_autostart_stays_quiet() {
    assert_eq!(start_mode(false, false), StartMode::Show);
    assert_eq!(start_mode(false, true), StartMode::Show);
    assert_eq!(start_mode(true, true), StartMode::Hidden);
    assert_eq!(start_mode(true, false), StartMode::Minimized);
}

#[test]
fn closing_and_minimizing_hide_only_with_the_option_a_tray_icon_and_no_exit_in_progress() {
    assert!(hide_on_close(true, true, false));
    assert!(!hide_on_close(false, true, false));
    assert!(!hide_on_close(true, false, false));
    assert!(!hide_on_close(true, true, true));
    assert!(hide_on_minimize(true, true, false));
    assert!(!hide_on_minimize(false, true, false));
    assert!(!hide_on_minimize(true, false, false));
    assert!(!hide_on_minimize(true, true, true));
}

#[test]
fn a_failed_update_install_gives_close_to_tray_back() {
    allow_exit();
    assert!(!hide_on_close(true, true, QUITTING.load(Ordering::SeqCst)));
    cancel_exit();
    assert!(hide_on_close(true, true, QUITTING.load(Ordering::SeqCst)));
    let updater = include_str!("updater.rs");
    let install = updater.find("update.install(&bytes)").unwrap();
    assert!(updater[install..].find("cancel_exit()").unwrap() < 300);
}

#[test]
fn the_hint_is_sent_once() {
    HINT_PENDING.store(true, Ordering::SeqCst);
    assert!(HINT_PENDING.swap(false, Ordering::SeqCst));
    assert!(!HINT_PENDING.swap(false, Ordering::SeqCst));
}
