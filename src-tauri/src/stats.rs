// Library statistics (`stats_summary`, read-only) and the table that keeps playtime a store reports
// (Steam's `playtime_forever`) apart from tracked playtime.
// Per game, time played is `max(tracked, store-reported)`, never the sum; store figures are never
// merged into tracked playtime and are not in backups. The untracked part is shown as one read-only
// "Added from Steam" entry, never a session. Hidden games are left out unless asked for.

use crate::state::AppState;
use crate::types::{Game, GameRoute};
use crate::{db, launchers, storage};
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use tauri::State;

type CmdResult<T> = Result<T, String>;

pub const STEAM: &str = "steam";
pub const GOG: &str = "gog";

pub fn playtime_source(route_source: &str) -> Option<&'static str> {
    match route_source {
        "steam" => Some(STEAM),
        "gog-galaxy" | "gog-account" => Some(GOG),
        _ => None,
    }
}
pub const TOP_LIMIT: usize = 50;

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS store_playtime(source TEXT NOT NULL,appId TEXT NOT NULL,seconds INTEGER NOT NULL,updatedAt INTEGER NOT NULL,lastPlayed INTEGER,PRIMARY KEY(source,appId));",
    )?;
    let has_last_played = conn
        .prepare("SELECT name FROM pragma_table_info('store_playtime')")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .any(|name| name == "lastPlayed");
    if !has_last_played {
        conn.execute_batch("ALTER TABLE store_playtime ADD COLUMN lastPlayed INTEGER;")?;
    }
    Ok(())
}

pub fn replace_store_playtime(
    conn: &mut Connection,
    source: &str,
    seconds_by_app: &HashMap<String, i64>,
    last_played_by_app: &HashMap<String, i64>,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM store_playtime WHERE source=?", [source])?;
    {
        let mut insert = tx.prepare(
            "INSERT OR REPLACE INTO store_playtime(source,appId,seconds,updatedAt,lastPlayed) VALUES(?,?,?,?,?)",
        )?;
        for (app_id, seconds) in seconds_by_app.iter().filter(|(_, s)| **s > 0) {
            let last = last_played_by_app.get(app_id).filter(|v| **v > 0);
            insert.execute(params![source, app_id, seconds, now, last])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn merge_store_playtime(
    conn: &mut Connection,
    source: &str,
    checked: &HashMap<String, i64>,
    now: i64,
) -> Result<()> {
    let tx = conn.transaction()?;
    {
        let mut upsert = tx.prepare(
            "INSERT INTO store_playtime(source,appId,seconds,updatedAt,lastPlayed) VALUES(?,?,?,?,NULL) ON CONFLICT(source,appId) DO UPDATE SET seconds=excluded.seconds,updatedAt=excluded.updatedAt",
        )?;
        for (app_id, seconds) in checked {
            upsert.execute(params![source, app_id, (*seconds).max(0), now])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn prune_store_playtime(
    conn: &mut Connection,
    source: &str,
    keep: &HashSet<String>,
) -> Result<()> {
    let stored: Vec<String> = conn
        .prepare("SELECT appId FROM store_playtime WHERE source=?")?
        .query_map([source], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let tx = conn.transaction()?;
    for app_id in stored.iter().filter(|id| !keep.contains(*id)) {
        tx.execute(
            "DELETE FROM store_playtime WHERE source=? AND appId=?",
            params![source, app_id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn store_playtime_ages(conn: &Connection, source: &str) -> Result<HashMap<String, i64>> {
    let rows = conn
        .prepare("SELECT appId,updatedAt FROM store_playtime WHERE source=?")?
        .query_map([source], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn clear_store_playtime(conn: &Connection, source: &str) -> Result<()> {
    conn.execute("DELETE FROM store_playtime WHERE source=?", [source])?;
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub all: usize,
    pub installed: usize,
    pub not_installed: usize,
    pub hidden: usize,
    pub favorite: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Playtime {
    pub total_seconds: i64,
    pub average_seconds: i64,
    pub played_games: usize,
    pub store_seconds: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstallSize {
    pub bytes: u64,
    pub known: usize,
    pub unknown: usize,
    pub partial: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Completion {
    pub played: usize,
    pub not_played: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TopGame {
    pub game_id: String,
    pub title: String,
    pub seconds: i64,
    pub tracked_seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_source: Option<String>,
    pub percent: f64,
    pub store: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub name: String,
    pub count: usize,
    pub percent: f64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct StatsSummary {
    pub include_hidden: bool,
    pub counts: Counts,
    pub playtime: Playtime,
    pub install_size: InstallSize,
    pub completion: Completion,
    pub top: Vec<TopGame>,
    pub library: Vec<LibraryEntry>,
    pub store_sources: Vec<String>,
    pub finished: Vec<FinishedGame>,
}

fn percent(part: i64, whole: i64) -> f64 {
    if whole <= 0 {
        0.0
    } else {
        (part as f64 / whole as f64 * 1000.0).round() / 10.0
    }
}

fn store_label(source: &str) -> &'static str {
    match source {
        STEAM => "Steam",
        GOG => "GOG",
        _ => "store",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StoreRow {
    pub seconds: i64,
    pub last_played: Option<i64>,
    pub updated_at: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinishedGame {
    pub id: i64,
    pub game_id: String,
    pub title: String,
    pub date: Option<String>,
    pub finish_seconds: Option<i64>,
    pub full: bool,
}

fn finished_games(conn: &Connection, include_hidden: bool) -> Result<Vec<FinishedGame>> {
    let rows = conn
        .prepare("SELECT c.id,c.gameId,g.title,c.date,c.finishSeconds,c.full FROM game_completions c JOIN games g ON g.id=c.gameId WHERE c.outcome='completed' AND (?1 OR g.hidden=0) ORDER BY c.date IS NULL,c.date DESC,c.id DESC")?
        .query_map([include_hidden], |r| {
            Ok(FinishedGame {
                id: r.get(0)?,
                game_id: r.get(1)?,
                title: r.get(2)?,
                date: r.get(3)?,
                finish_seconds: r.get(4)?,
                full: r.get::<_, i64>(5)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub(crate) type StoreRows = HashMap<(String, String), StoreRow>;

pub(crate) fn app_playtime(conn: &Connection) -> Result<StoreRows> {
    let mut stmt =
        conn.prepare("SELECT source,appId,seconds,lastPlayed,updatedAt FROM store_playtime")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                StoreRow {
                    seconds: r.get::<_, i64>(2)?,
                    last_played: r.get::<_, Option<i64>>(3)?.filter(|v| *v > 0),
                    updated_at: r.get::<_, i64>(4)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn game_store_row(game: &Game, store: &StoreRows) -> Option<(&'static str, StoreRow)> {
    let rows: Vec<(&'static str, &StoreRow)> = game
        .routes
        .iter()
        .filter_map(|r: &GameRoute| {
            let source = playtime_source(&r.source_id)?;
            let id = r.app_id.as_deref().filter(|id| !id.is_empty())?;
            store
                .get(&(source.to_string(), id.to_string()))
                .filter(|row| row.seconds > 0)
                .map(|row| (source, row))
        })
        .collect();
    let (source, best) = rows.iter().max_by_key(|(_, r)| r.seconds)?;
    Some((
        source,
        StoreRow {
            seconds: best.seconds,
            last_played: rows.iter().filter_map(|(_, r)| r.last_played).max(),
            updated_at: rows.iter().map(|(_, r)| r.updated_at).max().unwrap_or(0),
        },
    ))
}

pub(crate) fn store_time(game: &Game, store: &StoreRows) -> Option<(i64, &'static str)> {
    game_store_row(game, store).map(|(source, row)| (row.seconds, source))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StoreTime {
    pub source: String,
    pub seconds: i64,
    pub tracked_seconds: i64,
    pub effective_seconds: i64,
    pub added_seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_played: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_last_played: Option<i64>,
    pub synced_at: i64,
}

#[cfg(test)]
pub fn combine(
    tracked_seconds: i64,
    tracked_last_played: Option<i64>,
    row: &StoreRow,
) -> StoreTime {
    combine_for(STEAM, tracked_seconds, tracked_last_played, row)
}

pub fn combine_for(
    source: &str,
    tracked_seconds: i64,
    tracked_last_played: Option<i64>,
    row: &StoreRow,
) -> StoreTime {
    let tracked = tracked_seconds.max(0);
    let store = row.seconds.max(0);
    StoreTime {
        source: source.to_string(),
        seconds: store,
        tracked_seconds: tracked,
        effective_seconds: tracked.max(store),
        added_seconds: (store - tracked).max(0),
        last_played: row.last_played,
        effective_last_played: tracked_last_played
            .filter(|v| *v > 0)
            .into_iter()
            .chain(row.last_played)
            .max(),
        synced_at: row.updated_at,
    }
}

pub fn tracked_seconds(game: &Game) -> i64 {
    game.playtime_seconds
        .unwrap_or(game.playtime_minutes * 60)
        .max(0)
}

fn game_store_time(game: &Game, rows: &StoreRows) -> Option<StoreTime> {
    let (source, row) = game_store_row(game, rows)?;
    Some(combine_for(
        source,
        tracked_seconds(game),
        game.last_played,
        &row,
    ))
}

pub fn store_time_of(
    conn: &Connection,
    game: &Game,
    tracked_last_played: Option<i64>,
) -> Result<Option<StoreTime>> {
    let rows = app_playtime(conn)?;
    Ok(game_store_row(game, &rows)
        .map(|(source, row)| combine_for(source, tracked_seconds(game), tracked_last_played, &row)))
}

/// The hours each store reports for a game. A store with several entries counts as on the game page:
/// its highest figure, never the sum.
pub fn store_seconds_by_source(conn: &Connection, game: &Game) -> Result<BTreeMap<String, i64>> {
    let rows = app_playtime(conn)?;
    let mut out = BTreeMap::new();
    for route in &game.routes {
        let (Some(source), Some(app_id)) =
            (playtime_source(&route.source_id), route.app_id.as_deref())
        else {
            continue;
        };
        let Some(row) = rows.get(&(source.to_string(), app_id.to_string())) else {
            continue;
        };
        if row.seconds > 0 {
            let best = out.entry(source.to_string()).or_insert(0);
            *best = row.seconds.max(*best);
        }
    }
    Ok(out)
}

pub fn store_times(conn: &Connection) -> Result<HashMap<String, StoreTime>> {
    let rows = app_playtime(conn)?;
    if rows.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(db::all_games(conn)?
        .into_iter()
        .filter_map(|game| game_store_time(&game, &rows).map(|t| (game.id, t)))
        .collect())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StoreAddition {
    pub game_id: String,
    pub game_title: String,
    pub source: String,
    pub seconds: i64,
    pub store_seconds: i64,
    pub tracked_seconds: i64,
    pub synced_at: i64,
}

pub fn additions(conn: &Connection, game_id: Option<&str>) -> Result<Vec<StoreAddition>> {
    let rows = app_playtime(conn)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let games = match game_id {
        Some(id) => db::get_game(conn, id)?.into_iter().collect(),
        None => db::all_games(conn)?,
    };
    let mut out: Vec<StoreAddition> = games
        .iter()
        .filter_map(|game| {
            let t = game_store_time(game, &rows)?;
            (t.added_seconds > 0).then(|| StoreAddition {
                game_id: game.id.clone(),
                game_title: game.title.clone(),
                source: t.source,
                seconds: t.added_seconds,
                store_seconds: t.seconds,
                tracked_seconds: t.tracked_seconds,
                synced_at: t.synced_at,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.synced_at
            .cmp(&a.synced_at)
            .then_with(|| a.game_title.cmp(&b.game_title))
    });
    Ok(out)
}

fn library_name(game: &Game, launcher_names: &HashMap<String, String>) -> String {
    if game.store == "Custom" {
        if let Some(name) = game
            .routes
            .iter()
            .filter_map(launchers::route_launcher)
            .find_map(|id| launcher_names.get(id))
        {
            return name.clone();
        }
    }
    game.store.clone()
}

fn sessions_exist(conn: &Connection) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT gameId FROM play_sessions")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn summarize(conn: &Connection, include_hidden: bool) -> Result<StatsSummary> {
    let all_games = db::all_games(conn)?;
    let hidden = all_games.iter().filter(|g| g.hidden).count();
    let games: Vec<&Game> = all_games
        .iter()
        .filter(|g| include_hidden || !g.hidden)
        .collect();
    let store = app_playtime(conn)?;
    let with_sessions = sessions_exist(conn)?;
    let launcher_names: HashMap<String, String> = launchers::list(conn)?
        .into_iter()
        .map(|l| (l.id, l.name))
        .collect();

    struct Row<'a> {
        game: &'a Game,
        tracked: i64,
        store: Option<(i64, &'static str)>,
        seconds: i64,
    }
    let rows: Vec<Row> = games
        .iter()
        .map(|game| {
            let tracked = tracked_seconds(game);
            let store = store_time(game, &store);
            let seconds = tracked.max(store.map_or(0, |(s, _)| s));
            Row {
                game,
                tracked,
                store,
                seconds,
            }
        })
        .collect();

    let mut summary = StatsSummary {
        include_hidden,
        counts: Counts {
            all: games.len(),
            hidden,
            favorite: games.iter().filter(|g| g.favorite).count(),
            ..Default::default()
        },
        ..Default::default()
    };

    let report = storage::report(conn)?;
    let sizes: HashMap<&str, &storage::StorageEntry> = report
        .entries
        .iter()
        .map(|e| (e.game_id.as_str(), e))
        .collect();
    for game in &games {
        if storage::is_installed(game) {
            summary.counts.installed += 1;
            match sizes.get(game.id.as_str()) {
                Some(entry) if entry.bytes.is_some() => {
                    summary.install_size.known += 1;
                    summary.install_size.bytes = summary
                        .install_size
                        .bytes
                        .saturating_add(entry.bytes.unwrap_or(0));
                    summary.install_size.partial += usize::from(entry.partial);
                }
                _ => summary.install_size.unknown += 1,
            }
        }
    }
    summary.counts.not_installed = summary.counts.all - summary.counts.installed;

    let mut played_games = 0usize;
    let mut total = 0i64;
    let mut from_store = 0i64;
    let mut sources = Vec::new();
    for row in &rows {
        total = total.saturating_add(row.seconds);
        if row.seconds > 0 {
            played_games += 1;
        }
        if let Some((seconds, source)) = row.store {
            if seconds > row.tracked {
                from_store = from_store.saturating_add(seconds - row.tracked);
                if !sources.contains(&source) {
                    sources.push(source);
                }
            }
        }
        let played = row.seconds > 0
            || row.game.last_played.is_some()
            || with_sessions.contains(&row.game.id);
        if played {
            summary.completion.played += 1;
        } else {
            summary.completion.not_played += 1;
        }
    }
    summary.playtime = Playtime {
        total_seconds: total,
        average_seconds: if played_games == 0 {
            0
        } else {
            total / played_games as i64
        },
        played_games,
        store_seconds: from_store,
    };
    summary.store_sources = sources
        .into_iter()
        .map(|s| store_label(s).to_string())
        .collect();

    let mut ranked: Vec<&Row> = rows.iter().filter(|r| r.seconds > 0).collect();
    ranked.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| {
                a.game
                    .title
                    .to_lowercase()
                    .cmp(&b.game.title.to_lowercase())
            })
            .then_with(|| a.game.id.cmp(&b.game.id))
    });
    summary.top = ranked
        .into_iter()
        .take(TOP_LIMIT)
        .map(|r| TopGame {
            game_id: r.game.id.clone(),
            title: r.game.title.clone(),
            seconds: r.seconds,
            tracked_seconds: r.tracked,
            store_seconds: r.store.map(|(s, _)| s),
            store_source: r.store.map(|(_, src)| store_label(src).to_string()),
            percent: percent(r.seconds, total),
            store: library_name(r.game, &launcher_names),
            cover: r.game.cover.clone(),
        })
        .collect();

    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    for game in &games {
        *by_name
            .entry(library_name(game, &launcher_names))
            .or_default() += 1;
    }
    let mut library: Vec<LibraryEntry> = by_name
        .into_iter()
        .map(|(name, count)| LibraryEntry {
            name,
            count,
            percent: percent(count as i64, games.len() as i64),
        })
        .collect();
    library.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    summary.library = library;
    summary.finished = finished_games(conn, include_hidden)?;
    Ok(summary)
}

#[tauri::command]
pub async fn stats_store_times(
    state: State<'_, AppState>,
) -> CmdResult<HashMap<String, StoreTime>> {
    store_times(&state.db.lock()).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn stats_summary(
    state: State<'_, AppState>,
    include_hidden: bool,
) -> CmdResult<StatsSummary> {
    summarize(&state.db.lock(), include_hidden).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
#[path = "stats.gog_tests.rs"]
mod gog_tests;

#[cfg(test)]
#[path = "stats.tests.rs"]
mod tests;
