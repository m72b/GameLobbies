// The status of a game (Backlog, Playing, Completed, Shelved, Abandoned) and its completion history.
// A finished status is only ever set by `finish`, which also adds the history entry. Both are user
// data: they keep a game from being cleaned up, follow links and are part of the library backup.

use crate::notes::{valid_date, valid_game_id};
use crate::state::AppState;
use crate::types::now_ms;
use crate::{db, stats};
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use tauri::{AppHandle, Emitter, State};

type CmdResult<T> = std::result::Result<T, String>;

pub const MANUAL: [&str; 2] = ["backlog", "playing"];
pub const OUTCOMES: [&str; 3] = ["completed", "shelved", "abandoned"];
pub const MAX_NOTE_CHARS: usize = 2_000;
pub const MAX_COMPLETIONS_PER_GAME: usize = 200;
const MAX_SECONDS: i64 = 60_000_000_000;
const MAX_BACKUP_ROWS: usize = 100_000;
const MAX_TIME_MS: i64 = 8_640_000_000_000_000;

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_status(gameId TEXT PRIMARY KEY,status TEXT NOT NULL,updatedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS game_completions(id INTEGER PRIMARY KEY AUTOINCREMENT,gameId TEXT NOT NULL,outcome TEXT NOT NULL,date TEXT,sessionId INTEGER REFERENCES play_sessions(id) ON DELETE SET NULL,finishSeconds INTEGER,full INTEGER NOT NULL DEFAULT 0,note TEXT NOT NULL DEFAULT '',createdAt INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS game_completions_game ON game_completions(gameId);
         CREATE INDEX IF NOT EXISTS game_completions_session ON game_completions(sessionId);",
    )?;
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Completion {
    pub id: i64,
    pub outcome: String,
    pub date: Option<String>,
    pub session_id: Option<i64>,
    pub finish_seconds: Option<i64>,
    pub full: bool,
    pub note: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameBacklog {
    pub status: Option<String>,
    pub completions: Vec<Completion>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatusEntry {
    pub game_id: String,
    pub status: String,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletionInput {
    pub outcome: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub session_id: Option<i64>,
    #[serde(default)]
    pub finish_seconds: Option<i64>,
    #[serde(default)]
    pub full: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletionBackup {
    pub game_id: String,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_seconds: Option<i64>,
    #[serde(default)]
    pub full: bool,
    #[serde(default)]
    pub note: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BacklogBackup {
    #[serde(default)]
    pub statuses: Vec<StatusEntry>,
    #[serde(default)]
    pub completions: Vec<CompletionBackup>,
}

impl BacklogBackup {
    pub fn is_empty(&self) -> bool {
        self.statuses.is_empty() && self.completions.is_empty()
    }
}

fn is_outcome(status: &str) -> bool {
    OUTCOMES.contains(&status)
}

fn checked(
    outcome: &str,
    date: Option<&str>,
    finish_seconds: Option<i64>,
    full: bool,
    note: &str,
) -> Result<String> {
    if !is_outcome(outcome) {
        bail!("Choose Completed, Shelved or Abandoned.");
    }
    if let Some(date) = date {
        valid_date(date)?;
    }
    if finish_seconds.is_some_and(|s| !(0..=MAX_SECONDS).contains(&s)) {
        bail!("The hours are out of range.");
    }
    if full && outcome != "completed" {
        bail!("Only a completed game can be marked 100%.");
    }
    let note = note.trim();
    if note.chars().count() > MAX_NOTE_CHARS {
        bail!("A note can be at most {MAX_NOTE_CHARS} characters.");
    }
    if note.contains('\0') {
        bail!("The note contains an invalid character.");
    }
    Ok(note.to_string())
}

fn require_game(conn: &Connection, game_id: &str) -> Result<()> {
    valid_game_id(game_id)?;
    if db::get_game(conn, game_id)?.is_none() {
        bail!("That game is no longer in the library.");
    }
    Ok(())
}

pub(crate) fn status_of(conn: &Connection, game_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT status FROM game_status WHERE gameId=?",
            [game_id],
            |r| r.get(0),
        )
        .optional()?)
}

fn put_status(conn: &Connection, game_id: &str, status: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO game_status(gameId,status,updatedAt) VALUES(?1,?2,?3) ON CONFLICT(gameId) DO UPDATE SET status=excluded.status,updatedAt=excluded.updatedAt",
        params![game_id, status, now_ms()],
    )?;
    Ok(())
}

pub fn list(conn: &Connection) -> Result<Vec<StatusEntry>> {
    let mut stmt = conn.prepare(
        "SELECT s.gameId,s.status FROM game_status s JOIN games g ON g.id=s.gameId ORDER BY s.gameId",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(StatusEntry {
                game_id: r.get(0)?,
                status: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Newest finish first; entries without a date come last.
pub fn load(conn: &Connection, game_id: &str) -> Result<GameBacklog> {
    let mut stmt = conn.prepare(
        "SELECT id,outcome,date,sessionId,finishSeconds,full,note FROM game_completions WHERE gameId=? ORDER BY date IS NULL,date DESC,id DESC",
    )?;
    let completions = stmt
        .query_map([game_id], |r| {
            Ok(Completion {
                id: r.get(0)?,
                outcome: r.get(1)?,
                date: r.get(2)?,
                session_id: r.get(3)?,
                finish_seconds: r.get(4)?,
                full: r.get::<_, i64>(5)? != 0,
                note: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(GameBacklog {
        status: status_of(conn, game_id)?,
        completions,
    })
}

/// Backlog, Playing or no status. This is also how Finished is unticked; the history stays.
pub fn set_status(conn: &Connection, game_id: &str, status: Option<&str>) -> Result<()> {
    require_game(conn, game_id)?;
    match status {
        Some(status) if MANUAL.contains(&status) => put_status(conn, game_id, status),
        Some(_) => bail!("Tick Finished to set that status."),
        None => {
            conn.execute("DELETE FROM game_status WHERE gameId=?", [game_id])?;
            Ok(())
        }
    }
}

fn own_session(conn: &Connection, game_id: &str, id: Option<i64>) -> Result<Option<i64>> {
    let Some(id) = id else { return Ok(None) };
    let found = conn
        .query_row(
            "SELECT 1 FROM play_sessions WHERE id=? AND gameId=?",
            params![id, game_id],
            |_| Ok(()),
        )
        .optional()?;
    if found.is_none() {
        bail!("That session no longer exists. Choose another one.");
    }
    Ok(Some(id))
}

pub fn finish(conn: &Connection, game_id: &str, input: &CompletionInput) -> Result<()> {
    require_game(conn, game_id)?;
    let note = checked(
        &input.outcome,
        input.date.as_deref(),
        input.finish_seconds,
        input.full,
        &input.note,
    )?;
    let session = own_session(conn, game_id, input.session_id)?;
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM game_completions WHERE gameId=?",
        [game_id],
        |r| r.get(0),
    )?;
    if count as usize >= MAX_COMPLETIONS_PER_GAME {
        bail!("A game can have at most {MAX_COMPLETIONS_PER_GAME} history entries.");
    }
    let latest: i64 = conn.query_row(
        "SELECT COALESCE(MAX(createdAt),0) FROM game_completions",
        [],
        |r| r.get(0),
    )?;
    let now = now_ms();
    // Unique, see `restore_backup`. A clock that was wrong once must not push later entries ahead.
    let created_at = if latest < now || latest > now + 60_000 {
        now
    } else {
        latest + 1
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO game_completions(gameId,outcome,date,sessionId,finishSeconds,full,note,createdAt) VALUES(?,?,?,?,?,?,?,?)",
        params![
            game_id,
            input.outcome,
            input.date,
            session,
            input.finish_seconds,
            input.full,
            note,
            created_at
        ],
    )?;
    put_status(&tx, game_id, &input.outcome)?;
    tx.commit()?;
    Ok(())
}

/// Editing the newest entry of a finished game also corrects its status.
pub fn save_completion(
    conn: &Connection,
    game_id: &str,
    id: i64,
    input: &CompletionInput,
) -> Result<()> {
    require_game(conn, game_id)?;
    let note = checked(
        &input.outcome,
        input.date.as_deref(),
        input.finish_seconds,
        input.full,
        &input.note,
    )?;
    let session = own_session(conn, game_id, input.session_id)?;
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE game_completions SET outcome=?1,date=?2,sessionId=?3,finishSeconds=?4,full=?5,note=?6 WHERE id=?7 AND gameId=?8",
        params![input.outcome, input.date, session, input.finish_seconds, input.full, note, id, game_id],
    )?;
    if changed == 0 {
        bail!("That history entry no longer exists.");
    }
    let newest: i64 = tx.query_row(
        "SELECT id FROM game_completions WHERE gameId=? ORDER BY createdAt DESC,id DESC LIMIT 1",
        [game_id],
        |r| r.get(0),
    )?;
    if newest == id && status_of(&tx, game_id)?.is_some_and(|s| is_outcome(&s)) {
        put_status(&tx, game_id, &input.outcome)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn delete_completion(conn: &Connection, game_id: &str, id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM game_completions WHERE id=? AND gameId=?",
        params![id, game_id],
    )?;
    Ok(())
}

/// A new session of a game in the backlog makes it Playing, unless that is turned off.
pub fn played(conn: &Connection, game_id: &str) -> Result<()> {
    if status_of(conn, game_id)?.as_deref() == Some("backlog")
        && db::get_settings(conn)?.backlog_auto_playing
    {
        put_status(conn, game_id, "playing")?;
    }
    Ok(())
}

/// Backloggd set a new game to Playing: it shows Playing here too, if it has no status or is in the
/// backlog, unless automatic Playing is turned off. No other status is ever changed.
pub fn playing_on_backloggd(conn: &Connection, game_id: &str) -> Result<bool> {
    let open = matches!(status_of(conn, game_id)?.as_deref(), None | Some("backlog"));
    if !open || !db::get_settings(conn)?.backlog_auto_playing {
        return Ok(false);
    }
    put_status(conn, game_id, "playing")?;
    Ok(true)
}

pub fn forget_game(conn: &Connection, game_id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_status WHERE gameId=?", [game_id])?;
    conn.execute("DELETE FROM game_completions WHERE gameId=?", [game_id])?;
    Ok(())
}

/// Linking combines both histories. Returns the moved entries, so unlinking can move them back.
pub fn link_game(conn: &Connection, keep: &str, source: &str) -> Result<Vec<i64>> {
    let ids = conn
        .prepare("SELECT id FROM game_completions WHERE gameId=? ORDER BY id")?
        .query_map([source], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.execute(
        "UPDATE game_completions SET gameId=?1 WHERE gameId=?2",
        [keep, source],
    )?;
    Ok(ids)
}

pub fn unlink_game(conn: &Connection, from: &str, to: &str, ids: &[i64]) -> Result<()> {
    for id in ids {
        conn.execute(
            "UPDATE game_completions SET gameId=?1 WHERE id=?2 AND gameId=?3",
            params![to, id, from],
        )?;
    }
    Ok(())
}

pub fn export_backup(conn: &Connection) -> Result<BacklogBackup> {
    let statuses = conn
        .prepare("SELECT gameId,status FROM game_status ORDER BY gameId")?
        .query_map([], |r| {
            Ok(StatusEntry {
                game_id: r.get(0)?,
                status: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let completions = conn
        .prepare("SELECT gameId,outcome,date,finishSeconds,full,note,createdAt FROM game_completions ORDER BY gameId,id")?
        .query_map([], |r| {
            Ok(CompletionBackup {
                game_id: r.get(0)?,
                outcome: r.get(1)?,
                date: r.get(2)?,
                finish_seconds: r.get(3)?,
                full: r.get::<_, i64>(4)? != 0,
                note: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(BacklogBackup {
        statuses,
        completions,
    })
}

pub fn validate_backup(value: &Value) -> Result<BacklogBackup> {
    if !value.is_object() {
        bail!("Backup statuses are invalid.");
    }
    let backup: BacklogBackup = serde_json::from_value(value.clone())
        .map_err(|e| anyhow!("Backup statuses are invalid: {e}"))?;
    if backup.statuses.len() > MAX_BACKUP_ROWS || backup.completions.len() > MAX_BACKUP_ROWS {
        bail!("Backup statuses are too large.");
    }
    for entry in &backup.statuses {
        valid_game_id(&entry.game_id)?;
        if !MANUAL.contains(&entry.status.as_str()) && !is_outcome(&entry.status) {
            bail!("Backup has an unknown game status.");
        }
    }
    for entry in &backup.completions {
        valid_game_id(&entry.game_id)?;
        checked(
            &entry.outcome,
            entry.date.as_deref(),
            entry.finish_seconds,
            entry.full,
            &entry.note,
        )?;
        if !(0..=MAX_TIME_MS).contains(&entry.created_at) {
            bail!("Backup completion history is invalid.");
        }
    }
    Ok(backup)
}

/// An entry keeps its creation time when it is edited or moves with a linked game, so that tells which
/// entries the library already has. Entries made after the backup stay.
pub fn restore_backup(
    conn: &Connection,
    backup: &BacklogBackup,
    parked: &HashSet<String>,
) -> Result<()> {
    for entry in &backup.statuses {
        if parked.contains(&entry.game_id) || db::get_game(conn, &entry.game_id)?.is_some() {
            put_status(conn, &entry.game_id, &entry.status)?;
        }
    }
    for entry in &backup.completions {
        conn.execute(
            "INSERT INTO game_completions(gameId,outcome,date,finishSeconds,full,note,createdAt) SELECT ?1,?2,?3,?4,?5,?6,?7
             WHERE EXISTS(SELECT 1 FROM games WHERE id=?1)
               AND NOT EXISTS(SELECT 1 FROM game_completions WHERE createdAt=?7)",
            params![
                entry.game_id,
                entry.outcome,
                entry.date,
                entry.finish_seconds,
                entry.full,
                entry.note.trim(),
                entry.created_at
            ],
        )?;
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinishSession {
    pub id: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub seconds: i64,
}

/// What the Finished panel needs: every session (newest first), and the hours of each source apart.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinishInfo {
    pub sessions: Vec<FinishSession>,
    pub tracked_seconds: i64,
    pub store_seconds: BTreeMap<String, i64>,
}

pub fn finish_info(conn: &Connection, game_id: &str) -> Result<FinishInfo> {
    let game = db::get_game(conn, game_id)?
        .ok_or_else(|| anyhow!("That game is no longer in the library."))?;
    let sessions = conn
        .prepare("SELECT id,startedAt,endedAt,seconds FROM play_sessions WHERE gameId=? ORDER BY startedAt DESC,id DESC")?
        .query_map([game_id], |r| {
            Ok(FinishSession {
                id: r.get(0)?,
                started_at: r.get(1)?,
                ended_at: r.get(2)?,
                seconds: r.get::<_, i64>(3)?.max(0),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(FinishInfo {
        sessions,
        tracked_seconds: stats::tracked_seconds(&game),
        store_seconds: stats::store_seconds_by_source(conn, &game)?,
    })
}

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

fn answer(app: &AppHandle, conn: &Connection, game_id: &str) -> CmdResult<GameBacklog> {
    let _ = app.emit("backlog:changed", serde_json::json!({ "gameId": game_id }));
    load(conn, game_id).map_err(err)
}

#[tauri::command]
pub async fn backlog_list(state: State<'_, AppState>) -> CmdResult<Vec<StatusEntry>> {
    list(&state.db.lock()).map_err(err)
}

#[tauri::command]
pub async fn backlog_get(state: State<'_, AppState>, game_id: String) -> CmdResult<GameBacklog> {
    valid_game_id(&game_id).map_err(err)?;
    load(&state.db.lock(), &game_id).map_err(err)
}

#[tauri::command]
pub async fn backlog_finish_info(
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<FinishInfo> {
    valid_game_id(&game_id).map_err(err)?;
    finish_info(&state.db.lock(), &game_id).map_err(err)
}

#[tauri::command]
pub async fn backlog_set_status(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    status: Option<String>,
) -> CmdResult<GameBacklog> {
    let conn = state.db.lock();
    set_status(&conn, &game_id, status.as_deref()).map_err(err)?;
    answer(&app, &conn, &game_id)
}

#[tauri::command]
pub async fn backlog_finish(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    completion: CompletionInput,
) -> CmdResult<GameBacklog> {
    let conn = state.db.lock();
    finish(&conn, &game_id, &completion).map_err(err)?;
    answer(&app, &conn, &game_id)
}

#[tauri::command]
pub async fn backlog_save_completion(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    id: i64,
    completion: CompletionInput,
) -> CmdResult<GameBacklog> {
    let conn = state.db.lock();
    save_completion(&conn, &game_id, id, &completion).map_err(err)?;
    answer(&app, &conn, &game_id)
}

#[tauri::command]
pub async fn backlog_delete_completion(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    id: i64,
) -> CmdResult<GameBacklog> {
    valid_game_id(&game_id).map_err(err)?;
    let conn = state.db.lock();
    delete_completion(&conn, &game_id, id).map_err(err)?;
    answer(&app, &conn, &game_id)
}

#[cfg(test)]
#[path = "backlog.tests.rs"]
mod tests;
