// Window creation with navigation guards: webviews may only show the app's own pages; allow-listed
// external links open in the default browser instead.
// Only `main` may use the app's commands and local protocols (`require_main`, a second check behind
// the command ACL); sign-in windows (`signin-<store>`) show remote store pages and get neither.
// `focus_foreground` joins the foreground thread's input state and synthesizes no input (tao's
// `set_focus` fallback sends an Alt press that swallows the next click).

use crate::tray::StartMode;
use tauri::webview::Color;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

pub const MAIN: &str = "main";

pub fn is_main_label(label: &str) -> bool {
    label == MAIN
}

pub fn require_main<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<(), String> {
    if is_main_label(window.label()) {
        Ok(())
    } else {
        Err(NOT_MAIN.into())
    }
}

pub const NOT_MAIN: &str = "This window may not use GameLobbies's commands.";

pub fn forbidden_response() -> tauri::http::Response<std::borrow::Cow<'static, [u8]>> {
    tauri::http::Response::builder()
        .status(tauri::http::StatusCode::FORBIDDEN)
        .body(std::borrow::Cow::Borrowed(&b"Forbidden"[..]))
        .unwrap()
}
const PAGES: [&str; 2] = ["/", "/index.html"];
const EXTERNAL_HOSTS: [&str; 17] = [
    "retroachievements.org",
    "api-docs.retroachievements.org",
    "playnite.link",
    "steamcommunity.com",
    "store.steampowered.com",
    "steamgriddb.com",
    "www.steamgriddb.com",
    "dev.twitch.tv",
    "api-docs.igdb.com",
    "igdb.com",
    "www.igdb.com",
    "howlongtobeat.com",
    "backloggd.com",
    "en.wikipedia.org",
    "www.wikidata.org",
    "commons.wikimedia.org",
    "creativecommons.org",
];

fn is_app_page(url: &Url) -> bool {
    let local = match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => {
            url.host_str() == Some("tauri.localhost")
                || (tauri::is_dev()
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
                    && url.port() == Some(5173))
        }
        _ => false,
    };
    local && PAGES.contains(&url.path())
}

pub const USER_GUIDE: &str = concat!(
    "https://github.com/",
    github_repo!(),
    "/blob/main/docs/USER-GUIDE.md"
);
const LEGACY_USER_GUIDE: &str = concat!(
    "https://github.com/",
    legacy_github_repo!(),
    "/blob/main/docs/USER-GUIDE.md"
);

fn is_allowed_external(url: &Url) -> bool {
    let plain = url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none();
    let host = url.host_str().map(str::to_lowercase);
    let listed = host.as_deref().is_some_and(|h| EXTERNAL_HOSTS.contains(&h));
    let guide = host.as_deref() == Some("github.com")
        && url.query().is_none()
        && [USER_GUIDE, LEGACY_USER_GUIDE]
            .iter()
            .any(|page| Some(url.path()) == Url::parse(page).ok().as_ref().map(Url::path));
    plain && (listed || guide)
}

fn open_if_allowed_external(url: &Url) {
    if is_allowed_external(url) {
        let target = url.to_string();
        tauri::async_runtime::spawn(async move {
            let _ = crate::platform::shell_open(target).await;
        });
    }
}

pub const SETTINGS_SECTIONS: [&str; 5] =
    ["updates", "cover-art", "metadata", "api-keys", "accounts"];

pub fn create(app: &AppHandle, mode: StartMode) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .visible(mode != StartMode::Hidden)
        .title("GameLobbies")
        .inner_size(1440.0, 900.0)
        .min_inner_size(800.0, 600.0)
        .decorations(false)
        .background_color(Color(16, 17, 19, 255))
        .on_navigation(|url| {
            if url.as_str() == "about:blank" || is_app_page(url) {
                return true;
            }
            open_if_allowed_external(url);
            false
        })
        .build()?;
    if mode == StartMode::Minimized {
        window.minimize()?;
    }
    if mode != StartMode::Show {
        crate::idle::sleep(app);
    }
    Ok(())
}

pub fn open_settings_at(app: &AppHandle, section: Option<&str>) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(MAIN) else {
        return Ok(());
    };
    crate::idle::wake(app);
    let _ = window.show();
    let _ = window.unminimize();
    bring_to_front(&window)?;
    crate::tray::announce_if_pending(app);
    app.emit_to(MAIN, "settings:open", section)
}

pub fn focus_main(app: &AppHandle) -> tauri::Result<()> {
    match app.get_webview_window(MAIN) {
        Some(window) => {
            crate::idle::wake(app);
            window.show()?;
            if window.is_minimized().unwrap_or(false) {
                window.unminimize()?;
            }
            bring_to_front(&window)?;
            crate::tray::announce_if_pending(app);
            Ok(())
        }
        None => create(app, StartMode::Show),
    }
}

pub fn bring_to_front<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        let target = window.clone();
        window.run_on_main_thread(move || {
            if let Ok(hwnd) = target.hwnd() {
                foreground::bring_to_front(hwnd.0);
            }
        })
    }
    #[cfg(not(windows))]
    {
        window.set_focus()
    }
}

#[cfg(windows)]
mod foreground {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
        SetForegroundWindow,
    };

    pub fn bring_to_front(hwnd: *mut core::ffi::c_void) {
        // SAFETY: plain user32 calls on a window handle of this thread; the attachment is always undone.
        unsafe {
            if hwnd.is_null() || IsWindowVisible(hwnd) == 0 {
                return;
            }
            let current = GetForegroundWindow();
            if current == hwnd || SetForegroundWindow(hwnd) != 0 {
                return;
            }
            let own = GetCurrentThreadId();
            let other = if current.is_null() {
                0
            } else {
                GetWindowThreadProcessId(current, std::ptr::null_mut())
            };
            let attached = other != 0 && other != own && AttachThreadInput(own, other, 1) != 0;
            BringWindowToTop(hwnd);
            if SetForegroundWindow(hwnd) == 0 {
                log::info!("Windows did not let GameLobbies come to the front.");
            }
            if attached {
                AttachThreadInput(own, other, 0);
            }
        }
    }
}

#[cfg(test)]
#[path = "windows.tests.rs"]
mod tests;
