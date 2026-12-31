// Store sign-in; one at a time, ended by its result, by cancel or after ten minutes. The renderer
// only ever sees an `AccountStatus`.
// Steam signs in in the user's default browser (OpenID, `steam_openid`), GOG by a pasted address.
// Battle.net and PlayStation use a locked
// down window showing the store's real page, so the password goes only to the store: label
// `signin-<store>`, no capability names it (it can call no command, local protocols answer 403),
// WebView2 InPrivate (refuse to open otherwise), top-level navigation only to the store's https
// sign-in hosts (checked twice), popups, downloads, permissions, app links, devtools and drag and
// drop off, no app script added. Rust always closes the window.

use super::steam_openid::{self, Expected, ReturnReply, SignInError};
use super::{lock, notify, AccountStore};
use crate::state::AppState;
use crate::types::now_ms;
use crate::windows::MAIN;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use url::Url;

pub const FLIGHT_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const LABEL_PREFIX: &str = "signin-";

pub struct Flight {
    pub id: u64,
    pub store: AccountStore,
    pub expected: Option<Expected>,
    pub verifying: bool,
    pub loaded: bool,
    pub generation: u64,
    listener: Option<tauri::async_runtime::JoinHandle<()>>,
    browser_url: Option<Url>,
}

pub fn label(store: AccountStore) -> String {
    format!("{LABEL_PREFIX}{}", store.id())
}

pub fn login_hosts(store: AccountStore) -> &'static [&'static str] {
    match store {
        AccountStore::Steam => &["steamcommunity.com"],
        AccountStore::Gog => &["gog.com", "login.gog.com", "auth.gog.com"],
        AccountStore::Battlenet => &["battle.net", "blizzard.com"],
        AccountStore::Playstation => super::playstation::LOGIN_HOSTS,
        AccountStore::Xbox => &[
            "login.live.com",
            "login.microsoftonline.com",
            "account.live.com",
        ],
        AccountStore::Epic => &["epicgames.com"],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Browser,
    Paste,
    Window,
}

fn method(store: AccountStore) -> Method {
    match store {
        AccountStore::Steam => Method::Browser,
        AccountStore::Gog => Method::Paste,
        _ => Method::Window,
    }
}

fn window_start_url(store: AccountStore) -> Option<Url> {
    super::stores::start_url(store)
}

const CAPTURE_EVERY: Duration = Duration::from_secs(2);

fn browser_url_ok(url: &Url) -> bool {
    let steam = url.scheme() == "https"
        && url.host_str() == Some("steamcommunity.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/openid/login";
    steam || super::gog::is_auth_url(url)
}

pub fn host_allowed(host: &str, hosts: &[&str]) -> bool {
    if host.is_empty()
        || !host.is_ascii()
        || host.ends_with('.')
        || host
            .split('.')
            .any(|l| l.is_empty() || l.starts_with("xn--"))
    {
        return false;
    }
    hosts.iter().any(|allowed| {
        host == *allowed
            || host
                .strip_suffix(allowed)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

pub fn navigation_allowed(url: &Url, hosts: &[&str]) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(url.host(), Some(url::Host::Domain(host)) if host_allowed(host, hosts))
}

pub fn idp_hosts(store: AccountStore) -> &'static [&'static str] {
    match store {
        AccountStore::Battlenet => &[
            "accounts.google.com",
            "www.facebook.com",
            "m.facebook.com",
            "discord.com",
            "steamcommunity.com",
            "accounts.nintendo.com",
            "auth.api.sonyentertainmentnetwork.com",
            "my.account.sony.com",
            "ca.account.sony.com",
            "appleid.apple.com",
            "login.live.com",
            "login.microsoftonline.com",
            "account.live.com",
        ],
        _ => &[],
    }
}

pub fn idp_page(url: &Url, store: AccountStore) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(url.host(), Some(url::Host::Domain(host))
            if !host.split('.').any(|l| l.starts_with("xn--"))
                && idp_hosts(store).contains(&host))
}

pub fn page_allowed(url: &Url, store: AccountStore) -> bool {
    navigation_allowed(url, login_hosts(store)) || idp_page(url, store)
}

pub fn native_nav_ok(uri: &str, store: AccountStore, blank_ok: bool) -> bool {
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    if uri == "about:blank" {
        return blank_ok;
    }
    page_allowed(&url, store)
}

fn blank_ok(app: &AppHandle, id: u64) -> bool {
    lock(&app.state::<AppState>().accounts.flight)
        .as_ref()
        .is_some_and(|f| f.id == id && !f.loaded)
}

fn times_out(flight: Option<&Flight>, id: u64) -> bool {
    flight.is_some_and(|f| f.id == id && !f.verifying)
}

fn take_return(slot: &mut Option<Flight>, id: u64, url: &Url) -> Option<Expected> {
    let flight = slot.as_mut().filter(|f| f.id == id && !f.verifying)?;
    let expected = flight.expected.clone().filter(|e| e.carries_nonce(url))?;
    flight.verifying = true;
    flight.listener.take();
    Some(expected)
}

fn describe(url: &Url) -> String {
    format!("{}://{}", url.scheme(), url.host_str().unwrap_or("-"))
}

fn title(store: AccountStore, host: &str) -> String {
    format!("Sign in to {} – {host}", store.name())
}

pub async fn start(app: &AppHandle, store: AccountStore) -> Result<(), String> {
    let state = app.state::<AppState>();
    let running = lock(&state.accounts.flight)
        .as_ref()
        .map(|f| (f.store, f.browser_url.clone()));
    if let Some((running, browser_url)) = running {
        if running == store {
            if let Some(url) = browser_url {
                if !open_in_browser(&url).await {
                    return Err(
                        SignInError::Window("Windows could not open your web browser.").message(),
                    );
                }
                return Ok(());
            }
            if let Some(window) = app.get_webview_window(&label(store)) {
                let _ = window.unminimize();
                let _ = crate::windows::bring_to_front(&window);
            }
            return Ok(());
        }
        return Err(format!(
            "Finish or cancel the {} sign-in first.",
            running.name()
        ));
    }
    match method(store) {
        Method::Browser => start_browser(app, store).await,
        Method::Paste => start_paste(app, store).await,
        Method::Window => start_window(app, store).await,
    }
}

async fn start_paste(app: &AppHandle, store: AccountStore) -> Result<(), String> {
    let state = app.state::<AppState>();
    let start = super::gog::auth_url();
    let id = reserve(&state, store, None, true)?;
    if let Some(flight) = lock(&state.accounts.flight).as_mut().filter(|f| f.id == id) {
        flight.browser_url = Some(start.clone());
    }
    spawn_timeout(app, id);
    if !open_in_browser(&start).await {
        let e = SignInError::Window("Windows could not open your web browser.");
        finish(app, id, Err(e.clone()));
        return Err(e.message());
    }
    log::info!(
        "{} sign-in opened in the web browser; waiting for the pasted address.",
        store.name()
    );
    notify(app);
    Ok(())
}

fn code_error(e: &super::http::FetchError) -> String {
    match e {
        super::http::FetchError::Rejected => "GOG did not accept that sign-in. Each address works once and only for a few minutes: open GOG's page again, sign in, and paste the new address.".into(),
        other => other.message_for("GOG"),
    }
}

pub async fn submit_code(app: &AppHandle, store: AccountStore, input: &str) -> Result<(), String> {
    if method(store) != Method::Paste {
        return Err(store.unavailable());
    }
    let code = super::gog::parse_pasted(input).map_err(|e| e.message().to_string())?;
    let state = app.state::<AppState>();
    let taken = {
        let mut slot = lock(&state.accounts.flight);
        match slot.as_mut() {
            Some(f) if f.store == store && !f.verifying => {
                f.verifying = true;
                Ok(f.id)
            }
            Some(f) if f.store == store => {
                Err("GameLobbies is already checking a sign-in.".to_string())
            }
            _ => Err(format!("Start the {} sign-in first.", store.name())),
        }
    };
    let id = taken?;
    let endpoints = super::gog::Endpoints::production();
    let result = async {
        let auth = super::http::StoreHttp::new(super::gog::TOKEN_HOSTS, Default::default(), "")?;
        let tokens = super::gog::exchange(&auth, &endpoints, &code).await?;
        let http = super::http::StoreHttp::new(super::gog::API_HOSTS, Default::default(), "")?
            .with_bearer(&tokens.access);
        let account = super::gog::probe(&http, &endpoints).await?;
        Ok::<_, super::http::FetchError>((tokens, account))
    }
    .await;
    let (tokens, account) = match result {
        Ok(found) => found,
        Err(e) => {
            if let Some(f) = lock(&state.accounts.flight).as_mut().filter(|f| f.id == id) {
                f.verifying = false;
            }
            log::info!(
                "{} sign-in: the pasted sign-in was not accepted.",
                store.name()
            );
            return Err(code_error(&e));
        }
    };
    let Some(flight) = end_flight(app, id) else {
        return Err("The sign-in was cancelled meanwhile; nothing was saved.".into());
    };
    let session = super::session::Session::tokens(&tokens, Some(account.clone()), now_ms());
    let saved = save_store_sign_in(app, store, flight.generation, session, Some(account)).await;
    if saved == Saved::Yes {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = super::stores::sync_now(&handle, store).await {
                log::warn!("{} account: {e:#}", store.name());
            }
            notify(&handle);
        });
    }
    Ok(())
}

fn reserve(
    state: &AppState,
    store: AccountStore,
    expected: Option<Expected>,
    loaded: bool,
) -> Result<u64, String> {
    let id = state.accounts.next_flight.fetch_add(1, Ordering::Relaxed) + 1;
    let generation = state.accounts.generation_of(store);
    let mut flight = lock(&state.accounts.flight);
    if flight.is_some() {
        return Err("Another sign-in is open.".into());
    }
    *flight = Some(Flight {
        id,
        store,
        expected,
        verifying: false,
        loaded,
        generation,
        listener: None,
        browser_url: None,
    });
    Ok(id)
}

fn spawn_timeout(app: &AppHandle, id: u64) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FLIGHT_TIMEOUT).await;
        let due = times_out(
            lock(&handle.state::<AppState>().accounts.flight).as_ref(),
            id,
        );
        if due {
            finish(&handle, id, Err(SignInError::TimedOut));
        }
    });
}

async fn open_in_browser(url: &Url) -> bool {
    browser_url_ok(url) && crate::platform::shell_open(url.to_string()).await.is_ok()
}

async fn start_browser(app: &AppHandle, store: AccountStore) -> Result<(), String> {
    let state = app.state::<AppState>();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| "Could not prepare the sign-in (no local port).".to_string())?;
    let port = listener
        .local_addr()
        .map_err(|_| "Could not prepare the sign-in (no local port).".to_string())?
        .port();
    let expected = Expected::new(
        &format!("http://127.0.0.1:{port}"),
        steam_openid::new_nonce(),
    );
    let start = expected.start_url();
    let id = reserve(&state, store, Some(expected), true)?;
    let handle = app.clone();
    let task = tauri::async_runtime::spawn(steam_openid::serve_return(listener, move |url| {
        let app = handle.clone();
        async move { browser_return(&app, id, url).await }
    }));
    match lock(&state.accounts.flight).as_mut() {
        Some(flight) if flight.id == id => {
            flight.listener = Some(task);
            flight.browser_url = Some(start.clone());
        }
        _ => task.abort(),
    }
    spawn_timeout(app, id);
    if !open_in_browser(&start).await {
        let e = SignInError::Window("Windows could not open your web browser.");
        finish(app, id, Err(e.clone()));
        return Err(e.message());
    }
    log::info!(
        "{} sign-in opened in the web browser; waiting on a local port.",
        store.name()
    );
    notify(app);
    Ok(())
}

async fn browser_return(app: &AppHandle, id: u64, url: Url) -> ReturnReply {
    let state = app.state::<AppState>();
    let taken = take_return(&mut lock(&state.accounts.flight), id, &url);
    let Some(expected) = taken else {
        log::info!("Steam sign-in: ignored a request that is not this sign-in's answer.");
        return ReturnReply::Ignored;
    };
    notify(app);
    let result = steam_openid::verify(
        &steam_openid::Endpoint::production(),
        &url,
        &expected,
        now_ms(),
        &state.accounts.seen_nonces,
    )
    .await;
    let reply = match result {
        Err(e) => {
            finish(app, id, Err(e));
            ReturnReply::Failed
        }
        Ok(steam_id) => match end_flight(app, id) {
            None => ReturnReply::Unsaved,
            Some(flight) => {
                page_for(save_sign_in(app, flight.store, flight.generation, &steam_id).await)
            }
        },
    };
    if let Err(e) = crate::windows::focus_main(app) {
        log::warn!("Could not bring GameLobbies forward: {e}");
    }
    reply
}

fn page_for(saved: Saved) -> ReturnReply {
    match saved {
        Saved::Yes => ReturnReply::SignedIn,
        Saved::SignedOut => ReturnReply::Unsaved,
        Saved::Failed => ReturnReply::Failed,
    }
}

async fn start_window(app: &AppHandle, store: AccountStore) -> Result<(), String> {
    let state = app.state::<AppState>();
    let Some(start) = window_start_url(store) else {
        return Err(store.unavailable());
    };
    let id = reserve(&state, store, None, false)?;
    let window = match open_window(app, store, id).await {
        Ok(window) => window,
        Err(e) => {
            finish(app, id, Err(e.clone()));
            return Err(e.message());
        }
    };
    spawn_timeout(app, id);
    if let Some(flight) = lock(&state.accounts.flight).as_mut().filter(|f| f.id == id) {
        flight.loaded = true;
    }
    if let Err(e) = window.navigate(start) {
        log::warn!("Could not load the sign-in page: {e}");
        finish(app, id, Err(SignInError::Window("the page did not load.")));
        return Err(SignInError::Window("the page did not load.").message());
    }
    log::info!("{} sign-in window opened.", store.name());
    let handle = app.clone();
    tauri::async_runtime::spawn(async move { watch_window(&handle, store, id).await });
    notify(app);
    Ok(())
}

#[derive(Debug, Default, Clone, PartialEq)]
struct ProbeGate {
    refused: Option<u64>,
    retry_at: Option<std::time::Instant>,
}

const RETRY_PROBE: Duration = Duration::from_secs(6);

impl ProbeGate {
    fn may_probe(&self, fingerprint: u64, now: std::time::Instant) -> bool {
        self.refused != Some(fingerprint) && self.retry_at.is_none_or(|at| now >= at)
    }

    fn record(&mut self, fingerprint: u64, refused: bool, now: std::time::Instant) {
        if refused {
            self.refused = Some(fingerprint);
            self.retry_at = None;
        } else {
            self.retry_at = Some(now + RETRY_PROBE);
        }
    }
}

async fn watch_window(app: &AppHandle, store: AccountStore, id: u64) {
    let mut gate = ProbeGate::default();
    loop {
        tokio::time::sleep(CAPTURE_EVERY).await;
        let state = app.state::<AppState>();
        let (alive, busy) = match lock(&state.accounts.flight).as_ref() {
            Some(f) if f.id == id => (true, f.verifying),
            _ => (false, false),
        };
        if !alive {
            return;
        }
        let Some(window) = app.get_webview_window(&label(store)) else {
            continue;
        };
        let on_page = window
            .url()
            .is_ok_and(|url| super::stores::signed_in_page(store, &url));
        if busy || !on_page {
            continue;
        }
        let Ok((cookies, user_agent)) = export_cookies(&window, store).await else {
            continue;
        };
        let jar = super::cookies::CookieJar::new(super::stores::cookie_domains(store), cookies);
        let fingerprint = jar_fingerprint(&jar);
        if jar.cookies().is_empty() || !gate.may_probe(fingerprint, std::time::Instant::now()) {
            continue;
        }
        let http =
            match super::http::StoreHttp::new(super::stores::api_hosts(store), jar, &user_agent) {
                Ok(http) => http,
                Err(_) => continue,
            };
        match super::stores::probe(store, &http).await {
            Ok(account) => {
                let Some(flight) = end_flight(app, id) else {
                    return;
                };
                let session = super::session::Session::cookies(
                    &http.cookies(),
                    http.user_agent(),
                    account.clone(),
                    now_ms(),
                );
                let saved =
                    save_store_sign_in(app, store, flight.generation, session, account).await;
                if saved == Saved::Yes {
                    let handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = super::stores::sync_now(&handle, store).await {
                            log::warn!("{} account: {e:#}", store.name());
                        }
                        notify(&handle);
                    });
                }
                if let Err(e) = crate::windows::focus_main(app) {
                    log::warn!("Could not bring GameLobbies forward: {e}");
                }
                return;
            }
            Err(super::http::FetchError::Rejected) => {
                gate.record(fingerprint, true, std::time::Instant::now())
            }
            Err(e) => {
                gate.record(fingerprint, false, std::time::Instant::now());
                log::info!(
                    "{} sign-in: the store could not be checked yet ({}).",
                    store.name(),
                    e.message_for(store.name())
                )
            }
        }
    }
}

fn jar_fingerprint(jar: &super::cookies::CookieJar) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for cookie in jar.cookies() {
        (&cookie.name, &cookie.domain, &cookie.path, &cookie.value).hash(&mut hasher);
    }
    hasher.finish()
}

async fn save_store_sign_in(
    app: &AppHandle,
    store: AccountStore,
    generation: u64,
    session: super::session::Session,
    account: Option<String>,
) -> Saved {
    let state = app.state::<AppState>();
    let saved = {
        let _guard = state.scan_lock.lock().await;
        if still_wanted(generation, state.accounts.generation_of(store)) {
            let conn = state.db.lock();
            Some(
                super::stores::forget_achievements(&state, &conn, store)
                    .and_then(|_| super::session::save(&conn, store, &session))
                    .and_then(|_| super::clear_mode(&conn, store))
                    .and_then(|_| reset_sync(&conn, store)),
            )
        } else {
            None
        }
    };
    let outcome = match saved {
        None => {
            state.accounts.set_notice(
                store,
                false,
                "You signed out while the sign-in was being checked; nothing was saved.".into(),
            );
            Saved::SignedOut
        }
        Some(Ok(())) => {
            log::info!("{} sign-in finished.", store.name());
            state.accounts.set_notice(
                store,
                true,
                match &account {
                    Some(name) => format!("Signed in to {} as {name}.", store.name()),
                    None => format!("Signed in to {}.", store.name()),
                },
            );
            Saved::Yes
        }
        Some(Err(e)) => {
            log::error!("Could not save the {} sign-in: {e:#}", store.name());
            state.accounts.set_notice(
                store,
                false,
                "The sign-in worked but could not be saved (Windows secure storage).".into(),
            );
            Saved::Failed
        }
    };
    notify(app);
    outcome
}

fn reset_sync(conn: &rusqlite::Connection, store: AccountStore) -> anyhow::Result<()> {
    let mut account = super::load_account(conn, store)?;
    if let Some(sync) = account.sync.as_mut() {
        sync.attempted_at = 0;
        sync.next_at = 0;
        sync.failures = 0;
        sync.status = None;
    }
    super::save_account(conn, store, &account)
}

#[cfg(windows)]
async fn export_cookies(
    window: &WebviewWindow,
    store: AccountStore,
) -> Result<(Vec<super::cookies::StoredCookie>, String), SignInError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let urls = super::stores::cookie_urls(store);
    let allowed = super::stores::cookie_domains(store);
    window
        .with_webview(move |webview| read_webview_cookies(&webview, urls, allowed, tx))
        .map_err(|_| SignInError::Window("its web view is not ready."))?;
    rx.await
        .map_err(|_| SignInError::Window("its web view is not ready."))?
}

#[cfg(not(windows))]
async fn export_cookies(
    _window: &WebviewWindow,
    _store: AccountStore,
) -> Result<(Vec<super::cookies::StoredCookie>, String), SignInError> {
    Err(SignInError::Window("sign-in windows need Windows."))
}

type CookieReply = Result<(Vec<super::cookies::StoredCookie>, String), SignInError>;

#[cfg(windows)]
fn read_webview_cookies(
    webview: &tauri::webview::PlatformWebview,
    urls: Vec<String>,
    allowed: &'static [&'static str],
    tx: tokio::sync::oneshot::Sender<CookieReply>,
) {
    use std::sync::{Arc, Mutex};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2CookieList, ICoreWebView2Settings2, ICoreWebView2_2,
    };
    use webview2_com::{take_pwstr, GetCookiesCompletedHandler};
    use windows_core::{Interface, HSTRING, PWSTR};
    const FAILED: SignInError = SignInError::Window("its cookies could not be read.");
    // SAFETY: COM calls on this window's live WebView2, on the UI thread (`with_webview`).
    let start = unsafe {
        (|| -> windows_core::Result<(ICoreWebView2_2, String)> {
            let core = webview.controller().CoreWebView2()?;
            let mut agent = PWSTR::null();
            core.Settings()?
                .cast::<ICoreWebView2Settings2>()?
                .UserAgent(&mut agent)?;
            Ok((core.cast::<ICoreWebView2_2>()?, take_pwstr(agent)))
        })()
    };
    let Ok((core, user_agent)) = start else {
        let _ = tx.send(Err(FAILED));
        return;
    };
    let Ok(manager) = (unsafe { core.CookieManager() }) else {
        let _ = tx.send(Err(FAILED));
        return;
    };
    struct Pending {
        left: usize,
        cookies: Vec<Vec<super::cookies::StoredCookie>>,
        failed: bool,
        tx: Option<tokio::sync::oneshot::Sender<CookieReply>>,
        user_agent: String,
    }
    let pending = Arc::new(Mutex::new(Pending {
        left: urls.len(),
        cookies: Vec::new(),
        failed: false,
        tx: Some(tx),
        user_agent,
    }));
    let read_list = |list: &ICoreWebView2CookieList| -> windows_core::Result<Vec<super::cookies::StoredCookie>> {
        let mut out = Vec::new();
        // SAFETY: as above.
        unsafe {
            let mut count = 0u32;
            list.Count(&mut count)?;
            for i in 0..count.min(super::cookies::MAX_COOKIES as u32) {
                let c = list.GetValueAtIndex(i)?;
                let text = |get: &dyn Fn(*mut PWSTR) -> windows_core::Result<()>| -> windows_core::Result<String> {
                    let mut value = PWSTR::null();
                    get(&mut value)?;
                    Ok(take_pwstr(value))
                };
                let name = text(&|p| c.Name(p))?;
                let value = text(&|p| c.Value(p))?;
                let domain = text(&|p| c.Domain(p))?;
                let path = text(&|p| c.Path(p))?;
                let mut secure = windows_core::BOOL::default();
                let mut http_only = windows_core::BOOL::default();
                let mut session = windows_core::BOOL::default();
                let mut expires = 0f64;
                c.IsSecure(&mut secure)?;
                c.IsHttpOnly(&mut http_only)?;
                c.IsSession(&mut session)?;
                c.Expires(&mut expires)?;
                let expires = (!session.as_bool() && expires.is_finite() && expires > 0.0)
                    .then_some(expires as i64);
                if let Some(cookie) = super::cookies::StoredCookie::from_webview(
                    &name,
                    &value,
                    &domain,
                    &path,
                    secure.as_bool(),
                    http_only.as_bool(),
                    expires,
                    allowed,
                ) {
                    out.push(cookie);
                }
            }
        }
        Ok(out)
    };
    for url in &urls {
        let shared = pending.clone();
        let uri = HSTRING::from(url.as_str());
        let handler = GetCookiesCompletedHandler::create(Box::new(move |result, list| {
            let mut p = super::lock(&shared);
            match (result, list) {
                (Ok(()), Some(list)) => match read_list(&list) {
                    Ok(found) => p.cookies.push(found),
                    Err(_) => p.failed = true,
                },
                _ => p.failed = true,
            }
            p.left -= 1;
            if p.left == 0 {
                if let Some(tx) = p.tx.take() {
                    let reply = if p.failed {
                        Err(FAILED)
                    } else {
                        Ok((
                            super::cookies::merge(std::mem::take(&mut p.cookies)),
                            p.user_agent.clone(),
                        ))
                    };
                    let _ = tx.send(reply);
                }
            }
            Ok(())
        }));
        // SAFETY: as above.
        if unsafe { manager.GetCookies(&uri, &handler) }.is_err() {
            let mut p = super::lock(&pending);
            p.failed = true;
            p.left -= 1;
            if p.left == 0 {
                if let Some(tx) = p.tx.take() {
                    let _ = tx.send(Err(FAILED));
                }
            }
        }
    }
}

async fn open_window(
    app: &AppHandle,
    store: AccountStore,
    id: u64,
) -> Result<WebviewWindow, SignInError> {
    let main = app
        .get_webview_window(MAIN)
        .ok_or(SignInError::Window("the main window is closed."))?;
    if let Some(old) = app.get_webview_window(&label(store)) {
        let _ = old.destroy();
    }
    let blank = Url::parse("about:blank").expect("valid URL");
    let hosts = login_hosts(store);
    let nav_app = app.clone();
    let window = WebviewWindowBuilder::new(app, label(store), WebviewUrl::External(blank))
        .title(title(store, hosts[0]))
        .inner_size(520.0, 720.0)
        .min_inner_size(400.0, 520.0)
        .center()
        .parent(&main)
        .map_err(|_| SignInError::Window("it could not be attached to GameLobbies."))?
        .incognito(true)
        .devtools(false)
        .disable_drag_drop_handler()
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_navigation(move |url| guard(&nav_app, id, store, url))
        .on_page_load(move |window, payload| {
            if let Some(host) = payload.url().host_str() {
                if payload.event() == PageLoadEvent::Started
                    || payload.event() == PageLoadEvent::Finished
                {
                    let _ = window.set_title(&title(store, host));
                }
            }
        })
        .build()
        .map_err(|e| {
            log::warn!("Could not create the sign-in window: {e}");
            SignInError::Window("Windows refused to create it.")
        })?;
    let closed = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            window_closed(&closed, id);
        }
    });
    if let Err(e) = harden(&window, app, id, store).await {
        let _ = window.destroy();
        return Err(e);
    }
    Ok(window)
}

fn guard(app: &AppHandle, id: u64, store: AccountStore, url: &Url) -> bool {
    if url.as_str() == "about:blank" {
        return blank_ok(app, id);
    }
    if page_allowed(url, store) {
        log::info!(
            "{} sign-in window: page {}",
            store.name(),
            super::devtools::place(url.as_str())
        );
        return true;
    }
    log::info!(
        "{} sign-in window: blocked a page outside the sign-in hosts ({}).",
        store.name(),
        describe(url)
    );
    false
}

fn window_closed(app: &AppHandle, id: u64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let verifying = lock(&app.state::<AppState>().accounts.flight)
            .as_ref()
            .is_some_and(|f| f.id == id && f.verifying);
        if !verifying {
            finish(&app, id, Err(SignInError::Cancelled));
        }
    });
}

pub fn cancel(app: &AppHandle) {
    let id = lock(&app.state::<AppState>().accounts.flight)
        .as_ref()
        .map(|f| f.id);
    if let Some(id) = id {
        finish(app, id, Err(SignInError::Cancelled));
    }
}

pub fn cancel_store(app: &AppHandle, store: AccountStore) {
    let id = lock(&app.state::<AppState>().accounts.flight)
        .as_ref()
        .filter(|f| f.store == store)
        .map(|f| f.id);
    if let Some(id) = id {
        finish(app, id, Err(SignInError::Cancelled));
    }
}

fn finish(app: &AppHandle, id: u64, result: Result<String, SignInError>) {
    let state = app.state::<AppState>();
    let Some(flight) = end_flight(app, id) else {
        return;
    };
    let store = flight.store;
    match result {
        Ok(steam_id) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                save_sign_in(&app, store, flight.generation, &steam_id).await;
            });
            return;
        }
        Err(e) => {
            let message = e.message();
            if e == SignInError::Cancelled {
                log::info!("{} sign-in cancelled.", store.name());
            } else {
                log::warn!("{} sign-in failed: {message}", store.name());
            }
            state.accounts.set_notice(store, false, message);
        }
    }
    notify(app);
}

fn end_flight(app: &AppHandle, id: u64) -> Option<Flight> {
    let state = app.state::<AppState>();
    let flight = {
        let mut slot = lock(&state.accounts.flight);
        match slot.as_ref() {
            Some(f) if f.id == id => slot.take(),
            _ => None,
        }
    }?;
    if let Some(listener) = &flight.listener {
        listener.abort();
    }
    if let Some(window) = app.get_webview_window(&label(flight.store)) {
        let _ = window.destroy();
    }
    Some(flight)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    Yes,
    SignedOut,
    Failed,
}

fn still_wanted(generation: u64, current: u64) -> bool {
    generation == current
}

async fn save_sign_in(
    app: &AppHandle,
    store: AccountStore,
    generation: u64,
    steam_id: &str,
) -> Saved {
    let state = app.state::<AppState>();
    let saved = {
        let _guard = state.scan_lock.lock().await;
        if still_wanted(
            generation,
            state.accounts.steam_generation.load(Ordering::SeqCst),
        ) {
            Some(signed_in(&state, steam_id))
        } else {
            None
        }
    };
    let outcome = match &saved {
        None => Saved::SignedOut,
        Some(Ok(_)) => Saved::Yes,
        Some(Err(_)) => Saved::Failed,
    };
    match saved {
        None => {
            log::info!("{} sign-in discarded: signed out meanwhile.", store.name());
            state.accounts.set_notice(
                store,
                false,
                "You signed out while the sign-in was being checked; nothing was saved.".into(),
            );
        }
        Some(Ok(key_set)) => {
            log::info!("{} sign-in finished.", store.name());
            state.accounts.set_notice(
                store,
                true,
                if key_set {
                    "Signed in to Steam.".into()
                } else {
                    "Signed in to Steam. Add a free Steam Web API key to list the games you own."
                        .into()
                },
            );
            if key_set {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::steam_owned::sync_now(&app).await {
                        log::warn!("Steam owned games: {e:#}");
                    }
                    notify(&app);
                });
            }
        }
        Some(Err(e)) => {
            log::error!("Could not save the Steam sign-in: {e:#}");
            state.accounts.set_notice(
                store,
                false,
                "The sign-in worked but could not be saved (Windows secure storage).".into(),
            );
        }
    }
    notify(app);
    outcome
}

fn signed_in(state: &AppState, steam_id: &str) -> anyhow::Result<bool> {
    let old = crate::secrets::get_steam_owned_steam_id(state)?;
    let changed = prepare_for_account(&mut state.db.lock(), old.as_deref(), steam_id)?;
    if changed {
        log::info!("Steam sign-in: another account than before; its owned games were removed.");
    }
    crate::secrets::set_steam_owned_credentials(state, "", steam_id)?;
    crate::secrets::has_steam_owned_key(state)
}

pub(crate) fn prepare_for_account(
    conn: &mut rusqlite::Connection,
    old: Option<&str>,
    new: &str,
) -> anyhow::Result<bool> {
    let changed = old.is_some_and(|old| old != new);
    if changed {
        crate::steam_owned::undo(conn)?;
    }
    super::resume_steam_import(conn)?;
    let mut import = crate::steam_owned::load_import_state(conn)?;
    import.attempted_at = 0;
    import.status = None;
    crate::steam_owned::save_import_state(conn, &import)?;
    Ok(changed)
}

#[cfg(windows)]
async fn harden(
    window: &WebviewWindow,
    app: &AppHandle,
    id: u64,
    store: AccountStore,
) -> Result<(), SignInError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app = app.clone();
    window
        .with_webview(move |webview| {
            let _ = tx.send(harden_webview2(&webview, app, id, store));
        })
        .map_err(|_| SignInError::Window("its web view is not ready."))?;
    rx.await
        .map_err(|_| SignInError::Window("its web view is not ready."))?
}

#[cfg(windows)]
fn harden_webview2(
    webview: &tauri::webview::PlatformWebview,
    app: AppHandle,
    id: u64,
    store: AccountStore,
) -> Result<(), SignInError> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2_13, ICoreWebView2_18,
        COREWEBVIEW2_PERMISSION_STATE_DENY,
    };
    use webview2_com::{
        take_pwstr, CallDevToolsProtocolMethodCompletedHandler,
        DevToolsProtocolEventReceivedEventHandler, LaunchingExternalUriSchemeEventHandler,
        NavigationStartingEventHandler, PermissionRequestedEventHandler,
    };
    use windows_core::{Interface, HSTRING};
    const OLD_RUNTIME: SignInError = SignInError::Window(
        "the Microsoft Edge WebView2 Runtime is too old for a private sign-in window. Update it and try again.",
    );
    // SAFETY: plain COM calls on this window's live controller, on the UI thread.
    unsafe {
        let core = webview
            .controller()
            .CoreWebView2()
            .map_err(|_| OLD_RUNTIME)?;
        let profile = core
            .cast::<ICoreWebView2_13>()
            .and_then(|v| v.Profile())
            .map_err(|_| OLD_RUNTIME)?;
        let mut private = windows_core::BOOL::default();
        profile
            .IsInPrivateModeEnabled(&mut private)
            .map_err(|_| OLD_RUNTIME)?;
        if !private.as_bool() {
            return Err(OLD_RUNTIME);
        }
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
        let mut token = 0i64;
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = windows_core::PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    if !native_nav_ok(&uri, store, blank_ok(&app, id)) {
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
        let page_log =
            std::sync::Arc::new(std::sync::Mutex::new(super::devtools::PageLog::default()));
        for event in super::devtools::EVENTS {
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
                            log::info!("{} sign-in page: {line}", store.name());
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }
        for (method, params) in super::devtools::DOMAINS {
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
async fn harden(
    _window: &WebviewWindow,
    _app: &AppHandle,
    _id: u64,
    _store: AccountStore,
) -> Result<(), SignInError> {
    Err(SignInError::Window("sign-in windows need Windows."))
}

#[cfg(test)]
#[path = "signin.tests.rs"]
mod tests;
