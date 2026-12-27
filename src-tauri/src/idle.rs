//! Puts the main page to sleep while its window is hidden in the tray or minimized.
//!
//! Hiding the window is not enough: neither tao nor wry tells WebView2, so the page would keep
//! drawing (the running game's clock, spinners) for a window nobody sees. Asleep, the page is
//! marked not visible at once and suspended a little later. Rust work (playtime tracking, scans)
//! goes on. Events sent to a suspended page are queued by WebView2 and arrive when it wakes.

use crate::windows::MAIN;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, Window};

/// Lets the page finish what it was doing (its first load, the reply to a launch) before it is
/// suspended.
const SETTLE: Duration = Duration::from_secs(10);

/// Odd while asleep. Every change adds one, so a delayed suspend can tell that it is outdated.
static STATE: AtomicU64 = AtomicU64::new(0);

/// The new state when `asleep` is a change, `None` when the page is already so.
fn change(state: &AtomicU64, asleep: bool) -> Option<u64> {
    state
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |now| {
            ((now % 2 == 1) != asleep).then_some(now + 1)
        })
        .ok()
        .map(|before| before + 1)
}

pub fn sleep(app: &AppHandle) {
    let Some(state) = change(&STATE, true) else {
        return;
    };
    with_page(app, page::hide);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        // Checked on the main thread, where the window is shown, so it can't change in between.
        with_page(&app, move |webview| {
            if STATE.load(Ordering::SeqCst) == state {
                page::suspend(webview)
            } else {
                Ok(())
            }
        });
    });
}

/// Call before showing the window, so that it appears with its page already drawn.
pub fn wake(app: &AppHandle) {
    if change(&STATE, false).is_some() {
        with_page(app, page::show);
    }
}

/// Matches the page to its window after a resize (Windows' only sign of a minimize or restore) or
/// a focus. Focus alone proves nothing: a window that starts hidden is reported as focused too.
pub fn follow(window: &Window) {
    if window.is_minimized().unwrap_or(false) {
        sleep(window.app_handle());
    } else if window.is_visible().unwrap_or(true) {
        wake(window.app_handle());
    }
}

fn with_page<F>(app: &AppHandle, action: F)
where
    F: FnOnce(&tauri::webview::PlatformWebview) -> page::Result + Send + 'static,
{
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let queued = window.with_webview(move |webview| {
        if let Err(e) = action(&webview) {
            log::warn!("Could not change the page's sleep state: {e}");
        }
    });
    if let Err(e) = queued {
        log::warn!("Could not reach the page to change its sleep state: {e}");
    }
}

#[cfg(windows)]
mod page {
    use tauri::webview::PlatformWebview;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use webview2_com::TrySuspendCompletedHandler;
    use windows_core::Interface;

    pub type Result = windows_core::Result<()>;

    // SAFETY (all functions): COM calls on the window's live WebView2, on the UI thread
    // (`with_webview` runs them there).

    pub fn hide(webview: &PlatformWebview) -> Result {
        unsafe { webview.controller().SetIsVisible(false) }
    }

    pub fn suspend(webview: &PlatformWebview) -> Result {
        set_memory(webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        let done = TrySuspendCompletedHandler::create(Box::new(|result, suspended| {
            if result.is_err() || !suspended {
                log::info!("The hidden page was not suspended; it stays invisible and idle.");
            }
            Ok(())
        }));
        unsafe {
            webview
                .controller()
                .CoreWebView2()?
                .cast::<ICoreWebView2_3>()?
                .TrySuspend(&done)
        }
    }

    /// Becoming visible also resumes a suspended page.
    pub fn show(webview: &PlatformWebview) -> Result {
        set_memory(webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        unsafe { webview.controller().SetIsVisible(true) }
    }

    /// Best effort: older WebView2 runtimes don't have it.
    fn set_memory(webview: &PlatformWebview, level: COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL) {
        let _ = unsafe {
            webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_19>())
                .and_then(|core| core.SetMemoryUsageTargetLevel(level))
        };
    }
}

#[cfg(not(windows))]
mod page {
    use tauri::webview::PlatformWebview;

    pub type Result = std::result::Result<(), String>;

    pub fn hide(_: &PlatformWebview) -> Result {
        Ok(())
    }
    pub fn suspend(_: &PlatformWebview) -> Result {
        Ok(())
    }
    pub fn show(_: &PlatformWebview) -> Result {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_changes_count_and_waking_outdates_a_pending_suspend() {
        let state = AtomicU64::new(0);
        assert_eq!(change(&state, false), None);
        let first = change(&state, true).unwrap();
        assert_eq!(change(&state, true), None);
        assert_eq!(state.load(Ordering::SeqCst), first);
        change(&state, false).unwrap();
        assert_eq!(change(&state, false), None);
        let second = change(&state, true).unwrap();
        assert_ne!(first, second);
    }

    /// A window shown without waking its page would stay blank.
    #[test]
    fn every_place_that_shows_the_main_window_wakes_the_page_first() {
        let source = include_str!("windows.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let shows: Vec<_> = code.match_indices("window.show()").collect();
        assert_eq!(shows.len(), 2);
        for (at, _) in shows {
            let function = &code[code[..at].rfind("pub fn ").unwrap()..at];
            assert!(function.contains("idle::wake(app)"));
        }
    }
}
