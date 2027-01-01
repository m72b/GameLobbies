// Optional Steam Web API import of owned games (needs the user's own key and SteamID64, stored
// DPAPI-encrypted by `secrets`). The one request goes to `IPlayerService/GetOwnedGames/v1` over
// https, without redirects, with a timeout and size cap. Steam only accepts the key in the query
// string, so no URL, `reqwest` error text, log line or status message may contain it (or the
// SteamID): errors are fixed sentences, and `redact` is a second line of defence.
// Owned games not installed become `installed: false` routes; titles, covers, notes and tracked
// playtime are never overwritten; `playtime_forever` is kept apart (`stats::store_playtime`).

use crate::db;
use crate::importers::{single_route_game, steam};
use crate::state::AppState;
use crate::types::{now_ms, Game, GameRoute};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const API_URL: &str = "https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/";
pub const HOST: &str = "api.steampowered.com";
const TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_GAMES: usize = 50_000;
const MIN_LAST_PLAYED_SECONDS: u64 = 946_684_800;
const MAX_PLAYTIME_MINUTES: u64 = 10_000_000;
pub const REFRESH_AFTER_MS: i64 = 30 * 60_000;
pub const RETRY_AFTER_MS: i64 = 10 * 60_000;
const STATE_KEY: &str = "steam-owned";

pub const PRIVATE_MESSAGE: &str = "Steam profile game details are private. In Steam, set Privacy Settings → Game details to Public.";
pub const REJECTED_MESSAGE: &str =
    "Key rejected. Steam did not accept the API key; check it and save it again.";

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

pub use crate::accounts::http::FetchError;
use crate::accounts::http::{clean_name, network_error, read_capped};

impl FetchError {
    pub fn message(&self) -> String {
        match self {
            Self::Rejected => REJECTED_MESSAGE.into(),
            Self::Private => PRIVATE_MESSAGE.into(),
            other => other.message_for("Steam"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedApp {
    pub app_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OwnedList {
    pub ids: HashSet<String>,
    pub apps: Vec<OwnedApp>,
    pub playtime: HashMap<String, i64>,
    pub last_played: HashMap<String, i64>,
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    url: url::Url,
    https_only: bool,
}

impl Endpoint {
    pub fn production() -> Self {
        Self {
            url: url::Url::parse(API_URL).expect("valid Steam API URL"),
            https_only: true,
        }
    }

    #[cfg(test)]
    fn local(base: &str) -> Self {
        Self {
            url: url::Url::parse(&format!("{base}/IPlayerService/GetOwnedGames/v1/")).unwrap(),
            https_only: false,
        }
    }
}

#[derive(Deserialize)]
struct Body {
    response: Option<OwnedGames>,
}
#[derive(Deserialize)]
struct OwnedGames {
    games: Option<Vec<OwnedItem>>,
}
#[derive(Deserialize)]
struct OwnedItem {
    appid: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    playtime_forever: Option<serde_json::Value>,
    #[serde(default)]
    rtime_last_played: Option<serde_json::Value>,
}

pub fn parse_owned(body: &[u8]) -> Result<OwnedList, FetchError> {
    let parsed: Body = serde_json::from_slice(body)
        .map_err(|_| FetchError::Invalid("it is not the expected JSON."))?;
    let items = parsed
        .response
        .and_then(|r| r.games)
        .filter(|games| !games.is_empty())
        .ok_or(FetchError::Private)?;
    if items.len() > MAX_GAMES {
        return Err(FetchError::Invalid("it lists too many games."));
    }
    let mut list = OwnedList::default();
    for item in items {
        if item.appid == 0 || !list.ids.insert(item.appid.to_string()) {
            continue;
        }
        let minutes = item
            .playtime_forever
            .as_ref()
            .and_then(|v| v.as_u64())
            .filter(|m| *m > 0)
            .unwrap_or(0)
            .min(MAX_PLAYTIME_MINUTES);
        if minutes > 0 {
            list.playtime
                .insert(item.appid.to_string(), minutes as i64 * 60);
        }
        let last_played = item
            .rtime_last_played
            .as_ref()
            .and_then(|v| v.as_u64())
            .filter(|s| *s >= MIN_LAST_PLAYED_SECONDS)
            .and_then(|s| i64::try_from(s).ok())
            .and_then(|s| s.checked_mul(1000));
        if let Some(ms) = last_played {
            list.last_played.insert(item.appid.to_string(), ms);
        }
        if let Some(name) = item.name.as_deref().and_then(clean_name) {
            list.apps.push(OwnedApp {
                app_id: item.appid.to_string(),
                name,
            });
        }
    }
    if list.apps.is_empty() {
        return Err(FetchError::Invalid("none of its games has a usable name."));
    }
    Ok(list)
}

pub async fn fetch_owned(
    endpoint: &Endpoint,
    key: &str,
    steam_id: &str,
) -> Result<OwnedList, FetchError> {
    if endpoint.https_only
        && (endpoint.url.scheme() != "https" || endpoint.url.host_str() != Some(HOST))
    {
        return Err(FetchError::Invalid(
            "requests may only go to api.steampowered.com.",
        ));
    }
    let http = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(endpoint.https_only)
        .user_agent(concat!("GameLobbies/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| FetchError::Network("the HTTP client could not start."))?;
    let response = http
        .get(endpoint.url.clone())
        .query(&[
            ("key", key),
            ("steamid", steam_id),
            ("include_appinfo", "1"),
            ("include_played_free_games", "1"),
            ("format", "json"),
        ])
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| network_error(&e))?;
    let status = response.status().as_u16();
    match status {
        200 => {}
        401 | 403 => return Err(FetchError::Rejected),
        429 => return Err(FetchError::RateLimited),
        _ => return Err(FetchError::Status(status)),
    }
    parse_owned(&read_capped(response).await?)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    pub ok: bool,
    pub message: String,
    pub checked_at: i64,
    #[serde(default)]
    pub needs_new_credentials: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportState {
    #[serde(default)]
    pub app_ids: Vec<String>,
    #[serde(default)]
    pub pending_gone: Vec<String>,
    #[serde(default)]
    pub pending_since: i64,
    #[serde(default)]
    pub attempted_at: i64,
    #[serde(default)]
    pub status: Option<ImportStatus>,
}

pub fn load_import_state(conn: &Connection) -> Result<ImportState> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM library_connections WHERE key=?",
            [STATE_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub fn save_import_state(conn: &Connection, state: &ImportState) -> Result<()> {
    conn.execute(
        "INSERT INTO library_connections(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [STATE_KEY, &serde_json::to_string(state)?],
    )?;
    Ok(())
}

fn delete_import_state(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM library_connections WHERE key=?", [STATE_KEY])?;
    Ok(())
}

pub fn is_due(state: &ImportState, now: i64) -> bool {
    if state.attempted_at <= 0 || state.attempted_at > now {
        return true;
    }
    match &state.status {
        Some(s) if s.needs_new_credentials => false,
        Some(s) if !s.ok => now - state.attempted_at >= RETRY_AFTER_MS,
        _ => now - state.attempted_at >= REFRESH_AFTER_MS,
    }
}

pub fn owned_game(app: &OwnedApp) -> Game {
    single_route_game(
        format!("steam:{}", app.app_id),
        app.name.clone(),
        "Steam",
        Some(steam::cover(&app.app_id)),
        GameRoute {
            source_id: "steam".into(),
            store: "Steam".into(),
            launch_target: format!("steam://run/{}", app.app_id),
            app_id: Some(app.app_id.clone()),
            owned: Some(true),
            installed: Some(false),
            ..Default::default()
        },
    )
}

const HELD_BACK_MESSAGE: &str =
    "Steam returned far fewer games than before; nothing was removed. It will be checked again later.";

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn apply(
    conn: &mut Connection,
    outcome: &Result<OwnedList, FetchError>,
    now: i64,
) -> Result<ImportStatus> {
    let mut state = load_import_state(conn)?;
    state.attempted_at = now;
    let status = match outcome {
        Ok(list) => {
            let installed = db::installed_steam_app_ids(conn)?;
            let existing = db::steam_app_ids_any(conn)?;
            let games: Vec<Game> = list
                .apps
                .iter()
                .filter(|a| !installed.contains(&a.app_id))
                .map(owned_game)
                .collect();
            let games =
                crate::blocked::without_blocked(&games, &crate::blocked::Blocks::load(conn)?);
            db::upsert_imported_games(conn, &games)?;
            let last_played: HashMap<String, i64> = list
                .last_played
                .iter()
                .filter(|(_, ms)| **ms <= now.saturating_add(86_400_000))
                .map(|(id, ms)| (id.clone(), *ms))
                .collect();
            crate::stats::replace_store_playtime(
                conn,
                crate::stats::STEAM,
                &list.playtime,
                &last_played,
                now,
            )?;
            let previous: HashSet<String> = state.app_ids.iter().cloned().collect();
            let gone: HashSet<String> = previous
                .iter()
                .filter(|id| !list.ids.contains(*id))
                .cloned()
                .collect();
            let was_pending: HashSet<String> = state.pending_gone.iter().cloned().collect();
            let plan = crate::accounts::apply::plan_removal(
                &previous,
                &gone,
                &was_pending,
                state.pending_since,
                now,
            );
            let (to_drop, held) = (plan.to_drop, plan.held);
            db::drop_steam_owned(conn, &to_drop)?;
            let mut ids: HashSet<String> = previous
                .iter()
                .filter(|id| list.ids.contains(*id) || held.contains(*id))
                .cloned()
                .collect();
            ids.extend(
                games
                    .iter()
                    .filter_map(|g| g.routes.first()?.app_id.clone())
                    .filter(|id| !existing.contains(id) || previous.contains(id)),
            );
            let mut ids: Vec<String> = ids.into_iter().collect();
            ids.sort();
            state.app_ids = ids;
            state.pending_since = plan.pending_since;
            let mut pending: Vec<String> = held.into_iter().collect();
            pending.sort();
            state.pending_gone = pending;
            let apps = &list.apps;
            ImportStatus {
                ok: true,
                message: if state.pending_gone.is_empty() {
                    format!(
                        "{} on Steam · {} not installed",
                        plural(apps.len(), "owned game"),
                        games.len()
                    )
                } else if to_drop.is_empty() {
                    HELD_BACK_MESSAGE.to_string()
                } else {
                    format!(
                        "Steam returned far fewer games than before; removed {} that stayed missing, {} still held back.",
                        plural(to_drop.len(), "game"),
                        state.pending_gone.len()
                    )
                },
                checked_at: now,
                needs_new_credentials: false,
            }
        }
        Err(e) => ImportStatus {
            ok: false,
            message: e.message(),
            checked_at: now,
            needs_new_credentials: e.needs_new_credentials(),
        },
    };
    state.status = Some(status.clone());
    save_import_state(conn, &state)?;
    Ok(status)
}

pub fn undo(conn: &mut Connection) -> Result<usize> {
    let state = load_import_state(conn)?;
    let ids: HashSet<String> = state.app_ids.into_iter().collect();
    let deleted = db::drop_steam_owned(conn, &ids)?;
    crate::stats::clear_store_playtime(conn, crate::stats::STEAM)?;
    delete_import_state(conn)?;
    Ok(deleted)
}

fn steam_enabled(conn: &Connection) -> Result<bool> {
    Ok(!db::get_settings(conn)?
        .disabled_stores
        .iter()
        .any(|d| d == "steam"))
}

async fn fetch_if_due(
    state: &AppState,
    force: bool,
) -> Result<Option<Result<OwnedList, FetchError>>> {
    {
        let conn = state.db.lock();
        if !steam_enabled(&conn)?
            || crate::accounts::steam_import_paused(&conn)?
            || (!force && !is_due(&load_import_state(&conn)?, now_ms()))
        {
            return Ok(None);
        }
    }
    let Some((key, steam_id)) = crate::secrets::get_steam_owned_credentials(state)? else {
        return Ok(None);
    };
    Ok(Some(
        fetch_owned(&Endpoint::production(), &key, &steam_id).await,
    ))
}

pub async fn run_for_scan(app: &AppHandle) -> Result<Option<String>> {
    let Some(outcome) = fetch_if_due(&app.state::<AppState>(), false).await? else {
        return Ok(None);
    };
    let status = apply_in_background(app, outcome).await?;
    if status.ok {
        log::info!("Steam owned games: {}", status.message);
        Ok(None)
    } else {
        log::warn!("Steam owned games: {}", status.message);
        Ok(Some(format!("Steam owned games: {}", status.message)))
    }
}

async fn apply_in_background(
    app: &AppHandle,
    outcome: Result<OwnedList, FetchError>,
) -> Result<ImportStatus> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        apply(&mut app.state::<AppState>().db.lock(), &outcome, now_ms())
    })
    .await?
}

fn library_changed(app: &AppHandle) {
    app.state::<AppState>().tracker.library_changed();
    let _ = app.emit("library:changed", ());
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SteamOwnedStatus {
    pub key_set: bool,
    pub steam_id_set: bool,
    pub last: Option<ImportStatus>,
}

fn status_of(state: &AppState) -> Result<SteamOwnedStatus> {
    let last = load_import_state(&state.db.lock())?.status;
    Ok(SteamOwnedStatus {
        key_set: crate::secrets::has_steam_owned_key(state)?,
        steam_id_set: crate::secrets::has_steam_owned_steam_id(state)?,
        last,
    })
}

#[tauri::command]
pub async fn steam_owned_status(state: State<'_, AppState>) -> CmdResult<SteamOwnedStatus> {
    status_of(&state).map_err(err)
}

#[tauri::command]
pub async fn steam_owned_save(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    steam_id: String,
) -> CmdResult<SteamOwnedStatus> {
    crate::secrets::set_steam_owned_credentials(&state, &key, &steam_id).map_err(err)?;
    {
        let conn = state.db.lock();
        let mut import = load_import_state(&conn).map_err(err)?;
        import.attempted_at = 0;
        import.status = None;
        save_import_state(&conn, &import).map_err(err)?;
        crate::accounts::resume_steam_import(&conn).map_err(err)?;
    }
    sync_now(&app).await.map_err(err)?;
    crate::accounts::notify(&app);
    status_of(&state).map_err(err)
}

pub async fn sync_now(app: &AppHandle) -> Result<Option<ImportStatus>> {
    let state = app.state::<AppState>();
    let _guard = state.scan_lock.lock().await;
    let Some(outcome) = fetch_if_due(&state, true).await? else {
        return Ok(None);
    };
    let status = apply_in_background(app, outcome).await?;
    if status.ok {
        log::info!("Steam owned games: {}", status.message);
        library_changed(app);
        crate::health_commands::after_library_change(app);
        crate::covercache::spawn_pass(app, Duration::ZERO);
    } else {
        log::warn!("Steam owned games: {}", status.message);
    }
    Ok(Some(status))
}

#[tauri::command]
pub async fn steam_owned_remove(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<SteamOwnedStatus> {
    remove_all(&app).await.map_err(err)?;
    crate::accounts::notify(&app);
    status_of(&state).map_err(err)
}

pub async fn remove_all(app: &AppHandle) -> Result<usize> {
    let state = app.state::<AppState>();
    let _guard = state.scan_lock.lock().await;
    state
        .accounts
        .steam_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    crate::secrets::clear_steam_owned_credentials(&state)?;
    let deleted = {
        let mut conn = state.db.lock();
        let deleted = undo(&mut conn)?;
        crate::accounts::forget_mode(&conn, crate::accounts::AccountStore::Steam)?;
        deleted
    };
    log::info!("Steam owned games import removed ({deleted} games removed from the library)");
    library_changed(app);
    Ok(deleted)
}

#[cfg(test)]
#[path = "steam_owned.tests.rs"]
mod tests;
