// Store accounts: sign-in, store web requests and first-time setup (docs/design/store-accounts.md).
// The renderer only names a store and a mode and only receives `AccountStatus` values; URLs, hosts,
// window labels and every credential stay in Rust. Every command checks that it came from the main
// window.

pub mod apply;
pub mod battlenet;
pub mod cookies;
pub mod devtools;
pub mod gog;
pub mod http;
pub mod launcher_clients;
pub mod playstation;
pub mod session;
pub mod setup;
pub mod signin;
pub mod steam_openid;
pub mod stores;

use crate::state::AppState;
use crate::types::now_ms;
use crate::windows::{require_main, MAIN};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum AccountStore {
    Steam,
    Gog,
    Battlenet,
    Playstation,
    Xbox,
    Epic,
}

impl AccountStore {
    pub const ALL: [AccountStore; 6] = [
        Self::Steam,
        Self::Gog,
        Self::Battlenet,
        Self::Playstation,
        Self::Xbox,
        Self::Epic,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Gog => "gog",
            Self::Battlenet => "battlenet",
            Self::Playstation => "playstation",
            Self::Xbox => "xbox",
            Self::Epic => "epic",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Gog => "GOG",
            Self::Battlenet => "Battle.net",
            Self::Playstation => "PlayStation",
            Self::Xbox => "Xbox",
            Self::Epic => "Epic Games",
        }
    }

    pub fn available(self) -> bool {
        matches!(
            self,
            Self::Steam | Self::Gog | Self::Battlenet | Self::Playstation
        )
    }

    fn unavailable(self) -> String {
        format!(
            "Signing in to {} is not available in this version. Its installed games are still found on this PC.",
            self.name()
        )
    }

    fn state_key(self) -> String {
        format!("account:{}", self.id())
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum AccountMode {
    Account,
    Installed,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StoredAccount {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<AccountMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<apply::SyncState>,
}

pub(crate) fn load_account(conn: &Connection, store: AccountStore) -> Result<StoredAccount> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM library_connections WHERE key=?",
            [store.state_key()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|s| serde_json::from_str::<StoredAccount>(&s).ok())
        .unwrap_or_default())
}

pub(crate) fn save_account(
    conn: &Connection,
    store: AccountStore,
    account: &StoredAccount,
) -> Result<()> {
    conn.execute(
        "INSERT INTO library_connections(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [store.state_key(), serde_json::to_string(account)?],
    )?;
    Ok(())
}

fn stored_mode(conn: &Connection, store: AccountStore) -> Result<Option<AccountMode>> {
    Ok(load_account(conn, store)?.mode)
}

fn save_mode(conn: &Connection, store: AccountStore, mode: AccountMode) -> Result<()> {
    let mut account = load_account(conn, store)?;
    account.mode = Some(mode);
    save_account(conn, store, &account)
}

pub(crate) fn clear_mode(conn: &Connection, store: AccountStore) -> Result<()> {
    let mut account = load_account(conn, store)?;
    if account.mode.take().is_some() {
        save_account(conn, store, &account)?;
    }
    Ok(())
}

pub fn forget_mode(conn: &Connection, store: AccountStore) -> Result<()> {
    conn.execute(
        "DELETE FROM library_connections WHERE key=?",
        [store.state_key()],
    )?;
    Ok(())
}

pub fn steam_import_paused(conn: &Connection) -> Result<bool> {
    Ok(stored_mode(conn, AccountStore::Steam)? == Some(AccountMode::Installed))
}

pub fn resume_steam_import(conn: &Connection) -> Result<()> {
    if steam_import_paused(conn)? {
        forget_mode(conn, AccountStore::Steam)?;
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub ok: bool,
    pub message: String,
    pub at: i64,
}

#[derive(Default)]
pub struct AccountsState {
    pub(crate) flight: Mutex<Option<signin::Flight>>,
    pub(crate) next_flight: AtomicU64,
    pub(crate) steam_generation: AtomicU64,
    generations: Mutex<HashMap<AccountStore, u64>>,
    pub(crate) seen_nonces: Mutex<steam_openid::NonceCache>,
    notices: Mutex<HashMap<AccountStore, Notice>>,
    pub(crate) gog_renewal: tokio::sync::Mutex<()>,
    pub fresh_install: AtomicBool,
}

impl AccountsState {
    pub fn new(fresh_install: bool) -> Self {
        Self {
            fresh_install: AtomicBool::new(fresh_install),
            ..Default::default()
        }
    }

    pub(crate) fn generation_of(&self, store: AccountStore) -> u64 {
        match store {
            AccountStore::Steam => self
                .steam_generation
                .load(std::sync::atomic::Ordering::SeqCst),
            _ => lock(&self.generations).get(&store).copied().unwrap_or(0),
        }
    }

    pub(crate) fn bump_generation(&self, store: AccountStore) {
        match store {
            AccountStore::Steam => {
                self.steam_generation
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            _ => *lock(&self.generations).entry(store).or_insert(0) += 1,
        }
    }

    pub(crate) fn set_notice(&self, store: AccountStore, ok: bool, message: String) {
        lock(&self.notices).insert(
            store,
            Notice {
                ok,
                message,
                at: now_ms(),
            },
        );
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncStatus {
    pub ok: bool,
    pub message: String,
    pub checked_at: i64,
    #[serde(default)]
    pub needs_sign_in: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub store: AccountStore,
    pub name: &'static str,
    pub available: bool,
    pub mode: AccountMode,
    pub signed_in: bool,
    pub key_set: bool,
    pub signing_in: bool,
    pub last: Option<SyncStatus>,
    pub notice: Option<Notice>,
}

pub fn statuses(state: &AppState) -> Result<Vec<AccountStatus>> {
    let flight = lock(&state.accounts.flight).as_ref().map(|f| f.store);
    let notices = lock(&state.accounts.notices).clone();
    let conn = state.db.lock();
    let flags = crate::secrets::stored_flags(&conn)?;
    let steam_last = crate::steam_owned::load_import_state(&conn)?.status;
    let mut list = Vec::new();
    for store in AccountStore::ALL {
        let account = load_account(&conn, store)?;
        let (signed_in, key_set, last) = match store {
            AccountStore::Steam => (
                flags.steam_owned_steam_id,
                flags.steam_owned_key,
                steam_last.as_ref().map(|s| SyncStatus {
                    ok: s.ok,
                    message: s.message.clone(),
                    checked_at: s.checked_at,
                    needs_sign_in: s.needs_new_credentials,
                }),
            ),
            store if stores::is_synced_store(store) => (
                session::exists(&conn, store)?,
                true,
                account.sync.as_ref().and_then(|s| s.status.clone()),
            ),
            _ => (false, false, None),
        };
        let paused = account.mode == Some(AccountMode::Installed);
        list.push(AccountStatus {
            store,
            name: store.name(),
            available: store.available(),
            mode: if signed_in && !paused {
                AccountMode::Account
            } else {
                AccountMode::Installed
            },
            signed_in,
            key_set,
            signing_in: flight == Some(store),
            last,
            notice: notices.get(&store).cloned(),
        });
    }
    Ok(list)
}

pub fn notify(app: &AppHandle) {
    match statuses(&app.state::<AppState>()) {
        Ok(list) => {
            let _ = app.emit_to(MAIN, "accounts:changed", list);
        }
        Err(e) => log::warn!("Could not read the account statuses: {e:#}"),
    }
}

#[tauri::command]
pub async fn accounts_status(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    statuses(&state).map_err(err)
}

#[tauri::command]
pub async fn accounts_sign_in(
    app: AppHandle,
    window: WebviewWindow,
    store: AccountStore,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    if !store.available() {
        return Err(store.unavailable());
    }
    signin::start(&app, store).await?;
    statuses(&app.state::<AppState>()).map_err(err)
}

#[tauri::command]
pub async fn accounts_submit_code(
    app: AppHandle,
    window: WebviewWindow,
    store: AccountStore,
    code: String,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    if !store.available() {
        return Err(store.unavailable());
    }
    signin::submit_code(&app, store, &code).await?;
    statuses(&app.state::<AppState>()).map_err(err)
}

pub fn retire_humble(conn: &mut Connection) -> Result<usize> {
    let row: Option<String> = conn
        .query_row(
            "SELECT value FROM library_connections WHERE key='account:humble'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let ids: std::collections::HashSet<String> = row
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|v| {
            v.pointer("/sync/ids")
                .and_then(|ids| ids.as_array())
                .cloned()
        })
        .unwrap_or_default()
        .iter()
        .filter_map(|id| id.as_str().map(str::to_string))
        .collect();
    let deleted = crate::db::drop_owned(conn, "humble-account", &ids)?;
    conn.execute(
        "DELETE FROM library_connections WHERE key='account:humble'",
        [],
    )?;
    crate::db::delete_secret(conn, "account-humble-session-dpapi")?;
    Ok(deleted)
}

#[tauri::command]
pub async fn accounts_cancel_sign_in(
    app: AppHandle,
    window: WebviewWindow,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    signin::cancel(&app);
    statuses(&app.state::<AppState>()).map_err(err)
}

#[tauri::command]
pub async fn accounts_sign_out(
    app: AppHandle,
    window: WebviewWindow,
    store: AccountStore,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    if !store.available() {
        return Err(store.unavailable());
    }
    signin::cancel_store(&app, store);
    let state = app.state::<AppState>();
    let deleted = if store == AccountStore::Steam {
        crate::steam_owned::remove_all(&app).await.map_err(err)?
    } else {
        stores::sign_out(&app, store).await.map_err(err)?
    };
    state.accounts.set_notice(
        store,
        true,
        format!(
            "Signed out of {}. {} not-installed game{} removed.",
            store.name(),
            deleted,
            if deleted == 1 { "" } else { "s" }
        ),
    );
    notify(&app);
    statuses(&state).map_err(err)
}

#[tauri::command]
pub async fn accounts_set_mode(
    app: AppHandle,
    window: WebviewWindow,
    store: AccountStore,
    mode: AccountMode,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    if !store.available() {
        return Err(store.unavailable());
    }
    let state = app.state::<AppState>();
    if stores::is_synced_store(store) {
        match mode {
            AccountMode::Installed => {
                let deleted = stores::set_installed(&app, store).await.map_err(err)?;
                log::info!(
                    "{} set to installed games only ({deleted} not-installed games removed)",
                    store.name()
                );
                state.accounts.set_notice(
                    store,
                    true,
                    if store == AccountStore::Playstation {
                        "PlayStation games are turned off.".into()
                    } else {
                        format!("{} shows installed games only.", store.name())
                    },
                );
            }
            AccountMode::Account => {
                stores::set_account(&app, store).await.map_err(err)?;
            }
        }
        notify(&app);
        return statuses(&state).map_err(err);
    }
    match mode {
        AccountMode::Installed => {
            let _guard = state.scan_lock.lock().await;
            let deleted = {
                let mut conn = state.db.lock();
                save_mode(&conn, store, AccountMode::Installed).map_err(err)?;
                crate::steam_owned::undo(&mut conn).map_err(err)?
            };
            log::info!("Steam set to installed games only ({deleted} not-installed games removed)");
            state.accounts.set_notice(
                store,
                true,
                format!("{} shows installed games only.", store.name()),
            );
            let _ = app.emit("library:changed", ());
            state.tracker.library_changed();
        }
        AccountMode::Account => {
            resume_steam_import(&state.db.lock()).map_err(err)?;
            crate::steam_owned::sync_now(&app).await.map_err(err)?;
        }
    }
    notify(&app);
    statuses(&state).map_err(err)
}

#[tauri::command]
pub async fn accounts_sync(
    app: AppHandle,
    window: WebviewWindow,
    store: AccountStore,
) -> CmdResult<Vec<AccountStatus>> {
    require_main(&window)?;
    if !store.available() {
        return Err(store.unavailable());
    }
    let state = app.state::<AppState>();
    let status = statuses(&state)
        .map_err(err)?
        .into_iter()
        .find(|s| s.store == store)
        .ok_or("Unknown store.")?;
    if !status.signed_in {
        return Err(format!("Sign in to {} first.", store.name()));
    }
    if !status.key_set {
        return Err("Add your Steam Web API key first (Settings → API keys).".into());
    }
    if status.mode != AccountMode::Account {
        return Err(if store == AccountStore::Playstation {
            "PlayStation is set to Off. Choose Account to sync it.".into()
        } else {
            format!(
                "{} is set to installed games only. Choose Account to sync it.",
                store.name()
            )
        });
    }
    if stores::is_synced_store(store) {
        stores::sync_now(&app, store).await.map_err(err)?;
    } else if crate::steam_owned::sync_now(&app)
        .await
        .map_err(err)?
        .is_none()
    {
        return Err("Steam is turned off under Libraries, so it was not synced.".into());
    }
    notify(&app);
    statuses(&state).map_err(err)
}

#[cfg(test)]
#[path = "mod.tests.rs"]
mod tests;
