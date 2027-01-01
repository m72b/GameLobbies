// Install sizes, uninstall hand-offs and the "recently added" shelf.
//
// Security: the renderer only ever sends a game id and a route index. Sizes are measured under
// install paths that are already stored for that game, and the uninstall hand-off builds its
// link here from a fixed set of templates with strictly validated ids (see [`handoff`]). Game
// Lobby never deletes game files itself.

use crate::state::AppState;
use crate::types::{now_ms, Game, GameRoute};
use crate::{db, platform};
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

type CmdResult<T> = Result<T, String>;

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

const DAY_MS: i64 = 86_400_000;
pub const RECENT_DAYS: i64 = 14;
const RECENT_LIMIT: usize = 24;
const WALK_TIME: Duration = Duration::from_secs(30);
const WALK_ENTRIES: u64 = 3_000_000;
const RESCAN_TIME: Duration = Duration::from_secs(600);

pub fn prepare(conn: &Connection) -> Result<()> {
    let has_trigger: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='trigger' AND name='games_record_added')",
        [],
        |row| row.get(0),
    )?;
    if !has_trigger {
        conn.execute(
            "INSERT OR IGNORE INTO game_added(gameId,addedAt,seen) SELECT id,?,1 FROM games",
            [now_ms()],
        )?;
        conn.execute_batch(
            "CREATE TRIGGER games_record_added AFTER INSERT ON games BEGIN
               INSERT OR IGNORE INTO game_added(gameId,addedAt,seen)
               VALUES(new.id,CAST(strftime('%s','now') AS INTEGER)*1000,0);
             END;",
        )?;
    }
    conn.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS games_drop_storage AFTER DELETE ON games BEGIN
           DELETE FROM game_added WHERE gameId=old.id;
           DELETE FROM install_sizes WHERE gameId=old.id;
         END;",
    )?;
    Ok(())
}

pub struct Walked {
    pub bytes: u64,
    pub complete: bool,
}

pub(crate) fn is_reparse(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub fn walk_size(root: &Path, time: Duration, max_entries: u64) -> Result<Walked> {
    let meta = std::fs::metadata(root)?;
    if !meta.is_dir() {
        bail!("{} is not a folder.", root.display());
    }
    let deadline = Instant::now() + time;
    let mut stack = vec![root.to_path_buf()];
    let (mut bytes, mut seen, mut complete) = (0u64, 0u64, true);
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            complete = false;
            continue;
        };
        for entry in entries {
            seen += 1;
            if seen > max_entries || (seen % 256 == 0 && Instant::now() > deadline) {
                return Ok(Walked {
                    bytes,
                    complete: false,
                });
            }
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                complete = false;
                continue;
            };
            if is_reparse(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    Ok(Walked { bytes, complete })
}

static SIZE_ON_DISK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""SizeOnDisk"\s+"(\d{1,18})""#).unwrap());
static STEAM_APP_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,10}$").unwrap());
static GOG_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,20}$").unwrap());

pub fn steam_manifest_size(install_path: &str, app_id: &str) -> Option<u64> {
    if !STEAM_APP_ID.is_match(app_id) {
        return None;
    }
    let common = Path::new(install_path).parent()?;
    if !common.file_name()?.eq_ignore_ascii_case("common") {
        return None;
    }
    let file = common.parent()?.join(format!("appmanifest_{app_id}.acf"));
    let meta = std::fs::metadata(&file).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let size: u64 = SIZE_ON_DISK.captures(&text)?[1].parse().ok()?;
    (size > 0).then_some(size)
}

struct Measured {
    bytes: u64,
    partial: bool,
    source: &'static str,
}

fn measure_route(route: &GameRoute, path: &str) -> Result<Measured> {
    if route.source_id == "steam" {
        if let Some(app_id) = route.app_id.as_deref() {
            if let Some(bytes) = steam_manifest_size(path, app_id) {
                return Ok(Measured {
                    bytes,
                    partial: false,
                    source: "manifest",
                });
            }
        }
    }
    let walked = walk_size(Path::new(path), WALK_TIME, WALK_ENTRIES)?;
    Ok(Measured {
        bytes: walked.bytes,
        partial: !walked.complete,
        source: "scan",
    })
}

fn install_paths(game: &Game) -> Vec<(&GameRoute, String)> {
    let mut seen = HashSet::new();
    game.routes
        .iter()
        .filter(|r| r.installed == Some(true))
        .filter_map(|r| {
            let path = r.install_path.as_deref().filter(|p| !p.is_empty())?;
            seen.insert(path.to_lowercase())
                .then(|| (r, path.to_owned()))
        })
        .collect()
}

pub fn is_installed(game: &Game) -> bool {
    game.routes.iter().any(|r| r.installed == Some(true))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UninstallInfo {
    pub route_index: usize,
    pub launcher: String,
    pub kind: &'static str,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StorageEntry {
    pub game_id: String,
    pub title: String,
    pub store: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_played: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_at: Option<i64>,
    pub partial: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uninstall: Option<UninstallInfo>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StorageReport {
    pub entries: Vec<StorageEntry>,
    pub total_bytes: u64,
}

fn put_size(conn: &Connection, game_id: &str, path: &str, size: &Measured, at: i64) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO install_sizes(gameId,path,bytes,measuredAt,partial,source) VALUES(?,?,?,?,?,?)",
        params![game_id, path, size.bytes as i64, at, size.partial, size.source],
    )?;
    Ok(())
}

type CachedRow = (String, i64, i64, bool, String);

pub fn report(conn: &Connection) -> Result<StorageReport> {
    let mut cached = conn
        .prepare("SELECT path,bytes,measuredAt,partial,source FROM install_sizes WHERE gameId=?")?;
    let mut entries = Vec::new();
    for game in db::all_games(conn)?.iter().filter(|g| is_installed(g)) {
        let paths = install_paths(game);
        let rows: Vec<CachedRow> = cached
            .query_map([&game.id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut bytes = 0u64;
        let (mut found, mut partial, mut measured_at) = (0, false, 0i64);
        let mut source = None;
        for (_, path) in &paths {
            if let Some(row) = rows.iter().find(|r| r.0.eq_ignore_ascii_case(path)) {
                found += 1;
                bytes = bytes.saturating_add(row.1.max(0) as u64);
                partial |= row.3;
                measured_at = measured_at.max(row.2);
                source = Some(if row.4 == "manifest" {
                    "manifest"
                } else {
                    "scan"
                });
            }
        }
        let known = found > 0;
        partial |= known && found < paths.len();
        entries.push(StorageEntry {
            game_id: game.id.clone(),
            title: game.title.clone(),
            store: game.store.clone(),
            last_played: game.last_played,
            bytes: known.then_some(bytes),
            install_path: paths.first().map(|(_, p)| p.clone()),
            measured_at: known.then_some(measured_at),
            partial,
            source: if found > 1 { Some("scan") } else { source },
            uninstall: uninstall_info(game),
        });
    }
    let total_bytes = entries.iter().filter_map(|e| e.bytes).sum();
    Ok(StorageReport {
        entries,
        total_bytes,
    })
}

pub const URI_STEAM_UNINSTALL: &str = "steam://uninstall/<id>";
pub const URI_EPIC_LIBRARY: &str = "com.epicgames.launcher://store/";
pub const URI_GOG_GAME: &str = "goggalaxy://openGameView/<id>";
pub const URI_APPS: &str = "ms-settings:appsfeatures";

#[derive(Debug, PartialEq)]
pub struct Handoff {
    pub uri: String,
    pub launcher: &'static str,
    pub kind: &'static str,
}

pub fn handoff(route: &GameRoute) -> Result<Handoff> {
    let id = |pattern: &Regex| -> Result<&str> {
        route
            .app_id
            .as_deref()
            .filter(|id| pattern.is_match(id))
            .ok_or_else(|| anyhow!("This game's launcher id is not valid."))
    };
    match route.source_id.as_str() {
        "steam" => Ok(Handoff {
            uri: URI_STEAM_UNINSTALL.replace("<id>", id(&STEAM_APP_ID)?),
            launcher: "Steam",
            kind: "uninstall",
        }),
        "epic" => Ok(Handoff {
            uri: URI_EPIC_LIBRARY.to_owned(),
            launcher: "Epic Games Launcher",
            kind: "library",
        }),
        "gog-galaxy" => Ok(Handoff {
            uri: URI_GOG_GAME.replace("<id>", id(&GOG_ID)?),
            launcher: "GOG Galaxy",
            kind: "library",
        }),
        "rom" => bail!("Games played in an emulator are not installed by a launcher."),
        _ => Ok(Handoff {
            uri: URI_APPS.to_owned(),
            launcher: "Windows Installed apps",
            kind: "apps",
        }),
    }
}

fn uninstall_info(game: &Game) -> Option<UninstallInfo> {
    game.routes.iter().enumerate().find_map(|(index, route)| {
        if route.installed != Some(true) {
            return None;
        }
        let h = handoff(route).ok()?;
        Some(UninstallInfo {
            route_index: index,
            launcher: h.launcher.to_owned(),
            kind: h.kind,
        })
    })
}

pub fn handoff_prompt(title: &str, h: &Handoff) -> String {
    let title = crate::validation::display_text(title, 80);
    let what = match h.kind {
        "uninstall" => crate::messages::tr(
            "Open {1}'s uninstall dialog for {2}?",
            &[h.launcher, &title],
        ),
        "library" => crate::messages::tr(
            "Open {1} so you can uninstall {2} from its library?",
            &[h.launcher, &title],
        ),
        _ => crate::messages::tr("Open {1} so you can uninstall {2}?", &[h.launcher, &title]),
    };
    crate::messages::tr("{1} GameLobbies does not delete anything itself.", &[&what])
}

#[tauri::command]
pub async fn storage_uninstall(
    window: WebviewWindow,
    state: State<'_, AppState>,
    game_id: String,
    route_index: i64,
) -> CmdResult<()> {
    if !(0..128).contains(&route_index) || game_id.len() > 512 {
        return Err("Uninstall request is invalid.".into());
    }
    let game = db::get_game(&state.db.lock(), &game_id)
        .map_err(err)?
        .ok_or("Game not found.")?;
    let route = game
        .routes
        .get(route_index as usize)
        .ok_or("Game route not found.")?;
    let h = handoff(route).map_err(err)?;
    if h.uri != URI_APPS {
        crate::launch::validate_launch_uri(&h.uri).map_err(err)?;
    }
    let prompt = handoff_prompt(&game.title, &h);
    if !crate::local_commands::confirm_natively(&window, "Uninstall game", &prompt, "Open").await {
        return Ok(());
    }
    platform::shell_open(h.uri).await.map_err(err)
}

#[tauri::command]
pub async fn storage_list(state: State<'_, AppState>) -> CmdResult<StorageReport> {
    report(&state.db.lock()).map_err(err)
}

static RESCANNING: AtomicBool = AtomicBool::new(false);

struct RescanGuard;
impl RescanGuard {
    fn take() -> Option<Self> {
        (!RESCANNING.swap(true, Ordering::SeqCst)).then_some(Self)
    }
}
impl Drop for RescanGuard {
    fn drop(&mut self) {
        RESCANNING.store(false, Ordering::SeqCst);
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress<'a> {
    done: usize,
    total: usize,
    title: &'a str,
}

struct Job {
    game_id: String,
    title: String,
    routes: Vec<(GameRoute, String)>,
}

#[tauri::command]
pub async fn storage_rescan(app: AppHandle) -> CmdResult<StorageReport> {
    let Some(guard) = RescanGuard::take() else {
        return Err("A size scan is already running.".into());
    };
    let jobs: Vec<Job> = {
        let state = app.state::<AppState>();
        let games = db::all_games(&state.db.lock()).map_err(err)?;
        games
            .iter()
            .filter(|g| is_installed(g))
            .map(|g| Job {
                game_id: g.id.clone(),
                title: g.title.clone(),
                routes: install_paths(g)
                    .into_iter()
                    .map(|(r, p)| (r.clone(), p))
                    .collect(),
            })
            .collect()
    };
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let state = handle.state::<AppState>();
        let started = Instant::now();
        let total = jobs.len();
        for (done, job) in jobs.iter().enumerate() {
            let _ = handle.emit(
                "storage:progress",
                Progress {
                    done,
                    total,
                    title: &job.title,
                },
            );
            if started.elapsed() > RESCAN_TIME {
                break;
            }
            for (route, path) in &job.routes {
                let result = measure_route(route, path);
                let conn = state.db.lock();
                match result {
                    Ok(size) => {
                        let _ = put_size(&conn, &job.game_id, path, &size, now_ms());
                    }
                    Err(_) => {
                        let _ = conn.execute(
                            "DELETE FROM install_sizes WHERE gameId=? AND path=?",
                            params![job.game_id, path],
                        );
                    }
                }
            }
        }
        let _ = handle.emit(
            "storage:progress",
            Progress {
                done: total,
                total,
                title: "",
            },
        );
        let result = report(&state.db.lock());
        result
    })
    .await
    .map_err(err)?
    .map_err(err)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameAddedEntry {
    pub game_id: String,
    pub added_at: i64,
    pub seen: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentGame {
    pub game_id: String,
    pub added_at: i64,
}

pub fn recent(conn: &Connection, now: i64) -> Result<Vec<RecentGame>> {
    let mut stmt = conn.prepare(
        "SELECT a.gameId,a.addedAt FROM game_added a JOIN games g ON g.id=a.gameId
         WHERE a.seen=0 AND a.addedAt>=? ORDER BY a.addedAt DESC,g.title LIMIT ?",
    )?;
    let rows = stmt
        .query_map(
            params![now - RECENT_DAYS * DAY_MS, RECENT_LIMIT as i64],
            |r| {
                Ok(RecentGame {
                    game_id: r.get(0)?,
                    added_at: r.get(1)?,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn mark_seen(conn: &Connection, game_id: Option<&str>) -> Result<()> {
    match game_id {
        Some(id) => conn.execute("UPDATE game_added SET seen=1 WHERE gameId=?", [id])?,
        None => conn.execute("UPDATE game_added SET seen=1 WHERE seen=0", [])?,
    };
    Ok(())
}

pub fn all_added(conn: &Connection) -> Result<Vec<GameAddedEntry>> {
    let mut stmt = conn.prepare("SELECT gameId,addedAt,seen FROM game_added ORDER BY gameId")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(GameAddedEntry {
                game_id: r.get(0)?,
                added_at: r.get(1)?,
                seen: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn restore_added(
    conn: &Connection,
    game_ids: &[&str],
    entries: Option<&[GameAddedEntry]>,
) -> Result<()> {
    for id in game_ids {
        mark_seen(conn, Some(id))?;
    }
    for e in entries.unwrap_or_default() {
        conn.execute(
            "UPDATE game_added SET addedAt=?,seen=? WHERE gameId=?",
            params![e.added_at, e.seen, e.game_id],
        )?;
    }
    Ok(())
}

#[tauri::command]
pub async fn recent_list(state: State<'_, AppState>) -> CmdResult<Vec<RecentGame>> {
    recent(&state.db.lock(), now_ms()).map_err(err)
}

#[tauri::command]
pub async fn recent_dismiss(
    state: State<'_, AppState>,
    game_id: Option<String>,
) -> CmdResult<Vec<RecentGame>> {
    if game_id.as_ref().is_some_and(|id| id.len() > 512) {
        return Err("Game id is invalid.".into());
    }
    let conn = state.db.lock();
    mark_seen(&conn, game_id.as_deref()).map_err(err)?;
    recent(&conn, now_ms()).map_err(err)
}

#[cfg(test)]
#[path = "storage.tests.rs"]
mod tests;
