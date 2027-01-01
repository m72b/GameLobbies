// Store entries the user removed and asked not to get back. An entry is remembered by its source and
// the store's own id (the same identity `db::route_identity` uses). Syncs and scans leave blocked
// entries out unless the library still has them; `marks` and `title_mark` say what counts as the same.
// Games from the user's own folders and launchers (their own Ignored list) and links added by hand
// are never blocked. Keep `key` in step with `isBlockableRoute` in src/shared/blocked.ts.

use crate::db;
use crate::state::AppState;
use crate::types::{Game, GameRoute};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::LazyLock;
use tauri::{AppHandle, Emitter, State};

type CmdResult<T> = std::result::Result<T, String>;

pub const MAX_ENTRIES: usize = 100_000;
const MAX_STORE_ID_CHARS: usize = 8_192;
const MAX_TITLE_CHARS: usize = 300;
const MAX_STORE_NAME_CHARS: usize = 100;
const MAX_TIME_MS: i64 = 8_640_000_000_000_000;
pub const CHANGED_EVENT: &str = "blocked:changed";

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS blocked_games(store TEXT NOT NULL,storeId TEXT NOT NULL,storeName TEXT NOT NULL DEFAULT '',title TEXT NOT NULL,blockedAt INTEGER NOT NULL,PRIMARY KEY(store,storeId));",
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockedGame {
    pub store: String,
    pub store_id: String,
    #[serde(default)]
    pub store_name: String,
    pub title: String,
    pub blocked_at: i64,
}

fn never_blocked(source: &str) -> bool {
    matches!(
        source,
        crate::local::LOCAL_SOURCE | crate::local::ROM_SOURCE | "custom"
    ) || source.starts_with(crate::launchers::SOURCE_PREFIX)
        || source.starts_with("custom:")
}

/// The (store, storeId) an entry is blocked under, or None when the route can't be blocked.
pub fn key(route: &GameRoute) -> Option<(String, String)> {
    let source = route.source_id.to_lowercase();
    let id = crate::types::non_empty(&route.app_id).unwrap_or(&route.launch_target);
    if source.is_empty() || id.is_empty() || never_blocked(&source) {
        return None;
    }
    Some((source, id.to_lowercase()))
}

fn identity(store: &str, store_id: &str) -> String {
    format!("{store}:{store_id}")
}

pub fn block_routes(
    conn: &Connection,
    title: &str,
    routes: &[GameRoute],
    now: i64,
) -> Result<usize> {
    let clean = |text: &str, max: usize| -> String {
        text.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(max)
            .collect()
    };
    let title = clean(title, MAX_TITLE_CHARS);
    let mut added = 0;
    for route in routes {
        let Some((store, store_id)) = key(route) else {
            continue;
        };
        if valid_key(&store, &store_id).is_err() {
            log::warn!(
                "A store entry of a removed game could not be blocked: its id is not usable."
            );
            continue;
        }
        let store_name = clean(&route.store, MAX_STORE_NAME_CHARS);
        added += conn.execute(
            "INSERT INTO blocked_games(store,storeId,storeName,title,blockedAt) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(store,storeId) DO UPDATE SET storeName=excluded.storeName,title=excluded.title,blockedAt=excluded.blockedAt",
            params![store, store_id, store_name, title, now],
        )?;
    }
    Ok(added)
}

/// Removes a game like `db::remove_game`; with `block`, first remembers each of its blockable
/// entries. Both happen in one transaction.
pub fn remove_game(conn: &Connection, id: &str, block: bool, now: i64) -> Result<Vec<Game>> {
    if !block {
        return db::remove_game(conn, id);
    }
    let tx = conn.unchecked_transaction()?;
    if let Some(game) = db::get_game(&tx, id)? {
        block_routes(&tx, &game.title, &game.routes, now)?;
    }
    db::delete_game_rows(&tx, id)?;
    tx.commit()?;
    db::all_games(conn)
}

fn count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM blocked_games", [], |r| r.get(0))?)
}

pub fn list(conn: &Connection) -> Result<Vec<BlockedGame>> {
    let rows = conn
        .prepare("SELECT store,storeId,storeName,title,blockedAt FROM blocked_games ORDER BY blockedAt DESC,title COLLATE NOCASE,store,storeId")?
        .query_map([], |r| {
            Ok(BlockedGame {
                store: r.get(0)?,
                store_id: r.get(1)?,
                store_name: r.get(2)?,
                title: r.get(3)?,
                blocked_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn delete(conn: &Connection, store: &str, store_id: &str) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM blocked_games WHERE store=? AND storeId=?",
        params![store, store_id],
    )?)
}

/// Lifts the block of an entry, and of the other entries that would still keep the same game away.
pub fn allow(conn: &Connection, store: &str, store_id: &str) -> Result<bool> {
    let entries = list(conn)?;
    let Some(chosen) = entries
        .iter()
        .find(|e| e.store == store && e.store_id == store_id)
    else {
        return Ok(false);
    };
    let all = |e: &BlockedGame| {
        let mut all = marks(&e.store, &e.store_name, &e.store_id);
        all.extend(title_mark(&e.store_name, &e.title));
        all
    };
    let wanted = all(chosen);
    let tx = conn.unchecked_transaction()?;
    for entry in &entries {
        if all(entry).iter().any(|m| wanted.contains(m)) {
            delete(&tx, &entry.store, &entry.store_id)?;
        }
    }
    tx.commit()?;
    Ok(true)
}

// Stores whose two lists (or two answers) give the same game different ids: Battle.net's registry entries
// have no product code, and Sony sometimes leaves out the concept id. There a blocked game is also
// recognized by its title, only within that store.
const UNSTABLE_IDS: [&str; 2] = ["battle.net", "playstation"];

/// Everything a blocked or present entry can be recognized by. The source differs between a store's
/// account and its installed games (gog-account, gog-galaxy), so the store's name counts too.
fn marks(source: &str, store_name: &str, store_id: &str) -> Vec<String> {
    let store = store_name.trim().to_lowercase();
    let mut marks = vec![identity(source, store_id)];
    if !store.is_empty() {
        marks.push(format!("store|{store}|{store_id}"));
    }
    marks
}

fn title_mark(store_name: &str, title: &str) -> Option<String> {
    let store = store_name.trim().to_lowercase();
    let title = crate::catalog::title_key(title);
    (UNSTABLE_IDS.contains(&store.as_str()) && !title.is_empty())
        .then(|| format!("title|{store}|{title}"))
}

fn route_marks(route: &GameRoute) -> Vec<String> {
    key(route)
        .map(|(source, id)| marks(&source, &route.store, &id))
        .unwrap_or_default()
}

fn present_marks(conn: &Connection) -> Result<HashSet<String>> {
    Ok(db::all_games(conn)?
        .iter()
        .flat_map(|g| g.routes.iter())
        .flat_map(route_marks)
        .collect())
}

/// What a sync or scan must leave out. Entries the library still has keep updating.
#[derive(Default)]
pub struct Blocks {
    blocked: HashSet<String>,
    present: HashSet<String>,
}

impl Blocks {
    pub fn load(conn: &Connection) -> Result<Self> {
        let blocked: HashSet<String> = list(conn)?
            .iter()
            .flat_map(|b| {
                let mut all = marks(&b.store, &b.store_name, &b.store_id);
                all.extend(title_mark(&b.store_name, &b.title));
                all
            })
            .collect();
        if blocked.is_empty() {
            return Ok(Self::default());
        }
        Ok(Self {
            blocked,
            present: present_marks(conn)?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.blocked.is_empty()
    }

    pub fn covers(&self, title: &str, route: &GameRoute) -> bool {
        if self.is_empty() {
            return false;
        }
        let own = route_marks(route);
        !own.is_empty()
            && !own.iter().any(|m| self.present.contains(m))
            && (own.iter().any(|m| self.blocked.contains(m))
                || title_mark(&route.store, title).is_some_and(|m| self.blocked.contains(&m)))
    }
}

/// Drops blocked routes from games about to be imported, and games left without a route.
pub fn without_blocked(games: &[Game], blocks: &Blocks) -> Vec<Game> {
    if blocks.is_empty() {
        return games.to_vec();
    }
    games
        .iter()
        .filter_map(|game| {
            if game.routes.is_empty() {
                return Some(game.clone());
            }
            let routes: Vec<GameRoute> = game
                .routes
                .iter()
                .filter(|r| !blocks.covers(&game.title, r))
                .cloned()
                .collect();
            (!routes.is_empty()).then(|| Game {
                routes,
                ..game.clone()
            })
        })
        .collect()
}

/// Lifts the block of every entry the library has, so the list never shows a game you have.
pub fn lift_present(conn: &Connection) -> Result<usize> {
    if count(conn)? == 0 {
        return Ok(0);
    }
    let present = present_marks(conn)?;
    let mut lifted = 0;
    for entry in list(conn)? {
        if marks(&entry.store, &entry.store_name, &entry.store_id)
            .iter()
            .any(|m| present.contains(m))
        {
            lifted += delete(conn, &entry.store, &entry.store_id)?;
        }
    }
    Ok(lifted)
}

static STORE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[a-z0-9][a-z0-9._-]{0,63}$").unwrap());

fn plain(text: &str, max: usize, what: &str) -> Result<()> {
    if text.chars().count() > max || text.chars().any(char::is_control) {
        bail!("Blocked game {what} is invalid.");
    }
    Ok(())
}

pub fn valid_key(store: &str, store_id: &str) -> Result<()> {
    if !STORE.is_match(store) || never_blocked(store) {
        bail!("Blocked game store is invalid.");
    }
    if store_id.is_empty() || store_id != store_id.to_lowercase() {
        bail!("Blocked game id is invalid.");
    }
    plain(store_id, MAX_STORE_ID_CHARS, "id")
}

fn valid_entry(entry: &BlockedGame) -> Result<()> {
    valid_key(&entry.store, &entry.store_id)?;
    plain(&entry.title, MAX_TITLE_CHARS, "title")?;
    plain(&entry.store_name, MAX_STORE_NAME_CHARS, "store name")?;
    if !(0..=MAX_TIME_MS).contains(&entry.blocked_at) {
        bail!("Blocked game date is invalid.");
    }
    Ok(())
}

pub fn export_backup(conn: &Connection) -> Result<Vec<BlockedGame>> {
    list(conn)
}

pub fn validate_backup(value: &Value) -> Result<Vec<BlockedGame>> {
    let entries = value
        .as_array()
        .ok_or_else(|| anyhow!("Backup blocked games are invalid."))?;
    if entries.len() > MAX_ENTRIES {
        bail!("Backup blocked games are too large.");
    }
    let list: Vec<BlockedGame> = serde_json::from_value(value.clone())
        .map_err(|e| anyhow!("Backup blocked games are invalid: {e}"))?;
    for entry in &list {
        valid_entry(entry)?;
    }
    Ok(list)
}

/// Adds the backup's entries (a block already here keeps its date), then lifts every block whose
/// entry the library has after the restore.
pub fn restore_backup(conn: &Connection, entries: Option<&[BlockedGame]>) -> Result<()> {
    for entry in entries.unwrap_or_default() {
        conn.execute(
            "INSERT OR IGNORE INTO blocked_games(store,storeId,storeName,title,blockedAt) VALUES(?1,?2,?3,?4,?5)",
            params![
                entry.store,
                entry.store_id,
                entry.store_name,
                entry.title,
                entry.blocked_at
            ],
        )?;
    }
    if count(conn)? > MAX_ENTRIES as i64 {
        bail!("The blocked games list would be too large.");
    }
    lift_present(conn)?;
    Ok(())
}

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

pub fn notify(app: &AppHandle) {
    let _ = app.emit(CHANGED_EVENT, ());
}

#[tauri::command]
pub async fn blocked_games_list(state: State<'_, AppState>) -> CmdResult<Vec<BlockedGame>> {
    list(&state.db.lock()).map_err(err)
}

#[tauri::command]
pub async fn blocked_games_allow(
    app: AppHandle,
    state: State<'_, AppState>,
    store: String,
    store_id: String,
) -> CmdResult<Vec<BlockedGame>> {
    if store.is_empty()
        || store.len() > 64
        || store_id.is_empty()
        || store_id.chars().count() > MAX_STORE_ID_CHARS
    {
        return Err("Invalid blocked game.".into());
    }
    let entries = {
        let conn = state.db.lock();
        allow(&conn, &store, &store_id).map_err(err)?;
        list(&conn).map_err(err)?
    };
    notify(&app);
    Ok(entries)
}

#[cfg(test)]
#[path = "blocked.tests.rs"]
mod tests;
