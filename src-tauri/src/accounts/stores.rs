// The store accounts synced from Rust (GOG, Battle.net, PlayStation): hosts, the probe that decides whether a
// session works, and syncing (scans, "Sync now", after sign-in).
// A sync loads the sealed session, fetches with `StoreHttp` (host allowlist, redirect policy, caps,
// pacing), applies the result and seals the session again. It runs under the scan lock, so the
// library is never written twice at once.

use super::apply::{self, FetchOutcome};
use super::http::{FetchError, StoreHttp};
use super::session::{self, Session};
use super::{battlenet, gog, playstation, AccountMode, AccountStore, SyncStatus};
use crate::state::AppState;
use crate::types::now_ms;
use anyhow::Result;
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

pub const SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const REFRESH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const FETCH_MARGIN: std::time::Duration = std::time::Duration::from_secs(60);
const TOKEN_MARGIN_MS: i64 = 5 * 60 * 1000;

pub const SYNCED_STORES: [AccountStore; 3] = [
    AccountStore::Gog,
    AccountStore::Battlenet,
    AccountStore::Playstation,
];

pub fn is_synced_store(store: AccountStore) -> bool {
    SYNCED_STORES.contains(&store)
}

pub fn api_hosts(store: AccountStore) -> &'static [&'static str] {
    match store {
        AccountStore::Gog => gog::API_HOSTS,
        AccountStore::Battlenet => battlenet::API_HOSTS,
        AccountStore::Playstation => playstation::API_HOSTS,
        _ => &[],
    }
}

pub fn cookie_urls(store: AccountStore) -> Vec<String> {
    let requests: &[&str] = match store {
        AccountStore::Battlenet => &[
            "https://account.battle.net/api/games-and-subs",
            "https://account.battle.net/api/classic-games",
        ],
        AccountStore::Playstation => &[playstation::GRAPHQL_URL],
        _ => return Vec::new(),
    };
    let mut urls: Vec<String> = api_hosts(store)
        .iter()
        .map(|host| format!("https://{host}/"))
        .collect();
    urls.extend(requests.iter().map(|u| u.to_string()));
    urls
}

pub fn cookie_domains(store: AccountStore) -> &'static [&'static str] {
    match store {
        AccountStore::Battlenet => battlenet::COOKIE_DOMAINS,
        AccountStore::Playstation => playstation::COOKIE_DOMAINS,
        _ => &[],
    }
}

pub fn start_url(store: AccountStore) -> Option<Url> {
    match store {
        AccountStore::Battlenet => Url::parse(battlenet::START_URL).ok(),
        AccountStore::Playstation => Url::parse(playstation::START_URL).ok(),
        _ => None,
    }
}

pub fn signed_in_page(store: AccountStore, url: &Url) -> bool {
    match store {
        AccountStore::Battlenet => battlenet::signed_in_page(url),
        AccountStore::Playstation => playstation::signed_in_page(url),
        _ => false,
    }
}

pub async fn probe(store: AccountStore, http: &StoreHttp) -> Result<Option<String>, FetchError> {
    match store {
        AccountStore::Battlenet => battlenet::probe(http).await,
        AccountStore::Playstation => playstation::probe(http, &playstation::graphql()).await,
        _ => Err(FetchError::Invalid("this store has no sign-in window.")),
    }
}

async fn client_for(
    store: AccountStore,
    saved: &Session,
) -> Result<(StoreHttp, Option<Session>), FetchError> {
    match saved {
        Session::Cookies { .. } => {
            let (jar, user_agent) = saved.jar(cookie_domains(store));
            Ok((StoreHttp::new(api_hosts(store), jar, &user_agent)?, None))
        }
        Session::Tokens {
            access,
            refresh,
            expires_at,
            user_id,
            account,
            ..
        } => {
            if *expires_at - now_ms() > TOKEN_MARGIN_MS {
                let http = StoreHttp::new(api_hosts(store), Default::default(), "")?;
                return Ok((http.with_bearer(access), None));
            }
            let auth = StoreHttp::new(gog::TOKEN_HOSTS, Default::default(), "")?;
            let mut tokens = gog::refresh(&auth, &gog::Endpoints::production(), refresh).await?;
            if tokens.user_id != *user_id {
                return Err(FetchError::Invalid(
                    "the renewed sign-in is for another account.",
                ));
            }
            tokens.user_id = user_id.clone();
            let renewed = Session::tokens(&tokens, account.clone(), now_ms());
            let http = StoreHttp::new(api_hosts(store), Default::default(), "")?;
            Ok((http.with_bearer(&tokens.access), Some(renewed)))
        }
    }
}

async fn fetch(
    store: AccountStore,
    http: &StoreHttp,
    saved: &Session,
    playtime_ages: &std::collections::HashMap<String, i64>,
) -> Result<FetchOutcome, FetchError> {
    match (store, saved) {
        (AccountStore::Gog, Session::Tokens { user_id, .. }) => {
            let deadline = std::time::Instant::now() + (SYNC_TIMEOUT - FETCH_MARGIN);
            gog::fetch(
                http,
                &gog::Endpoints::production(),
                user_id,
                playtime_ages,
                deadline,
            )
            .await
        }
        (AccountStore::Battlenet, Session::Cookies { .. }) => battlenet::fetch(http).await,
        (AccountStore::Playstation, Session::Cookies { .. }) => {
            playstation::fetch(http, &playstation::graphql()).await
        }
        _ => Err(FetchError::Rejected),
    }
}

pub async fn sync_store(
    app: &AppHandle,
    store: AccountStore,
    force: bool,
) -> Result<Option<SyncStatus>> {
    let state = app.state::<AppState>();
    let renewing = state.accounts.gog_renewal.lock().await;
    let loaded = {
        let conn = state.db.lock();
        let account = super::load_account(&conn, store)?;
        let paused = account.mode == Some(AccountMode::Installed);
        let due = force || apply::is_due(&account.sync.clone().unwrap_or_default(), now_ms());
        if paused || !due {
            return Ok(None);
        }
        session::load(&conn, store)?
    };
    let Some(saved) = loaded else {
        return Ok(None);
    };
    let renewal = tokio::time::timeout(REFRESH_TIMEOUT, client_for(store, &saved))
        .await
        .unwrap_or(Err(FetchError::Network(
            "the store took too long to answer.",
        )));
    let (client, saved) = match renewal {
        Ok((client, Some(renewed))) => {
            let conn = state.db.lock();
            if session::exists(&conn, store)? {
                session::save(&conn, store, &renewed)?;
            }
            (client, renewed)
        }
        Ok((client, None)) => (client, saved),
        Err(e) => {
            let status = {
                let mut conn = state.db.lock();
                apply::apply_account(&mut conn, store, &Err(e), now_ms(), None)?
            };
            log::warn!("{} account: {}", store.name(), status.message);
            return Ok(Some(status));
        }
    };
    drop(renewing);
    let ages = if store == AccountStore::Gog {
        crate::stats::store_playtime_ages(&state.db.lock(), crate::stats::GOG)?
    } else {
        Default::default()
    };
    let outcome = tokio::time::timeout(SYNC_TIMEOUT, fetch(store, &client, &saved, &ages))
        .await
        .unwrap_or(Err(FetchError::Network(
            "the store took too long to answer.",
        )));
    let (http, renewed): (Option<StoreHttp>, Option<Session>) = (Some(client), None);
    let status = {
        let mut conn = state.db.lock();
        let retry_after = http.as_ref().and_then(StoreHttp::retry_after);
        let status = apply::apply_account(&mut conn, store, &outcome, now_ms(), retry_after)?;
        if session::exists(&conn, store)? {
            let next = match (&saved, renewed, &http) {
                (_, Some(renewed), _) => Some(renewed),
                (Session::Cookies { account, .. }, None, Some(http)) => Some(Session::cookies(
                    &http.cookies(),
                    http.user_agent(),
                    account.clone(),
                    now_ms(),
                )),
                _ => None,
            };
            if let Some(next) = next {
                session::save(&conn, store, &next)?;
            }
        }
        status
    };
    if status.ok {
        log::info!("{} account: {}", store.name(), status.message);
        state.tracker.library_changed();
        let _ = app.emit("library:changed", ());
        crate::health_commands::after_library_change(app);
        crate::covercache::spawn_pass(app, std::time::Duration::ZERO);
    } else {
        log::warn!("{} account: {}", store.name(), status.message);
    }
    Ok(Some(status))
}

/// PlayStation syncs only by hand (after signing in, turning it back on and Sync now): its list
/// also holds apps, so a scan never contacts it.
pub fn syncs_in_scan(store: AccountStore) -> bool {
    store != AccountStore::Playstation
}

pub async fn run_for_scan(app: &AppHandle) -> Vec<String> {
    let mut errors = Vec::new();
    for store in SYNCED_STORES.into_iter().filter(|s| syncs_in_scan(*s)) {
        if store_disabled(app, store) {
            continue;
        }
        match sync_store(app, store, false).await {
            Ok(Some(status)) if !status.ok => {
                errors.push(format!("{} account: {}", store.name(), status.message))
            }
            Ok(_) => {}
            Err(e) => errors.push(format!("{} account: {e:#}", store.name())),
        }
    }
    super::notify(app);
    errors
}

fn store_disabled(app: &AppHandle, store: AccountStore) -> bool {
    let state = app.state::<AppState>();
    let conn = state.db.lock();
    disabled(&conn, store)
}

fn disabled(conn: &rusqlite::Connection, store: AccountStore) -> bool {
    crate::db::get_settings(conn)
        .map(|s| s.disabled_stores.iter().any(|d| d == store.id()))
        .unwrap_or(false)
}

pub fn gog_ready(conn: &rusqlite::Connection) -> Result<bool> {
    Ok(session::exists(conn, AccountStore::Gog)?
        && super::stored_mode(conn, AccountStore::Gog)? != Some(AccountMode::Installed)
        && !disabled(conn, AccountStore::Gog))
}

pub async fn gog_client(
    state: &AppState,
) -> Result<Option<crate::achievements::gog::Client>, FetchError> {
    const STORAGE: FetchError = FetchError::Invalid("the saved sign-in could not be read.");
    let store = AccountStore::Gog;
    let _renewing = state.accounts.gog_renewal.lock().await;
    let saved = {
        let conn = state.db.lock();
        if !gog_ready(&conn).map_err(|_| STORAGE)? {
            return Ok(None);
        }
        session::load(&conn, store).map_err(|_| STORAGE)?
    };
    let Some(saved) = saved else {
        return Ok(None);
    };
    let Session::Tokens { user_id, .. } = &saved else {
        return Err(FetchError::Rejected);
    };
    let (http, renewed) = tokio::time::timeout(REFRESH_TIMEOUT, client_for(store, &saved))
        .await
        .unwrap_or(Err(FetchError::Network(
            "the store took too long to answer.",
        )))?;
    if let Some(renewed) = renewed {
        let conn = state.db.lock();
        if session::load(&conn, store).map_err(|_| STORAGE)?.as_ref() != Some(&saved) {
            return Ok(None);
        }
        session::save(&conn, store, &renewed).map_err(|_| STORAGE)?;
    }
    Ok(Some(crate::achievements::gog::Client {
        http,
        user_id: user_id.clone(),
    }))
}

pub(super) fn forget_achievements(
    state: &AppState,
    conn: &rusqlite::Connection,
    store: AccountStore,
) -> Result<()> {
    if store != AccountStore::Gog {
        return Ok(());
    }
    crate::achievements::account_changed(
        &state.gog_achievements,
        conn,
        crate::achievements::Provider::Gog,
    )
}

pub async fn sign_out(app: &AppHandle, store: AccountStore) -> Result<usize> {
    let state = app.state::<AppState>();
    let _guard = state.scan_lock.lock().await;
    state.accounts.bump_generation(store);
    let deleted = {
        let mut conn = state.db.lock();
        forget_achievements(&state, &conn, store)?;
        apply::sign_out(&mut conn, store)?
    };
    log::info!(
        "{} account removed ({deleted} games removed from the library)",
        store.name()
    );
    state.tracker.library_changed();
    let _ = app.emit("library:changed", ());
    Ok(deleted)
}

pub async fn set_installed(app: &AppHandle, store: AccountStore) -> Result<usize> {
    let state = app.state::<AppState>();
    let _guard = state.scan_lock.lock().await;
    let deleted = {
        let mut conn = state.db.lock();
        super::save_mode(&conn, store, AccountMode::Installed)?;
        forget_achievements(&state, &conn, store)?;
        apply::undo_account(&mut conn, store)?
    };
    state.tracker.library_changed();
    let _ = app.emit("library:changed", ());
    Ok(deleted)
}

pub async fn set_account(app: &AppHandle, store: AccountStore) -> Result<Option<SyncStatus>> {
    let state = app.state::<AppState>();
    let _guard = state.scan_lock.lock().await;
    super::clear_mode(&state.db.lock(), store)?;
    sync_store(app, store, true).await
}

pub async fn sync_now(app: &AppHandle, store: AccountStore) -> Result<Option<SyncStatus>> {
    let state = app.state::<AppState>();
    let _guard = state.scan_lock.lock().await;
    sync_store(app, store, true).await
}

#[cfg(test)]
#[path = "stores.tests.rs"]
mod tests;
