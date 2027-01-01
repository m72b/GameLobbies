// HowLongToBeat times the user typed in for a game. GameLobbies never contacts HowLongToBeat; these
// numbers are kept on this PC only and in library backups.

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

pub const MIN_SECONDS: i64 = 60;
pub const MAX_SECONDS: i64 = 36_000_000;
const MAX_BACKUP_ROWS: usize = 100_000;

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_beat_times(gameId TEXT PRIMARY KEY,
           mainSeconds INTEGER CHECK(mainSeconds IS NULL OR (typeof(mainSeconds)='integer' AND mainSeconds BETWEEN 60 AND 36000000)),
           extrasSeconds INTEGER CHECK(extrasSeconds IS NULL OR (typeof(extrasSeconds)='integer' AND extrasSeconds BETWEEN 60 AND 36000000)),
           completeSeconds INTEGER CHECK(completeSeconds IS NULL OR (typeof(completeSeconds)='integer' AND completeSeconds BETWEEN 60 AND 36000000)),
           updatedAt INTEGER NOT NULL,
           CHECK(mainSeconds IS NOT NULL OR extrasSeconds IS NOT NULL OR completeSeconds IS NOT NULL));",
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BeatTimes {
    #[serde(default)]
    pub main_seconds: Option<i64>,
    #[serde(default)]
    pub extras_seconds: Option<i64>,
    #[serde(default)]
    pub complete_seconds: Option<i64>,
}

impl BeatTimes {
    fn is_empty(&self) -> bool {
        self.main_seconds.is_none()
            && self.extras_seconds.is_none()
            && self.complete_seconds.is_none()
    }

    fn check(&self) -> Result<()> {
        for value in [
            self.main_seconds,
            self.extras_seconds,
            self.complete_seconds,
        ]
        .into_iter()
        .flatten()
        {
            if !(MIN_SECONDS..=MAX_SECONDS).contains(&value) {
                bail!("A time must be between 1 minute and 10,000 hours.");
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BeatTimesBackup {
    pub game_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extras_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete_seconds: Option<i64>,
}

impl BeatTimesBackup {
    fn times(&self) -> BeatTimes {
        BeatTimes {
            main_seconds: self.main_seconds,
            extras_seconds: self.extras_seconds,
            complete_seconds: self.complete_seconds,
        }
    }
}

pub fn load(conn: &Connection, game_id: &str) -> Result<Option<BeatTimes>> {
    Ok(conn
        .query_row(
            "SELECT mainSeconds,extrasSeconds,completeSeconds FROM game_beat_times WHERE gameId=?",
            [game_id],
            |r| {
                Ok(BeatTimes {
                    main_seconds: r.get(0)?,
                    extras_seconds: r.get(1)?,
                    complete_seconds: r.get(2)?,
                })
            },
        )
        .optional()?)
}

fn put(conn: &Connection, game_id: &str, times: &BeatTimes) -> Result<()> {
    if times.is_empty() {
        conn.execute("DELETE FROM game_beat_times WHERE gameId=?", [game_id])?;
    } else {
        conn.execute(
            "INSERT INTO game_beat_times(gameId,mainSeconds,extrasSeconds,completeSeconds,updatedAt) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(gameId) DO UPDATE SET mainSeconds=excluded.mainSeconds,extrasSeconds=excluded.extrasSeconds,completeSeconds=excluded.completeSeconds,updatedAt=excluded.updatedAt",
            params![
                game_id,
                times.main_seconds,
                times.extras_seconds,
                times.complete_seconds,
                now_ms()
            ],
        )?;
    }
    Ok(())
}

pub fn save(conn: &Connection, game_id: &str, times: &BeatTimes) -> Result<Option<BeatTimes>> {
    valid_game_id(game_id)?;
    times.check()?;
    if db::get_game(conn, game_id)?.is_none() {
        bail!("That game is no longer in the library.");
    }
    put(conn, game_id, times)?;
    load(conn, game_id)
}

pub fn export_backup(conn: &Connection) -> Result<Vec<BeatTimesBackup>> {
    let rows = conn
        .prepare("SELECT gameId,mainSeconds,extrasSeconds,completeSeconds FROM game_beat_times ORDER BY gameId")?
        .query_map([], |r| {
            Ok(BeatTimesBackup {
                game_id: r.get(0)?,
                main_seconds: r.get(1)?,
                extras_seconds: r.get(2)?,
                complete_seconds: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn validate_backup(value: &Value) -> Result<Vec<BeatTimesBackup>> {
    let list: Vec<BeatTimesBackup> = serde_json::from_value(value.clone())
        .map_err(|e| anyhow!("Backup times to beat are invalid: {e}"))?;
    if list.len() > MAX_BACKUP_ROWS {
        bail!("Backup times to beat are too large.");
    }
    let mut seen = HashSet::new();
    for entry in &list {
        valid_game_id(&entry.game_id)?;
        let times = entry.times();
        times.check()?;
        if times.is_empty() {
            bail!("Backup times to beat are invalid: an entry has no time.");
        }
        if !seen.insert(entry.game_id.as_str()) {
            bail!("Backup times to beat are invalid: a game is listed twice.");
        }
    }
    Ok(list)
}

pub fn restore_backup(
    conn: &Connection,
    backup: &[BeatTimesBackup],
    parked: &HashSet<String>,
) -> Result<()> {
    for entry in backup {
        let known =
            parked.contains(&entry.game_id) || db::get_game(conn, &entry.game_id)?.is_some();
        let times = entry.times();
        if known && !times.is_empty() && times.check().is_ok() {
            put(conn, &entry.game_id, &times)?;
        }
    }
    Ok(())
}

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

#[tauri::command]
pub async fn beat_times_get(
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<Option<BeatTimes>> {
    valid_game_id(&game_id).map_err(err)?;
    load(&state.db.lock(), &game_id).map_err(err)
}

#[tauri::command]
pub async fn beat_times_save(
    state: State<'_, AppState>,
    game_id: String,
    times: BeatTimes,
) -> CmdResult<Option<BeatTimes>> {
    save(&state.db.lock(), &game_id, &times).map_err(err)
}

#[cfg(test)]
#[path = "beat_times.tests.rs"]
mod tests;
