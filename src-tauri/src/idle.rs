// Puts the main page to sleep while its window is hidden in the tray or minimized.
//
// Hiding the window is not enough: neither tao nor wry tells WebView2, so the page would keep
// drawing (the running game's clock, spinners) for a window nobody sees. Asleep, the page is
// marked not visible at once and suspended a little later. Rust work (playtime tracking, scans)
// goes on. Events sent to a suspended page are queued by WebView2 and arrive when it wakes.

use crate::windows::MAIN;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, Window};

const SETTLE: Duration = Duration::from_secs(10);

static STATE: AtomicU64 = AtomicU64::new(0);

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
        with_page(&app, move |webview| {
            if STATE.load(Ordering::SeqCst) == state {
                page::suspend(webview)
            } else {
                Ok(())
            }
        });
    });
}

pub fn wake(app: &AppHandle) {
    if change(&STATE, false).is_some() {
        with_page(app, page::show);
    }
}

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

    pub fn show(webview: &PlatformWebview) -> Result {
        set_memory(webview, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        unsafe { webview.controller().SetIsVisible(true) }
    }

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
#[path = "idle.tests.rs"]
mod tests;
