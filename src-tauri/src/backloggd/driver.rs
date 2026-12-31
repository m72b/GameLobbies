//! The Backloggd window (label [`LABEL`]) and the [`Host`] that drives it.
//!
//! Locked down like the store sign-in window, but with a persistent profile of its own
//! (`<data dir>\backloggd-webview`, apart from the main window and the InPrivate sign-ins):
//!
//! - no capability names it and it is not `main`, so it can call no command and the local
//!   protocols answer it with 403 (`lib.rs`);
//! - top-level pages only on https `backloggd.com` / `www.backloggd.com`, checked by Tauri's
//!   handler and by a native WebView2 one (which also cancels URIs `url` cannot parse); popups,
//!   downloads, permission requests and external app links are refused; no browser context
//!   menu, shortcuts, devtools window, password saving or autofill;
//! - the title shows the host of the page. GameLobbies adds no script of its own; Tauri injects
//!   its core scripts (the IPC bridge) into every webview, this one included, but every call
//!   from it is refused (no capability names it, and `main_window_only` rejects it). WebView2
//!   presents itself as it is (no changed user agent, no extra browser arguments);
//! - shown only to sign in and when the user is needed; otherwise it is created hidden, never
//!   focused, and closed when the job is done. Hidden, its web view stays "visible" to the page
//!   (Tauri hides the window, not the web view, and `idle` only ever pauses `main`), so the
//!   site's timers and transitions run normally; GameLobbies's own waits are driven from Rust
//!   and need none of them;
//! - at least 1200 px of content width: Backloggd's log button exists only in its desktop
//!   layout.
//!
//! Scripts run with `ExecuteScript` and return their result to Rust; clicks and typing go
//! through the DevTools protocol's `Input` domain, as ordinary input. The `Runtime` domain is
//! never enabled.

use super::job::{DriveError, Host};
use super::plan;
use super::script::{self, Op, Point};
use super::{lock, BackloggdState};
use crate::accounts::devtools;
use std::time::Duration;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use url::Url;

pub const LABEL: &str = "backloggd";
pub const PROFILE_DIR: &str = "backloggd-webview";
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

pub fn profile_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.try_state::<crate::state::AppState>()
        .map(|s| s.data_dir.join(PROFILE_DIR))
}

pub fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// Closes the window if it is open.
pub fn close(app: &AppHandle) {
    if let Some(w) = window(app) {
        let _ = w.destroy();
    }
}

/// Shows the window and brings it forward (the user asked for it).
pub fn present(w: &WebviewWindow) {
    let _ = w.show();
    let _ = w.unminimize();
    let _ = crate::windows::bring_to_front(w);
}

/// Whether the window shows a page of an allowed Backloggd host.
pub fn on_allowed_host(w: &WebviewWindow) -> bool {
    w.url().is_ok_and(|url| plan::navigation_allowed(&url))
}

/// The window, created when missing (shown and focused only when `show`). The caller loads a
/// page into it.
pub async fn ensure(app: &AppHandle, show: bool) -> Result<WebviewWindow, &'static str> {
    if let Some(w) = window(app) {
        if show {
            present(&w);
        }
        return Ok(w);
    }
    let profile = profile_dir(app).ok_or("the library is not open")?;
    let state = app.state::<BackloggdState>();
    let seq = {
        let mut inner = lock(&state.inner);
        inner.window_seq += 1;
        inner.blank_ok = true;
        inner.window_seq
    };
    let blank = Url::parse("about:blank").expect("valid URL");
    let nav_app = app.clone();
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(blank))
        .title(plan::title(plan::HOSTS[0]))
        .inner_size(1280.0, 900.0)
        .min_inner_size(1200.0, 700.0)
        .center()
        .visible(show)
        .focused(show)
        .data_directory(profile)
        .devtools(false)
        .disable_drag_drop_handler()
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_navigation(move |url| guard(&nav_app, url))
        .on_page_load(|window, payload| {
            if let Some(host) = payload.url().host_str() {
                let _ = window.set_title(&plan::title(host));
            }
            if payload.event() == PageLoadEvent::Finished {
                let state = window.app_handle().state::<BackloggdState>();
                lock(&state.inner).loads += 1;
            }
        })
        .build()
        .map_err(|e| {
            log::warn!("Could not create the Backloggd window: {e}");
            "Windows refused to create it"
        })?;
    let closed = app.clone();
    built.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            super::window_closed(&closed, seq);
        }
    });
    if let Err(e) = harden(&built).await {
        let _ = built.destroy();
        return Err(e);
    }
    Ok(built)
}

/// Tauri's navigation guard (UI thread; never blocks).
fn guard(app: &AppHandle, url: &Url) -> bool {
    if url.as_str() == "about:blank" {
        return lock(&app.state::<BackloggdState>().inner).blank_ok;
    }
    if plan::navigation_allowed(url) {
        log::info!(
            "Backloggd window: page {}",
            plan::redact(&devtools::place(url.as_str()))
        );
        return true;
    }
    log::info!(
        "Backloggd window: blocked a page outside Backloggd ({}://{}).",
        url.scheme(),
        url.host_str().unwrap_or("-")
    );
    false
}

/// Loads `url` (an allowed page) and waits until it finished loading.
pub async fn navigate(app: &AppHandle, w: &WebviewWindow, url: &str) -> Result<(), DriveError> {
    let target = Url::parse(url).map_err(|_| DriveError::Window("not a page address"))?;
    if !plan::navigation_allowed(&target) {
        return Err(DriveError::Window("not a Backloggd page"));
    }
    let state = app.state::<BackloggdState>();
    let before = {
        let mut inner = lock(&state.inner);
        inner.blank_ok = false;
        inner.loads
    };
    w.navigate(target)
        .map_err(|_| DriveError::Window("the page did not load"))?;
    let started = std::time::Instant::now();
    while started.elapsed() < LOAD_TIMEOUT {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if lock(&state.inner).loads > before {
            return Ok(());
        }
    }
    Err(DriveError::Window("the page did not finish loading"))
}

/// The window driven by a job, cancelled when [`BackloggdState::generation`] moves on.
pub struct WindowHost {
    pub app: AppHandle,
    pub generation: u64,
    /// The job's days (none for the sign-in watcher, which never stores an attempt).
    pub plans: Vec<super::store::JobPlan>,
}

impl WindowHost {
    fn live(&self) -> Result<WebviewWindow, DriveError> {
        if self.app.state::<BackloggdState>().generation() != self.generation {
            return Err(DriveError::Cancelled);
        }
        window(&self.app).ok_or(DriveError::Cancelled)
    }
}

impl Host for WindowHost {
    async fn script(&self, op: Op, arg: serde_json::Value) -> Result<String, DriveError> {
        let w = self.live()?;
        execute(&w, script::build(op, &arg)).await
    }

    async fn click(&self, at: Point) -> Result<(), DriveError> {
        let w = self.live()?;
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            let mut params = serde_json::json!({ "type": kind, "x": at.x, "y": at.y });
            if kind != "mouseMoved" {
                params["button"] = "left".into();
                params["buttons"] = if kind == "mousePressed" { 1 } else { 0 }.into();
                params["clickCount"] = 1.into();
            }
            devtools_call(&w, "Input.dispatchMouseEvent", params.to_string()).await?;
        }
        Ok(())
    }

    async fn type_text(&self, text: String) -> Result<(), DriveError> {
        let w = self.live()?;
        devtools_call(
            &w,
            "Input.insertText",
            serde_json::json!({ "text": text }).to_string(),
        )
        .await
        .map(|_| ())
    }

    async fn navigate(&self, url: String) -> Result<(), DriveError> {
        let w = self.live()?;
        navigate(&self.app, &w, &url).await?;
        self.live().map(|_| ())
    }

    fn on_allowed_host(&self) -> bool {
        window(&self.app).is_some_and(|w| on_allowed_host(&w))
    }

    async fn sleep(&self, ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    fn still_owed(&self, day: &str) -> bool {
        let Some(plan) = self.plans.iter().find(|p| p.day == day) else {
            return false;
        };
        let state = self.app.state::<crate::state::AppState>();
        let conn = state.db.lock();
        super::store::still_owed(&conn, plan).unwrap_or(false)
    }

    fn persist(&self, day: &str, before: i64, target: i64) -> Result<(), String> {
        if self.app.state::<BackloggdState>().generation() != self.generation {
            return Err("cancelled".into());
        }
        let plan = self.plans.iter().find(|p| p.day == day).ok_or("no job")?;
        let state = self.app.state::<crate::state::AppState>();
        let conn = state.db.lock();
        super::store::begin_attempt(&conn, plan, before, target, crate::types::now_ms())
            .map_err(|e| format!("{e:#}"))
    }
}

/// Runs one page script; its result as JSON text.
#[cfg(windows)]
pub async fn execute(w: &WebviewWindow, source: String) -> Result<String, DriveError> {
    use webview2_com::ExecuteScriptCompletedHandler;
    use windows_core::HSTRING;
    let (tx, rx) = tokio::sync::oneshot::channel();
    w.with_webview(move |webview| {
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            let _ = tx.send(result.map(|_| json).map_err(|_| ()));
            Ok(())
        }));
        // SAFETY: a COM call on this window's live WebView2, on the UI thread (`with_webview`).
        let started = unsafe {
            webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.ExecuteScript(&HSTRING::from(source.as_str()), &handler))
        };
        if started.is_err() {
            log::info!("Backloggd window: a page script could not be started.");
        }
    })
    .map_err(|_| DriveError::Window("its web view is not ready"))?;
    match tokio::time::timeout(SCRIPT_TIMEOUT, rx).await {
        Ok(Ok(Ok(json))) => Ok(json),
        Ok(_) => Err(DriveError::Window("a page script failed")),
        Err(_) => Err(DriveError::Window("a page script did not answer")),
    }
}

/// Calls a DevTools protocol method (only `Input` methods are used).
#[cfg(windows)]
async fn devtools_call(
    w: &WebviewWindow,
    method: &'static str,
    params: String,
) -> Result<String, DriveError> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows_core::HSTRING;
    debug_assert!(method.starts_with("Input."));
    let (tx, rx) = tokio::sync::oneshot::channel();
    w.with_webview(move |webview| {
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
                let _ = tx.send(result.map(|_| json).map_err(|_| ()));
                Ok(())
            }));
        // SAFETY: as in `execute`.
        let _ = unsafe {
            webview.controller().CoreWebView2().and_then(|core| {
                core.CallDevToolsProtocolMethod(
                    &HSTRING::from(method),
                    &HSTRING::from(params.as_str()),
                    &handler,
                )
            })
        };
    })
    .map_err(|_| DriveError::Window("its web view is not ready"))?;
    match tokio::time::timeout(SCRIPT_TIMEOUT, rx).await {
        Ok(Ok(Ok(json))) => Ok(json),
        Ok(_) => Err(DriveError::Window("input was refused")),
        Err(_) => Err(DriveError::Window("input was not answered")),
    }
}

#[cfg(not(windows))]
pub async fn execute(_w: &WebviewWindow, _source: String) -> Result<String, DriveError> {
    Err(DriveError::Window("the Backloggd window needs Windows"))
}

#[cfg(not(windows))]
async fn devtools_call(
    _w: &WebviewWindow,
    _m: &'static str,
    _p: String,
) -> Result<String, DriveError> {
    Err(DriveError::Window("the Backloggd window needs Windows"))
}

/// Locks the WebView2 instance down before any Backloggd page loads.
#[cfg(windows)]
async fn harden(w: &WebviewWindow) -> Result<(), &'static str> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app = w.app_handle().clone();
    w.with_webview(move |webview| {
        let _ = tx.send(harden_webview2(&webview, app));
    })
    .map_err(|_| "its web view is not ready")?;
    rx.await.map_err(|_| "its web view is not ready")?
}

#[cfg(windows)]
fn harden_webview2(
    webview: &tauri::webview::PlatformWebview,
    app: AppHandle,
) -> Result<(), &'static str> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2_18,
        COREWEBVIEW2_PERMISSION_STATE_DENY,
    };
    use webview2_com::{
        take_pwstr, CallDevToolsProtocolMethodCompletedHandler,
        DevToolsProtocolEventReceivedEventHandler, LaunchingExternalUriSchemeEventHandler,
        NavigationStartingEventHandler, PermissionRequestedEventHandler,
    };
    use windows_core::{Interface, HSTRING};
    const OLD_RUNTIME: &str =
        "the Microsoft Edge WebView2 Runtime is too old. Update it and try again";
    // SAFETY: plain COM calls on the live controller of this window, on the UI thread.
    unsafe {
        let controller = webview.controller();
        // The page counts as visible while the window is hidden, so it runs normally.
        controller.SetIsVisible(true).map_err(|_| OLD_RUNTIME)?;
        let core = controller.CoreWebView2().map_err(|_| OLD_RUNTIME)?;
        let core18 = core.cast::<ICoreWebView2_18>().map_err(|_| OLD_RUNTIME)?;
        let mut token = 0i64;
        core18
            .add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|_| OLD_RUNTIME)?;
        let nav_app = app.clone();
        let mut token = 0i64;
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = windows_core::PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    let blank_ok = lock(&nav_app.state::<BackloggdState>().inner).blank_ok;
                    if !plan::native_nav_ok(&uri, blank_ok) {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(|_| OLD_RUNTIME)?;
        let mut token = 0i64;
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut token,
        )
        .map_err(|_| OLD_RUNTIME)?;
        // Diagnostics, as for the sign-in window: console errors and failed requests as host
        // and path only. Best effort.
        let page_log = std::sync::Arc::new(std::sync::Mutex::new(devtools::PageLog::default()));
        for event in devtools::EVENTS {
            let Ok(receiver) = core.GetDevToolsProtocolEventReceiver(&HSTRING::from(event)) else {
                continue;
            };
            let page_log = page_log.clone();
            let mut token = 0i64;
            let _ = receiver.add_DevToolsProtocolEventReceived(
                &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut json = windows_core::PWSTR::null();
                        args.ParameterObjectAsJson(&mut json)?;
                        let json = take_pwstr(json);
                        if let Some(line) = lock(&page_log).line(event, &json) {
                            log::info!("Backloggd page: {}", plan::redact(&line));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        for (method, params) in devtools::DOMAINS {
            let _ = core.CallDevToolsProtocolMethod(
                &HSTRING::from(method),
                &HSTRING::from(params),
                &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(()))),
            );
        }
        let settings = core.Settings().map_err(|_| OLD_RUNTIME)?;
        settings
            .SetAreDefaultContextMenusEnabled(false)
            .map_err(|_| OLD_RUNTIME)?;
        settings
            .cast::<ICoreWebView2Settings3>()
            .and_then(|s| s.SetAreBrowserAcceleratorKeysEnabled(false))
            .map_err(|_| OLD_RUNTIME)?;
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings.SetIsPasswordAutosaveEnabled(false);
            let _ = settings.SetIsGeneralAutofillEnabled(false);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
async fn harden(_w: &WebviewWindow) -> Result<(), &'static str> {
    Err("the Backloggd window needs Windows")
}

/// Deletes the window's profile (sign-in, cookies, cache). False while WebView2 still holds it.
pub fn delete_profile(app: &AppHandle) -> bool {
    if window(app).is_some() {
        return false;
    }
    let Some(dir) = profile_dir(app) else {
        return false;
    };
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    }
}
