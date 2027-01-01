// The review the user writes for a game. It is kept on this PC only: nothing here sends it anywhere,
// and its text is never written to the log file.

use crate::db;
use crate::notes::valid_game_id;
use crate::state::AppState;
use crate::types::now_ms;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use tauri::State;

type CmdResult<T> = std::result::Result<T, String>;

pub const MAX_REVIEW_CHARS: usize = 20_000;
const MAX_BACKUP_ROWS: usize = 100_000;

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_reviews(gameId TEXT PRIMARY KEY,text TEXT NOT NULL,updatedAt INTEGER NOT NULL);",
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewBackup {
    pub game_id: String,
    pub text: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameReview {
    pub text: String,
    pub updated_at: Option<i64>,
}

fn valid_text(text: &str) -> Result<()> {
    if text.chars().count() > MAX_REVIEW_CHARS {
        bail!("A review can be at most {MAX_REVIEW_CHARS} characters.");
    }
    if text.contains('\0') {
        bail!("The review contains an invalid character.");
    }
    Ok(())
}

pub fn load(conn: &Connection, game_id: &str) -> Result<GameReview> {
    Ok(conn
        .query_row(
            "SELECT text,updatedAt FROM game_reviews WHERE gameId=?",
            [game_id],
            |r| {
                Ok(GameReview {
                    text: r.get(0)?,
                    updated_at: Some(r.get(1)?),
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

fn put(conn: &Connection, game_id: &str, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        conn.execute("DELETE FROM game_reviews WHERE gameId=?", [game_id])?;
    } else {
        conn.execute(
            "INSERT INTO game_reviews(gameId,text,updatedAt) VALUES(?1,?2,?3) ON CONFLICT(gameId) DO UPDATE SET text=excluded.text,updatedAt=excluded.updatedAt",
            params![game_id, text, now_ms()],
        )?;
    }
    Ok(())
}

pub fn save(conn: &Connection, game_id: &str, text: &str) -> Result<()> {
    valid_game_id(game_id)?;
    valid_text(text)?;
    if db::get_game(conn, game_id)?.is_none() {
        bail!("That game is no longer in the library.");
    }
    put(conn, game_id, text)
}

pub fn export_backup(conn: &Connection) -> Result<Vec<ReviewBackup>> {
    let rows = conn
        .prepare("SELECT gameId,text FROM game_reviews ORDER BY gameId")?
        .query_map([], |r| {
            Ok(ReviewBackup {
                game_id: r.get(0)?,
                text: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn validate_backup(value: &Value) -> Result<Vec<ReviewBackup>> {
    let list: Vec<ReviewBackup> = serde_json::from_value(value.clone())
        .map_err(|e| anyhow!("Backup reviews are invalid: {e}"))?;
    if list.len() > MAX_BACKUP_ROWS {
        bail!("Backup reviews are too large.");
    }
    for entry in &list {
        valid_game_id(&entry.game_id)?;
        valid_text(&entry.text)?;
    }
    Ok(list)
}

pub fn restore_backup(
    conn: &Connection,
    backup: &[ReviewBackup],
    parked: &HashSet<String>,
) -> Result<()> {
    for entry in backup {
        let known =
            parked.contains(&entry.game_id) || db::get_game(conn, &entry.game_id)?.is_some();
        if known && !entry.text.trim().is_empty() {
            put(conn, &entry.game_id, &entry.text)?;
        }
    }
    Ok(())
}

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

#[tauri::command]
pub async fn review_text_get(state: State<'_, AppState>, game_id: String) -> CmdResult<GameReview> {
    valid_game_id(&game_id).map_err(err)?;
    load(&state.db.lock(), &game_id).map_err(err)
}

#[tauri::command]
pub async fn review_text_save(
    state: State<'_, AppState>,
    game_id: String,
    text: String,
) -> CmdResult<()> {
    save(&state.db.lock(), &game_id, &text).map_err(err)
}

#[cfg(test)]
#[path = "reviews.tests.rs"]
mod tests;
