//! Window creation with navigation guards: the webviews may only show the app's own
//! pages; allow-listed external links open in the default browser instead.

use crate::tray::StartMode;
use tauri::webview::Color;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

pub const MAIN: &str = "main";

/// Whether a webview may use the app's commands and local protocols: only GameLobbies's own
/// window. Sign-in windows (`signin-<store>`) show remote store pages and get neither.
pub fn is_main_label(label: &str) -> bool {
    label == MAIN
}

/// Refuses a command that was not called from the main window. The command ACL (capabilities)
/// already keeps other webviews out; this is the second check, used by every accounts and setup
/// command and, through the invoke handler in `lib.rs`, by every other command.
pub fn require_main<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<(), String> {
    if is_main_label(window.label()) {
        Ok(())
    } else {
        Err(NOT_MAIN.into())
    }
}

/// The error for a command called from another webview.
pub const NOT_MAIN: &str = "This window may not use GameLobbies's commands.";

/// The `403` a local protocol (`lobby-cover`, `lobby-shot`) returns to any webview but `main`.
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
    // Steam Web API key page, privacy settings and account page (owned-games setup).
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
    // Wikipedia articles, Wikidata items, Commons file pages and licence deeds (credits).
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

/// The user guide, the only page of github.com that the app's links may open (any section of
/// it). Exact path, no query: the rest of github.com stays closed.
pub const USER_GUIDE: &str = concat!(
    "https://github.com/",
    github_repo!(),
    "/blob/main/docs/USER-GUIDE.md"
);
/// The same page under the repository's name before the rename (GitHub redirects it).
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

/// Shows Settings, which lives inside the main window: brings that window to the front and
/// tells it with a `settings:open` event (payload: one of [`SETTINGS_SECTIONS`], or null for the
/// page last shown). Does nothing when the main window is gone; the request comes from it.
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

/// Brings the main window to the front: shown, unminimized and focused. Used when a second
/// copy of GameLobbies is started. Creates the window if it has been closed.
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

/// Makes `window` the foreground window. Use this instead of `WebviewWindow::set_focus`.
///
/// On Windows, tao's `set_focus` falls back to a synthesized Alt press and release when
/// `SetForegroundWindow` is refused, which happens whenever another process holds the foreground
/// (a second copy started from a shortcut, often a tray click). The Alt release reaches the window
/// as `SC_KEYMENU` and puts it into invisible system-menu mode, so the next click, typically the
/// title bar's close button, is swallowed. Here the fallback joins the foreground thread's input
/// state instead, and synthesizes no input.
///
/// Runs on the main thread, after the `show`/`unminimize` calls queued before it.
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
        // SAFETY: plain user32 calls on a window handle owned by this thread; every result is
        // checked, and the input attachment is always undone.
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
mod tests {
    use super::*;

    #[test]
    fn only_the_main_page_is_an_app_page() {
        let page = |u: &str| is_app_page(&Url::parse(u).unwrap());
        assert!(page("http://tauri.localhost/index.html"));
        assert!(page("http://tauri.localhost/"));
        // Settings is part of the main window now; its old page no longer exists.
        assert!(!page("http://tauri.localhost/settings.html"));
        assert!(!page("https://example.com/index.html"));
    }

    /// Object.prototype is frozen in GameLobbies's own window by its first script (before any app
    /// code), not by Tauri's app-wide `freezePrototype`, which would also freeze it inside the
    /// store sign-in pages.
    #[test]
    fn the_prototype_freeze_runs_first_in_the_main_window_only() {
        let html = include_str!("../../src/renderer/index.html");
        let freeze = html
            .find(r#"<script src="/freeze-prototype.js"></script>"#)
            .unwrap();
        assert!(freeze < html.find("<script type=\"module\"").unwrap());
        assert!(freeze < html.find("</head>").unwrap());
        let script = include_str!("../../src/renderer/public/freeze-prototype.js");
        assert!(script
            .lines()
            .any(|l| l.trim() == "Object.freeze(Object.prototype)"));
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["security"]["freezePrototype"], false);
        // The page's CSP allows only its own scripts, so the file loads and nothing inline does.
        let csp = config["app"]["security"]["csp"].as_str().unwrap();
        assert!(csp.contains("script-src 'self';"));
    }

    #[test]
    fn only_the_main_window_is_trusted() {
        assert!(is_main_label("main"));
        for label in ["signin-steam", "signin-gog", "Main", "main ", ""] {
            assert!(!is_main_label(label), "{label}");
        }
        assert_eq!(forbidden_response().status(), 403);
    }

    /// tao's `set_focus` can synthesize an Alt press that swallows the next click (see
    /// [`bring_to_front`]); no window in the app is focused through it.
    #[test]
    fn windows_are_brought_to_the_front_without_tao_set_focus() {
        let sources = [
            ("windows.rs", include_str!("windows.rs")),
            ("tray.rs", include_str!("tray.rs")),
            ("lib.rs", include_str!("lib.rs")),
            ("commands.rs", include_str!("commands.rs")),
            ("updater.rs", include_str!("updater.rs")),
            ("accounts/signin.rs", include_str!("accounts/signin.rs")),
        ];
        let call = concat!(".set_", "focus()");
        for (name, source) in sources {
            let code = source.split("#[cfg(test)]").next().unwrap();
            let calls = code.matches(call).count();
            let allowed = if name == "windows.rs" { 1 } else { 0 };
            assert_eq!(calls, allowed, "{name}");
        }
        let helper = &include_str!("windows.rs")[include_str!("windows.rs")
            .find("pub fn bring_to_front")
            .unwrap()..];
        let windows_branch = &helper[..helper.find("#[cfg(not(windows))]").unwrap()];
        assert!(!windows_branch.contains(call));
        assert!(!include_str!("windows.rs").contains(concat!("Send", "Input")));
    }

    #[test]
    fn settings_sections_include_the_api_keys_tab() {
        assert!(SETTINGS_SECTIONS.contains(&"api-keys"));
        assert!(SETTINGS_SECTIONS.contains(&"accounts"));
        assert!(!SETTINGS_SECTIONS.contains(&"libraries"));
    }

    #[test]
    fn wikimedia_credit_links_open_only_on_their_exact_hosts() {
        let ok = |u: &str| is_allowed_external(&Url::parse(u).unwrap());
        assert!(ok("https://en.wikipedia.org/wiki/Half-Life_2"));
        assert!(ok("https://www.wikidata.org/wiki/Q193581"));
        assert!(ok(
            "https://commons.wikimedia.org/wiki/File:Half-Life_2_text_logo.svg"
        ));
        assert!(ok("https://creativecommons.org/licenses/by-sa/4.0/"));
        for bad in [
            "http://en.wikipedia.org/wiki/Doom",
            "https://de.wikipedia.org/wiki/Doom",
            "https://en.wikipedia.org.evil.example/wiki/Doom",
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/X.png",
            "https://query.wikidata.org/sparql?query=x",
            "https://user@commons.wikimedia.org/wiki/File:X.png",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    fn only_the_user_guide_opens_on_github() {
        let ok = |u: &str| is_allowed_external(&Url::parse(u).unwrap());
        assert!(ok(USER_GUIDE));
        assert_eq!(
            USER_GUIDE,
            "https://github.com/m72b/GameLobbies/blob/main/docs/USER-GUIDE.md"
        );
        assert!(ok(&format!("{USER_GUIDE}#launch-options-on-a-launcher")));
        // The renderer's link (src/shared/routes.ts) is to this page.
        let routes = include_str!("../../src/shared/routes.ts");
        assert!(routes.contains(&format!("'{USER_GUIDE}#launch-options'")));
        // The page under the repository's old name still opens (GitHub redirects it).
        assert!(ok(
            "https://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md#launch-options"
        ));
        assert!(ok("https://www.steamgriddb.com/profile/preferences/api"));
        for bad in [
            "https://github.com/m72b/GameLobbies",
            "https://github.com/m72b/GameLobbies/blob/main/docs/USER-GUIDE.md?x=1",
            "https://github.com/m72b/GameLobbies/blob/main/README.md",
            "https://github.com/m72b/GameLobby",
            "https://github.com/evil/repo/blob/main/docs/USER-GUIDE.md",
            "https://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md?x=1",
            "https://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md/../../x",
            "http://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
            "https://user@github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
            "https://github.com:444/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
            "https://github.com.evil.example/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
            "https://raw.githubusercontent.com/m72b/GameLobby/main/docs/USER-GUIDE.md",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    fn retroachievements_pages_open_in_the_browser() {
        let ok = |u: &str| is_allowed_external(&Url::parse(u).unwrap());
        assert!(ok("https://retroachievements.org/game/1"));
        assert!(ok("https://retroachievements.org/controlpanel.php"));
        assert!(ok(
            "https://api-docs.retroachievements.org/getting-started.html"
        ));
        for bad in [
            "http://retroachievements.org/game/1",
            "https://media.retroachievements.org/Badge/1.png",
            "https://retroachievements.org.evil.example/game/1",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }
}
