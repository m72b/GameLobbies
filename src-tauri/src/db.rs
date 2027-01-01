// SQLite library storage. The schema is unchanged from the Electron build, so existing
// `library.sqlite` files open as they are.
// Migrations are idempotent: they add tables and nullable columns without changing `user_version`
// (older builds ignore them), cleanups run on every start and write only when something is left, and
// a copy of the library is made before a migration first changes it. The library is opened after
// `quick_check`; a damaged one goes through `dbrepair`. A library written by a newer version is
// opened but not cleaned up.

use crate::types::*;
#[cfg(test)]
use anyhow::bail;
use anyhow::{anyhow, Context, Result};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const GAMES_TABLE: &str = "CREATE TABLE games(id TEXT PRIMARY KEY,title TEXT NOT NULL COLLATE NOCASE,cover TEXT,defaultCover TEXT,store TEXT NOT NULL,genre TEXT,playtimeMinutes INTEGER NOT NULL DEFAULT 0,playtimeSeconds INTEGER NOT NULL DEFAULT 0,lastPlayed INTEGER,hidden INTEGER NOT NULL DEFAULT 0,favorite INTEGER NOT NULL DEFAULT 0,routes TEXT NOT NULL DEFAULT '[]')";

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    #[cfg(test)]
    pub fn open(file: &Path) -> Result<Self> {
        Ok(Self::open_checked(file, None)?.0)
    }

    pub fn open_checked(
        file: &Path,
        screenshots_dir: Option<&Path>,
    ) -> Result<(Self, Option<crate::dbrepair::RepairNotice>)> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let (conn, notice) = crate::dbrepair::open_or_repair(file, screenshots_dir)?;
        migrate(&conn, Some(file))?;
        Ok((
            Self {
                conn: Mutex::new(conn),
            },
            notice,
        ))
    }

    #[cfg(test)]
    pub fn memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        migrate(&conn, None)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    #[cfg(test)]
    pub fn lock_within(&self, wait: std::time::Duration) -> MutexGuard<'_, Connection> {
        let until = std::time::Instant::now() + wait;
        loop {
            match self.conn.try_lock() {
                Ok(guard) => return guard,
                Err(std::sync::TryLockError::Poisoned(p)) => return p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => panic!("deadlock: the library database is already locked"),
            }
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub(crate) fn create_schema(db: &Connection) -> Result<()> {
    migrate(db, None)
}

fn migration_backup(db: &Connection, file: &Path, kind: &str) -> Result<()> {
    let backup = file.with_file_name(format!(
        "library.sqlite.pre-{kind}-migration-{}.bak",
        now_ms()
    ));
    crate::dbrepair::backup_to(db, &backup)
        .context("Could not back up the library before its database migration.")
}

fn migrate(db: &Connection, file: Option<&Path>) -> Result<()> {
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    db.pragma_update(None, "secure_delete", "ON")?;
    db.execute_batch(&format!(
        "{};
        CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS emulators(id TEXT PRIMARY KEY,name TEXT NOT NULL,executable TEXT NOT NULL,args TEXT NOT NULL,romFolders TEXT NOT NULL,extensions TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS plugins(id TEXT PRIMARY KEY,manifest TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS library_connections(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS secrets(key TEXT PRIMARY KEY,value BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS play_sessions(id INTEGER PRIMARY KEY,gameId TEXT NOT NULL,startedAt INTEGER NOT NULL,endedAt INTEGER,seconds INTEGER NOT NULL DEFAULT 0,source TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS play_sessions_game ON play_sessions(gameId,startedAt);
        CREATE TABLE IF NOT EXISTS game_art(gameId TEXT PRIMARY KEY,hero TEXT NOT NULL DEFAULT '[]',logo TEXT NOT NULL DEFAULT '[]',prefs TEXT NOT NULL DEFAULT '',fetchedAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS game_page_custom(gameId TEXT PRIMARY KEY,hero TEXT,logo TEXT,logoPosition TEXT NOT NULL DEFAULT 'bottom-left',logoScale REAL NOT NULL DEFAULT 1,updatedAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS library_roots(id TEXT PRIMARY KEY,kind TEXT NOT NULL,path TEXT NOT NULL,enabled INTEGER NOT NULL DEFAULT 1,addedAt INTEGER NOT NULL,lastScanAt INTEGER,lastResult TEXT);
        CREATE TABLE IF NOT EXISTS scan_review(id TEXT PRIMARY KEY,kind TEXT NOT NULL,key TEXT NOT NULL UNIQUE,rootId TEXT,details TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'open',resolution TEXT,createdAt INTEGER NOT NULL,updatedAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS scan_ignore(kind TEXT NOT NULL,key TEXT NOT NULL,path TEXT NOT NULL,addedAt INTEGER NOT NULL,PRIMARY KEY(kind,key));
        CREATE TABLE IF NOT EXISTS local_exe_choice(folderKey TEXT PRIMARY KEY,executable TEXT NOT NULL,chosenAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS game_shortcuts(gameId TEXT,source TEXT,target TEXT,role TEXT,details TEXT NOT NULL,PRIMARY KEY(gameId,source,target,role));
        CREATE TABLE IF NOT EXISTS local_shortcut_ok(shortcutKey TEXT PRIMARY KEY,target TEXT NOT NULL,arguments TEXT NOT NULL,confirmedAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS cover_cache(url TEXT PRIMARY KEY,file TEXT NOT NULL,fetchedAt INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS cover_cache_file ON cover_cache(file);
        CREATE TABLE IF NOT EXISTS cover_failures(url TEXT PRIMARY KEY,failedAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS game_metadata(gameId TEXT PRIMARY KEY,igdbId INTEGER,json TEXT,fetchedAt INTEGER NOT NULL,source TEXT NOT NULL DEFAULT 'auto');
        CREATE TABLE IF NOT EXISTS game_screenshots(id TEXT PRIMARY KEY,gameId TEXT NOT NULL,file TEXT NOT NULL,hash TEXT NOT NULL,width INTEGER NOT NULL,height INTEGER NOT NULL,addedAt INTEGER NOT NULL,source TEXT NOT NULL DEFAULT 'user',originalPath TEXT,UNIQUE(gameId,hash));
        CREATE INDEX IF NOT EXISTS game_screenshots_game ON game_screenshots(gameId,addedAt);
        CREATE TABLE IF NOT EXISTS game_notes(gameId TEXT PRIMARY KEY,rating REAL,notes TEXT NOT NULL DEFAULT '',updatedAt INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS game_memories(id INTEGER PRIMARY KEY,gameId TEXT NOT NULL,date TEXT NOT NULL,text TEXT NOT NULL,screenshotId TEXT,createdAt INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS game_memories_game ON game_memories(gameId,date);
        CREATE TABLE IF NOT EXISTS game_input(gameId TEXT PRIMARY KEY,support TEXT NOT NULL DEFAULT 'unknown',supportSource TEXT NOT NULL DEFAULT '',preferred TEXT NOT NULL DEFAULT '',notes TEXT NOT NULL DEFAULT '',updatedAt INTEGER NOT NULL,steamCheckedAt INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS install_sizes(gameId TEXT NOT NULL,path TEXT NOT NULL,bytes INTEGER NOT NULL,measuredAt INTEGER NOT NULL,partial INTEGER NOT NULL DEFAULT 0,source TEXT NOT NULL DEFAULT 'scan',PRIMARY KEY(gameId,path));
        CREATE TABLE IF NOT EXISTS game_added(gameId TEXT PRIMARY KEY,addedAt INTEGER NOT NULL,seen INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS custom_launchers(id TEXT PRIMARY KEY,name TEXT NOT NULL,iconKind TEXT NOT NULL,iconValue TEXT NOT NULL,color TEXT NOT NULL,executable TEXT NOT NULL,argsTemplate TEXT NOT NULL DEFAULT '',targetKind TEXT NOT NULL,workingDir TEXT,sortOrder INTEGER NOT NULL DEFAULT 0,createdAt INTEGER NOT NULL);",
        GAMES_TABLE.replace("CREATE TABLE games", "CREATE TABLE IF NOT EXISTS games")
    ))?;
    db.execute_batch(
        "INSERT OR IGNORE INTO game_shortcuts(gameId,source,target,role,details) SELECT gameId,source,target,'selected','Shortcut' FROM game_shortcuts WHERE role='play';
         UPDATE OR REPLACE game_shortcuts SET role='type:Shortcut' WHERE role='play';",
    )?;
    let columns: HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('games')")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !columns.contains("playtimeSeconds") {
        db.execute_batch(
            "ALTER TABLE games ADD COLUMN playtimeSeconds INTEGER NOT NULL DEFAULT 0;
             UPDATE games SET playtimeSeconds=playtimeMinutes*60;",
        )?;
    }
    let emulator_columns: HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('emulators')")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for (name, definition) in [
        ("systems", "TEXT NOT NULL DEFAULT '[]'"),
        ("enabled", "INTEGER NOT NULL DEFAULT 1"),
        ("source", "TEXT NOT NULL DEFAULT 'manual'"),
        ("detectedAs", "TEXT"),
        ("addedAt", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !emulator_columns.contains(name) {
            db.execute_batch(&format!(
                "ALTER TABLE emulators ADD COLUMN {name} {definition};"
            ))?;
        }
    }
    let schema: String = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='games'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default();
    let unique_title =
        regex::Regex::new(r"(?i)title\s+TEXT\s+NOT\s+NULL\s+COLLATE\s+NOCASE\s+UNIQUE")?;
    if unique_title.is_match(&schema) {
        if let Some(file) = file {
            migration_backup(db, file, "title")?;
        }
        db.execute_batch(&format!(
            "BEGIN;
             ALTER TABLE games RENAME TO games_unique_title_old;
             {GAMES_TABLE};
             INSERT INTO games(id,title,cover,defaultCover,store,genre,playtimeMinutes,playtimeSeconds,lastPlayed,hidden,favorite,routes) SELECT id,title,cover,defaultCover,store,genre,playtimeMinutes,playtimeSeconds,lastPlayed,hidden,favorite,routes FROM games_unique_title_old;
             DROP TABLE games_unique_title_old;
             COMMIT;"
        ))?;
    }
    let root_columns: HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('library_roots')")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !root_columns.contains("launcherId") {
        db.execute_batch("ALTER TABLE library_roots ADD COLUMN launcherId TEXT;")?;
    }
    crate::launchers::migrate(db)?;
    crate::links::migrate(db)?;
    crate::stats::migrate(db)?;
    crate::sessions::migrate(db)?;
    crate::wikimedia::migrate(db)?;
    crate::achievements::migrate(db)?;
    crate::screenshots::migrate(db)?;
    crate::backloggd::migrate(db)?;
    crate::save_backups::migrate(db)?;
    crate::collections::migrate(db)?;
    crate::backlog::migrate(db)?;
    crate::reviews::migrate(db)?;
    crate::beat_times::migrate(db)?;
    crate::blocked::migrate(db)?;
    db.execute(
        "INSERT OR IGNORE INTO settings(key,value) VALUES(?,?)",
        params!["app", serde_json::to_string(&Settings::default())?],
    )?;
    crate::storage::prepare(db)?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        log::warn!(
            "The library was last used by a newer GameLobbies (schema {version}, this version knows {SCHEMA_VERSION}); skipping upgrade steps."
        );
        return Ok(());
    }
    remove_store_accounts(db, file, version)?;
    Ok(())
}

pub const SCHEMA_VERSION: i64 = 1;

struct StoreAccountCleanup {
    secrets: Vec<&'static str>,
    connections: Option<ConnectionValues>,
    routes: Vec<(String, Vec<GameRoute>)>,
}

impl StoreAccountCleanup {
    fn is_empty(&self) -> bool {
        self.secrets.is_empty() && self.connections.is_none() && self.routes.is_empty()
    }
}

fn plan_store_account_cleanup(db: &Connection) -> Result<StoreAccountCleanup> {
    let mut secrets = Vec::new();
    for name in crate::secrets::RETIRED_SECRETS {
        if read_secret(db, name)?.is_some() {
            secrets.push(*name);
        }
    }
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM library_connections WHERE key='main'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let retired_keys = stored
        .as_deref()
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(s).ok())
        .is_some_and(|map| map.contains_key("steamId") || map.contains_key("legendaryPath"));
    let connections = if retired_keys {
        Some(get_connection_values(db)?)
    } else {
        None
    };
    let mut routes = Vec::new();
    for row in all_rows(db)? {
        let next: Vec<GameRoute> = row.routes.iter().map(without_legendary).collect();
        if next != row.routes {
            routes.push((row.id, next));
        }
    }
    Ok(StoreAccountCleanup {
        secrets,
        connections,
        routes,
    })
}

fn remove_store_accounts(db: &Connection, file: Option<&Path>, version: i64) -> Result<()> {
    let plan = plan_store_account_cleanup(db)?;
    if plan.is_empty() {
        if version < SCHEMA_VERSION {
            db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        return Ok(());
    }
    if let Some(file) = file {
        migration_backup(db, file, "store-accounts")?;
    }
    let tx = db.unchecked_transaction()?;
    for name in &plan.secrets {
        tx.execute("DELETE FROM secrets WHERE key=?", [name])?;
    }
    if let Some(values) = &plan.connections {
        put_connection_values(&tx, values)?;
    }
    for (id, routes) in &plan.routes {
        tx.execute(
            "UPDATE games SET routes=? WHERE id=?",
            params![serde_json::to_string(routes)?, id],
        )?;
    }
    if version < SCHEMA_VERSION {
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn without_legendary(route: &GameRoute) -> GameRoute {
    let mut next = route.clone();
    if route.source_id != "epic" {
        return next;
    }
    let legendary_state = next
        .install_states
        .as_mut()
        .and_then(|states| states.remove("epic-legendary"))
        .is_some();
    if legendary_state {
        let states = next.install_states.clone().unwrap_or_default();
        next.installed = Some(states.values().any(|v| *v));
    }
    if non_empty(&route.launch_args).is_some() {
        next.launch_args = None;
        if !legendary_state && next.install_states.as_ref().is_none_or(|s| s.is_empty()) {
            next.installed = Some(false);
        }
        let action = if next.installed == Some(true) {
            "launch"
        } else {
            "install"
        };
        next.launch_target = match non_empty(&route.app_id) {
            Some(app) => crate::importers::epic::launch_uri(app, action),
            None => "com.epicgames.launcher://store".into(),
        };
    }
    if next.installed == Some(false) {
        next.install_path = None;
    }
    next
}

#[derive(Clone, Debug, Default)]
struct GameRow {
    id: String,
    title: Option<String>,
    cover: Option<String>,
    default_cover: Option<String>,
    store: Option<String>,
    genre: Option<String>,
    playtime_minutes: i64,
    playtime_seconds: Option<i64>,
    last_played: Option<i64>,
    hidden: bool,
    favorite: bool,
    routes: Vec<GameRoute>,
}

impl GameRow {
    fn seconds(&self) -> i64 {
        self.playtime_seconds.unwrap_or(self.playtime_minutes * 60)
    }
}

fn col_int(row: &Row, name: &str) -> rusqlite::Result<Option<i64>> {
    Ok(match row.get_ref(name)? {
        ValueRef::Integer(i) => Some(i),
        ValueRef::Real(f) if f.is_finite() => Some(f.floor() as i64),
        ValueRef::Text(t) => std::str::from_utf8(t)
            .ok()
            .and_then(|s| s.trim().parse().ok()),
        _ => None,
    })
}

fn col_text(row: &Row, name: &str) -> rusqlite::Result<Option<String>> {
    Ok(match row.get_ref(name)? {
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(f.to_string()),
        _ => None,
    })
}

fn parse_routes(raw: Option<String>) -> Vec<GameRoute> {
    raw.filter(|s| !s.is_empty())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn read_row(row: &Row) -> rusqlite::Result<GameRow> {
    Ok(GameRow {
        id: col_text(row, "id")?.unwrap_or_default(),
        title: col_text(row, "title")?,
        cover: col_text(row, "cover")?,
        default_cover: col_text(row, "defaultCover")?,
        store: col_text(row, "store")?,
        genre: col_text(row, "genre")?,
        playtime_minutes: col_int(row, "playtimeMinutes")?.unwrap_or(0),
        playtime_seconds: col_int(row, "playtimeSeconds")?,
        last_played: col_int(row, "lastPlayed")?,
        hidden: col_int(row, "hidden")?.unwrap_or(0) != 0,
        favorite: col_int(row, "favorite")?.unwrap_or(0) != 0,
        routes: parse_routes(col_text(row, "routes")?),
    })
}

fn row_to_game(r: GameRow) -> Game {
    let seconds = r.seconds();
    let some = |v: Option<String>| v.filter(|s| !s.is_empty());
    Game {
        id: r.id,
        title: r.title.unwrap_or_default(),
        cover: some(r.cover),
        default_cover: some(r.default_cover),
        store: r.store.unwrap_or_default(),
        genre: some(r.genre),
        playtime_minutes: seconds.div_euclid(60),
        playtime_seconds: Some(seconds),
        last_played: r.last_played.filter(|v| *v != 0),
        hidden: r.hidden,
        favorite: r.favorite,
        routes: r.routes,
    }
}

fn all_rows(db: &Connection) -> Result<Vec<GameRow>> {
    let mut stmt = db.prepare("SELECT * FROM games")?;
    let rows = stmt
        .query_map([], read_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn get_row(db: &Connection, id: &str) -> Result<Option<GameRow>> {
    Ok(db
        .query_row("SELECT * FROM games WHERE id=?", [id], read_row)
        .optional()?)
}

pub fn all_games(db: &Connection) -> Result<Vec<Game>> {
    let mut stmt = db.prepare("SELECT * FROM games ORDER BY title COLLATE NOCASE")?;
    let rows = stmt
        .query_map([], read_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(row_to_game).collect())
}

pub fn get_game(db: &Connection, id: &str) -> Result<Option<Game>> {
    Ok(get_row(db, id)?.map(row_to_game))
}

pub fn game_count(db: &Connection) -> Result<usize> {
    Ok(db.query_row("SELECT COUNT(*) FROM games", [], |row| row.get::<_, i64>(0))? as usize)
}

fn persist_game(db: &Connection, game: &GamePatch) -> Result<GameRow> {
    let old = get_row(db, &game.id)?;
    if old.is_none() {
        crate::links::release_member(db, &game.id)?;
    }
    let old_ref = old.as_ref();
    let previous_seconds = old_ref.map(GameRow::seconds).unwrap_or(0);
    let seconds = game
        .playtime_seconds
        .or(game.playtime_minutes.map(|m| m * 60))
        .unwrap_or(previous_seconds);
    let previous_title = old_ref
        .and_then(|o| o.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Untitled".into());
    let previous_store = old_ref
        .and_then(|o| o.store.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Custom".into());
    let row = GameRow {
        id: game.id.clone(),
        title: Some(
            game.title
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or(previous_title),
        ),
        cover: game
            .cover
            .clone()
            .or_else(|| old_ref.and_then(|o| o.cover.clone())),
        default_cover: game
            .default_cover
            .clone()
            .or_else(|| old_ref.and_then(|o| o.default_cover.clone())),
        store: Some(
            game.store
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or(previous_store),
        ),
        genre: game
            .genre
            .clone()
            .or_else(|| old_ref.and_then(|o| o.genre.clone())),
        playtime_minutes: seconds.div_euclid(60),
        playtime_seconds: Some(seconds),
        last_played: game.last_played.or(old_ref.and_then(|o| o.last_played)),
        hidden: game.hidden.unwrap_or(old_ref.is_some_and(|o| o.hidden)),
        favorite: game.favorite.unwrap_or(old_ref.is_some_and(|o| o.favorite)),
        routes: game
            .routes
            .clone()
            .unwrap_or_else(|| old_ref.map(|o| o.routes.clone()).unwrap_or_default()),
    };
    db.execute(
        "INSERT INTO games(id,title,cover,defaultCover,store,genre,playtimeMinutes,playtimeSeconds,lastPlayed,hidden,favorite,routes)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(id) DO UPDATE SET title=excluded.title,cover=excluded.cover,defaultCover=excluded.defaultCover,store=excluded.store,genre=excluded.genre,playtimeMinutes=excluded.playtimeMinutes,playtimeSeconds=excluded.playtimeSeconds,lastPlayed=excluded.lastPlayed,hidden=excluded.hidden,favorite=excluded.favorite,routes=excluded.routes",
        params![
            row.id,
            row.title,
            row.cover,
            row.default_cover,
            row.store,
            row.genre,
            row.playtime_minutes,
            seconds,
            row.last_played,
            row.hidden as i64,
            row.favorite as i64,
            serde_json::to_string(&row.routes)?,
        ],
    )?;
    Ok(row)
}

pub(crate) fn save_patch(db: &Connection, game: &GamePatch) -> Result<()> {
    persist_game(db, game).map(drop)
}

pub fn save_game(db: &Connection, game: &GamePatch) -> Result<Vec<Game>> {
    persist_game(db, game)?;
    all_games(db)
}

pub fn route_identity(route: &GameRoute) -> String {
    let key = non_empty(&route.app_id).unwrap_or(&route.launch_target);
    format!("{}:{}", route.source_id.to_lowercase(), key.to_lowercase())
}

pub fn merge_route(existing: &GameRoute, incoming: &GameRoute) -> GameRoute {
    let mut combined = incoming.clone();
    combined.app_id = incoming.app_id.clone().or_else(|| existing.app_id.clone());
    let same_program = !incoming
        .source_id
        .eq_ignore_ascii_case(crate::local::LOCAL_SOURCE)
        || matches!(
            (
                crate::tracker::normalize_path(&existing.launch_target),
                crate::tracker::normalize_path(&incoming.launch_target),
            ),
            (Some(a), Some(b)) if a == b
        );
    combined.launch_args = incoming
        .launch_args
        .clone()
        .or_else(|| existing.launch_args.clone().filter(|_| same_program));
    combined.install_path = incoming
        .install_path
        .clone()
        .or_else(|| existing.install_path.clone());
    combined.owned = if existing.owned == Some(true) || incoming.owned == Some(true) {
        Some(true)
    } else if existing.owned.is_some() || incoming.owned.is_some() {
        Some(false)
    } else {
        None
    };
    let mut states = existing.install_states.clone().unwrap_or_default();
    states.extend(incoming.install_states.clone().unwrap_or_default());
    combined.installed = if !states.is_empty() {
        Some(states.values().any(|v| *v))
    } else {
        incoming.installed.or(existing.installed)
    };
    combined.install_states = Some(states);
    combined.playtime_minutes = match (existing.playtime_minutes, incoming.playtime_minutes) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let last = existing
        .last_played
        .unwrap_or(0)
        .max(incoming.last_played.unwrap_or(0));
    combined.last_played = (last != 0).then_some(last);
    combined.emulator_id = existing
        .emulator_id
        .clone()
        .or_else(|| incoming.emulator_id.clone());
    combined.system = incoming.system.clone().or_else(|| existing.system.clone());
    combined.launcher_id = incoming
        .launcher_id
        .clone()
        .or_else(|| existing.launcher_id.clone());
    combined.assigned = if combined.launcher_id == existing.launcher_id {
        existing.assigned.or(incoming.assigned)
    } else {
        incoming.assigned
    };
    combined.name = existing.name.clone().or_else(|| incoming.name.clone());
    combined
}

pub(crate) fn merge_routes_into(routes: &mut Vec<GameRoute>, incoming: &[GameRoute]) {
    for route in incoming {
        let identity = route_identity(route);
        match routes.iter().position(|r| route_identity(r) == identity) {
            Some(index) => routes[index] = merge_route(&routes[index], route),
            None => routes.push(route.clone()),
        }
    }
}

pub fn upsert_imported_games(db: &mut Connection, games: &[Game]) -> Result<()> {
    let blocked = crate::blocked::Blocks::load(db)?;
    let allowed;
    let games = if blocked.is_empty() {
        games
    } else {
        allowed = crate::blocked::without_blocked(games, &blocked);
        &allowed
    };
    let rows = all_rows(db)?;
    let mut by_id: HashMap<String, GameRow> = HashMap::new();
    let mut by_route: HashMap<String, String> = HashMap::new();
    for row in rows {
        for route in &row.routes {
            by_route
                .entry(route_identity(route))
                .or_insert_with(|| row.id.clone());
        }
        by_id.insert(row.id.clone(), row);
    }
    let tx = db.transaction()?;
    for game in games {
        let existing_id = if by_id.contains_key(&game.id) {
            Some(game.id.clone())
        } else {
            game.routes
                .iter()
                .find_map(|route| by_route.get(&route_identity(route)).cloned())
        };
        let Some(existing) = existing_id.and_then(|id| by_id.get(&id).cloned()) else {
            let mut row = persist_game(&tx, &GamePatch::from(game))?;
            row.playtime_seconds =
                Some(game.playtime_seconds.unwrap_or(game.playtime_minutes * 60));
            row.playtime_minutes = game.playtime_minutes;
            for route in &game.routes {
                by_route.insert(route_identity(route), game.id.clone());
            }
            by_id.insert(game.id.clone(), row);
            continue;
        };
        let mut routes = existing.routes.clone();
        merge_routes_into(&mut routes, &game.routes);
        let imported = game.playtime_seconds.unwrap_or(game.playtime_minutes * 60);
        let seconds = existing.seconds().max(imported);
        let last = existing
            .last_played
            .unwrap_or(0)
            .max(game.last_played.unwrap_or(0));
        let pick = |a: &Option<String>, b: &Option<String>| {
            non_empty(a).or(non_empty(b)).map(str::to_owned)
        };
        let row = persist_game(
            &tx,
            &GamePatch {
                cover: pick(&existing.cover, &game.cover),
                default_cover: pick(&existing.default_cover, &game.default_cover),
                genre: pick(&existing.genre, &game.genre),
                playtime_seconds: Some(seconds),
                playtime_minutes: Some(seconds.div_euclid(60)),
                last_played: (last != 0).then_some(last),
                routes: Some(routes.clone()),
                ..GamePatch::new(existing.id.clone())
            },
        )?;
        for route in &routes {
            by_route.insert(route_identity(route), existing.id.clone());
        }
        by_id.insert(existing.id.clone(), row);
    }
    tx.commit()?;
    Ok(())
}

fn legacy_install_sources(source_id: &str) -> &'static [&'static str] {
    match source_id {
        "steam-installed" => &["steam"],
        "epic-installed" => &["epic"],
        "ea-registry" => &["ea-registry"],
        "battlenet-registry" => &["battlenet-registry"],
        "ubisoft-registry" => &["ubisoft-registry"],
        "amazon-registry" => &["amazon-registry"],
        "itch-installed" => &["itch-installed"],
        "xbox-appx" => &["xbox-appx"],
        "gog-galaxy" => &["gog-galaxy"],
        _ => &[],
    }
}

const LOCAL_ONLY_SOURCES: [&str; 6] = [
    "ea-registry",
    "battlenet-registry",
    "ubisoft-registry",
    "amazon-registry",
    "itch-installed",
    "xbox-appx",
];

fn customized_game_ids(db: &Connection) -> Result<HashSet<String>> {
    let mut stmt = db
        .prepare("SELECT gameId FROM game_page_custom UNION SELECT gameId FROM game_links UNION SELECT gameId FROM game_screenshots UNION SELECT gameId FROM game_notes UNION SELECT gameId FROM game_memories UNION SELECT gameId FROM game_input WHERE supportSource='user' OR preferred<>'' OR notes<>'' UNION SELECT gameId FROM game_achievement_source UNION SELECT gameId FROM retro_match WHERE chosenBy='user' UNION SELECT gameId FROM save_mappings UNION SELECT gameId FROM save_snapshots UNION SELECT gameId FROM collection_games UNION SELECT gameId FROM game_status UNION SELECT gameId FROM game_completions UNION SELECT gameId FROM game_reviews UNION SELECT gameId FROM game_beat_times")?;
    let ids = stmt
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

fn has_user_data(row: &GameRow, customized: &HashSet<String>) -> bool {
    let route_stats = row
        .routes
        .iter()
        .any(|r| r.playtime_minutes.unwrap_or(0) > 0 || r.last_played.is_some());
    customized.contains(&row.id)
        || row.favorite
        || row.hidden
        || row.seconds() > 0
        || row.last_played.is_some()
        || route_stats
        || non_empty(&row.genre).is_some()
        || (non_empty(&row.cover).is_some() && row.cover != row.default_cover)
        || row.routes.iter().any(|r| r.emulator_id.is_some())
        || row.routes.iter().any(|r| r.assigned == Some(true))
        || row.routes.iter().any(|r| r.name.is_some())
}

pub fn reconcile_installed_source(
    db: &mut Connection,
    source_id: &str,
    scanned: &[Game],
) -> Result<()> {
    if scanned.is_empty() {
        return Ok(());
    }
    let active: HashSet<String> = scanned
        .iter()
        .flat_map(|g| g.routes.iter())
        .filter(|r| r.installed == Some(true))
        .map(route_identity)
        .collect();
    let rows = all_rows(db)?;
    let customized = customized_game_ids(db)?;
    let tx = db.transaction()?;
    for row in rows {
        let mut changed = false;
        let mut updated = Vec::with_capacity(row.routes.len());
        for route in &row.routes {
            let has_state = route
                .install_states
                .as_ref()
                .is_some_and(|s| s.contains_key(source_id));
            let inferred =
                !has_state && legacy_install_sources(source_id).contains(&route.source_id.as_str());
            let epic_installed_legacy = source_id == "epic-installed"
                && route.source_id == "epic"
                && non_empty(&route.launch_args).is_none()
                && route.launch_target.contains("action=launch");
            if !has_state && !inferred && !epic_installed_legacy {
                updated.push(route.clone());
                continue;
            }
            let mut next = route.clone();
            let mut states = route.install_states.clone().unwrap_or_default();
            states.insert(
                source_id.to_string(),
                active.contains(&route_identity(route)),
            );
            let installed = states.values().any(|v| *v);
            next.install_states = Some(states);
            next.installed = Some(installed);
            if !installed {
                next.install_path = None;
            }
            if (epic_installed_legacy || LOCAL_ONLY_SOURCES.contains(&source_id))
                && non_empty(&next.launch_args).is_none()
            {
                next.owned = None;
            }
            changed = true;
            if !installed && next.owned != Some(true) && !has_user_data(&row, &customized) {
                continue;
            }
            updated.push(next);
        }
        if !changed {
            continue;
        }
        if updated.is_empty() {
            delete_game_rows(&tx, &row.id)?;
        } else {
            persist_game(
                &tx,
                &GamePatch {
                    routes: Some(updated),
                    ..GamePatch::new(row.id.clone())
                },
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn installed_steam_app_ids(db: &Connection) -> Result<HashSet<String>> {
    Ok(all_rows(db)?
        .iter()
        .flat_map(|row| row.routes.iter())
        .filter(|r| r.source_id == "steam" && r.installed == Some(true))
        .filter_map(|r| non_empty(&r.app_id).map(str::to_owned))
        .collect())
}

pub fn steam_app_ids_any(db: &Connection) -> Result<HashSet<String>> {
    Ok(all_rows(db)?
        .iter()
        .flat_map(|row| row.routes.iter())
        .filter(|r| r.source_id == "steam")
        .filter_map(|r| non_empty(&r.app_id).map(str::to_owned))
        .collect())
}

pub fn drop_steam_owned(db: &mut Connection, app_ids: &HashSet<String>) -> Result<usize> {
    drop_owned(db, "steam", app_ids)
}

pub fn drop_owned(
    db: &mut Connection,
    source_id: &str,
    app_ids: &HashSet<String>,
) -> Result<usize> {
    if app_ids.is_empty() {
        return Ok(0);
    }
    let rows = all_rows(db)?;
    let mut customized = customized_game_ids(db)?;
    customized.extend(
        db.prepare("SELECT gameId FROM game_metadata WHERE source<>'auto' UNION SELECT gameId FROM wikimedia_match WHERE source='user'")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    let tx = db.transaction()?;
    let mut deleted = 0;
    for row in rows {
        let matches = |r: &GameRoute| {
            r.source_id == source_id
                && r.owned == Some(true)
                && r.installed != Some(true)
                && non_empty(&r.app_id).is_some_and(|id| app_ids.contains(id))
        };
        if !row.routes.iter().any(matches) {
            continue;
        }
        let keep = has_user_data(&row, &customized);
        let mut updated = Vec::with_capacity(row.routes.len());
        for route in &row.routes {
            if !matches(route) {
                updated.push(route.clone());
            } else if keep {
                updated.push(GameRoute {
                    owned: None,
                    ..route.clone()
                });
            }
        }
        if updated.is_empty() {
            delete_game_rows(&tx, &row.id)?;
            deleted += 1;
        } else {
            persist_game(
                &tx,
                &GamePatch {
                    routes: Some(updated),
                    ..GamePatch::new(row.id.clone())
                },
            )?;
        }
    }
    tx.commit()?;
    Ok(deleted)
}

pub fn add_tracked_playtime(
    db: &Connection,
    id: &str,
    seconds: i64,
    started_at: i64,
) -> Result<()> {
    let amount = seconds.max(0);
    if amount == 0 {
        return Ok(());
    }
    db.execute(
        "UPDATE games SET playtimeSeconds=playtimeSeconds+?1,playtimeMinutes=CAST((playtimeSeconds+?1)/60 AS INTEGER),lastPlayed=MAX(COALESCE(lastPlayed,0),?2) WHERE id=?3",
        params![amount, started_at, id],
    )?;
    Ok(())
}

pub fn mark_game_played(db: &Connection, id: &str, played_at: i64) -> Result<()> {
    db.execute(
        "UPDATE games SET lastPlayed=? WHERE id=?",
        params![played_at, id],
    )?;
    Ok(())
}

pub fn reset_playtime(db: &mut Connection) -> Result<Vec<Game>> {
    let games = all_games(db)?;
    let tx = db.transaction()?;
    tx.execute("DELETE FROM play_sessions", [])?;
    for game in games {
        let routes: Vec<GameRoute> = game
            .routes
            .into_iter()
            .map(|r| GameRoute {
                playtime_minutes: Some(0),
                last_played: None,
                ..r
            })
            .collect();
        tx.execute(
            "UPDATE games SET playtimeSeconds=0,playtimeMinutes=0,lastPlayed=NULL,routes=? WHERE id=?",
            params![serde_json::to_string(&routes)?, game.id],
        )?;
    }
    tx.commit()?;
    all_games(db)
}

pub(crate) fn delete_game_rows(db: &Connection, id: &str) -> Result<()> {
    crate::links::delete_members(db, id)?;
    crate::collections::forget_game(db, id)?;
    crate::backlog::forget_game(db, id)?;
    for sql in [
        "DELETE FROM play_sessions WHERE gameId=?",
        "DELETE FROM game_art WHERE gameId=?",
        "DELETE FROM game_page_custom WHERE gameId=?",
        "DELETE FROM game_metadata WHERE gameId=?",
        "DELETE FROM wikimedia_match WHERE gameId=?",
        "DELETE FROM game_screenshots WHERE gameId=?",
        "DELETE FROM game_notes WHERE gameId=?",
        "DELETE FROM game_memories WHERE gameId=?",
        "DELETE FROM game_reviews WHERE gameId=?",
        "DELETE FROM game_beat_times WHERE gameId=?",
        "DELETE FROM game_input WHERE gameId=?",
        "DELETE FROM game_achievement_source WHERE gameId=?",
        "DELETE FROM retro_match WHERE gameId=?",
        "DELETE FROM game_shortcuts WHERE gameId=?",
        "DELETE FROM games WHERE id=?",
    ] {
        db.execute(sql, [id])?;
    }
    Ok(())
}

pub fn remove_game(db: &Connection, id: &str) -> Result<Vec<Game>> {
    let tx = db.unchecked_transaction()?;
    delete_game_rows(&tx, id)?;
    tx.commit()?;
    all_games(db)
}

#[cfg(test)]
pub fn merge_games(db: &mut Connection, target_id: &str, source_id: &str) -> Result<Vec<Game>> {
    if target_id == source_id {
        bail!("Choose two different games to merge.");
    }
    if get_game(db, target_id)?.is_none() || get_game(db, source_id)?.is_none() {
        bail!("One of the selected games no longer exists.");
    }
    crate::links::link(db, &[target_id.to_string(), source_id.to_string()], None)?;
    all_games(db)
}

pub const TWO_WEEKS_MS: i64 = 14 * 24 * 3_600_000;

pub fn insert_session(
    db: &Connection,
    game_id: &str,
    started_at: i64,
    seconds: i64,
    source: &str,
) -> Result<Option<i64>> {
    let inserted = db.execute(
        "INSERT INTO play_sessions(gameId,startedAt,seconds,source) SELECT ?1,?2,?3,?4 WHERE EXISTS(SELECT 1 FROM games WHERE id=?1)",
        params![game_id, started_at, seconds.max(0), source],
    )?;
    Ok((inserted == 1).then(|| db.last_insert_rowid()))
}

pub fn update_session(db: &Connection, id: i64, seconds: i64) -> Result<()> {
    db.execute(
        "UPDATE play_sessions SET seconds=MAX(seconds,?2) WHERE id=?1",
        params![id, seconds],
    )?;
    Ok(())
}

pub fn close_session(db: &Connection, id: i64, ended_at: i64, seconds: i64) -> Result<()> {
    db.execute(
        "UPDATE play_sessions SET seconds=MAX(seconds,?2),endedAt=?3 WHERE id=?1",
        params![id, seconds, ended_at],
    )?;
    Ok(())
}

pub fn play_sessions(db: &Connection, game_id: &str, limit: i64) -> Result<Vec<PlaySession>> {
    let mut stmt = db.prepare(
        "SELECT id,startedAt,endedAt,seconds,source,edited,interrupted FROM play_sessions WHERE gameId=? ORDER BY startedAt DESC,id DESC LIMIT ?",
    )?;
    let rows = stmt
        .query_map(params![game_id, limit], |row| {
            Ok(PlaySession {
                id: row.get(0)?,
                started_at: row.get(1)?,
                ended_at: row.get(2)?,
                seconds: row.get(3)?,
                source: row.get(4)?,
                edited: row.get::<_, i64>(5)? != 0,
                interrupted: row.get::<_, i64>(6)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn seconds_after(started_at: i64, ended_at: Option<i64>, seconds: i64, cutoff: i64) -> i64 {
    let seconds = seconds.max(0);
    if started_at >= cutoff {
        return seconds;
    }
    let ended = ended_at
        .unwrap_or(started_at + seconds * 1000)
        .max(started_at);
    if ended <= cutoff {
        return 0;
    }
    let span = (ended - started_at) as i128;
    (seconds as i128 * (ended - cutoff) as i128 / span) as i64
}

pub fn play_stats(db: &Connection, game_id: &str, now: i64) -> Result<PlayStats> {
    let mut stmt =
        db.prepare("SELECT startedAt,endedAt,seconds FROM play_sessions WHERE gameId=?")?;
    let sessions = stmt
        .query_map([game_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cutoff = now - TWO_WEEKS_MS;
    let game = get_row(db, game_id)?;
    let session_total: i64 = sessions.iter().map(|s| s.2.max(0)).sum();
    let last_session = sessions.iter().map(|s| s.0).max();
    let last_played = match (game.as_ref().and_then(|g| g.last_played), last_session) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let tracked_total = game.as_ref().map_or(session_total, GameRow::seconds);
    let store = match get_game(db, game_id)? {
        Some(full) => crate::stats::store_time_of(db, &full, last_played)?,
        None => None,
    };
    Ok(PlayStats {
        total_seconds: store
            .as_ref()
            .map_or(tracked_total, |t| t.effective_seconds.max(tracked_total)),
        last_two_weeks_seconds: sessions
            .iter()
            .map(|&(start, end, secs)| seconds_after(start, end, secs, cutoff))
            .sum(),
        session_count: sessions.len() as i64,
        first_played: sessions.iter().map(|s| s.0).min(),
        last_played: store
            .as_ref()
            .and_then(|t| t.effective_last_played)
            .or(last_played)
            .filter(|v| *v != 0),
        store,
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CachedArt {
    pub hero: Vec<String>,
    pub logo: Vec<String>,
    pub prefs: String,
    pub fetched_at: i64,
}

pub fn cached_art(db: &Connection, game_id: &str) -> Result<Option<CachedArt>> {
    let row = db
        .query_row(
            "SELECT hero,logo,prefs,fetchedAt FROM game_art WHERE gameId=?",
            [game_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    Ok(row.map(|(hero, logo, prefs, fetched_at)| CachedArt {
        hero: serde_json::from_str(&hero).unwrap_or_default(),
        logo: serde_json::from_str(&logo).unwrap_or_default(),
        prefs,
        fetched_at,
    }))
}

pub fn put_cached_art(db: &Connection, game_id: &str, art: &CachedArt) -> Result<()> {
    db.execute(
        "INSERT INTO game_art(gameId,hero,logo,prefs,fetchedAt) SELECT ?1,?2,?3,?4,?5 WHERE EXISTS(SELECT 1 FROM games WHERE id=?1)
         ON CONFLICT(gameId) DO UPDATE SET hero=excluded.hero,logo=excluded.logo,prefs=excluded.prefs,fetchedAt=excluded.fetchedAt",
        params![
            game_id,
            serde_json::to_string(&art.hero)?,
            serde_json::to_string(&art.logo)?,
            art.prefs,
            art.fetched_at
        ],
    )?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct CachedMetadata {
    pub igdb_id: Option<i64>,
    pub json: Option<String>,
    pub fetched_at: i64,
    pub source: String,
}

pub fn cached_metadata(db: &Connection, game_id: &str) -> Result<Option<CachedMetadata>> {
    Ok(db
        .query_row(
            "SELECT igdbId,json,fetchedAt,source FROM game_metadata WHERE gameId=?",
            [game_id],
            |row| {
                Ok(CachedMetadata {
                    igdb_id: row.get(0)?,
                    json: row.get(1)?,
                    fetched_at: row.get(2)?,
                    source: row.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn put_metadata(db: &Connection, game_id: &str, entry: &CachedMetadata) -> Result<bool> {
    let source = if entry.source == "user" {
        "user"
    } else {
        "auto"
    };
    let changed = db.execute(
        "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) SELECT ?1,?2,?3,?4,?5 WHERE EXISTS(SELECT 1 FROM games WHERE id=?1)
         ON CONFLICT(gameId) DO UPDATE SET igdbId=excluded.igdbId,json=excluded.json,fetchedAt=excluded.fetchedAt,
           source=CASE WHEN game_metadata.source='user' THEN 'user' ELSE excluded.source END
         WHERE game_metadata.source<>'user' OR excluded.source='user' OR game_metadata.igdbId IS excluded.igdbId",
        params![game_id, entry.igdb_id, entry.json, entry.fetched_at, source],
    )?;
    Ok(changed > 0)
}

pub fn delete_metadata(db: &Connection, game_id: &str) -> Result<()> {
    db.execute("DELETE FROM game_metadata WHERE gameId=?", [game_id])?;
    Ok(())
}

fn read_page_custom(row: &Row) -> rusqlite::Result<GamePageCustom> {
    let art = |name: &str| -> rusqlite::Result<Option<String>> {
        Ok(col_text(row, name)?.filter(|s| !s.is_empty()))
    };
    let position = col_text(row, "logoPosition")?
        .and_then(|p| LogoPosition::parse(&p))
        .unwrap_or_default();
    let scale = match row.get_ref("logoScale")? {
        ValueRef::Real(f) => Some(f),
        ValueRef::Integer(i) => Some(i as f64),
        _ => None,
    }
    .filter(|f| valid_logo_scale(*f))
    .unwrap_or(DEFAULT_LOGO_SCALE);
    Ok(GamePageCustom {
        hero: art("hero")?,
        logo: art("logo")?,
        logo_position: position,
        logo_scale: scale,
    })
}

pub fn page_custom(db: &Connection, game_id: &str) -> Result<GamePageCustom> {
    Ok(db
        .query_row(
            "SELECT * FROM game_page_custom WHERE gameId=?",
            [game_id],
            read_page_custom,
        )
        .optional()?
        .unwrap_or_default())
}

pub fn put_page_custom(db: &Connection, game_id: &str, custom: &GamePageCustom) -> Result<bool> {
    if get_row(db, game_id)?.is_none() {
        return Ok(false);
    }
    write_page_custom(db, game_id, custom)?;
    Ok(true)
}

fn write_page_custom(db: &Connection, game_id: &str, custom: &GamePageCustom) -> Result<()> {
    if custom.is_default() {
        db.execute("DELETE FROM game_page_custom WHERE gameId=?", [game_id])?;
        return Ok(());
    }
    db.execute(
        "INSERT INTO game_page_custom(gameId,hero,logo,logoPosition,logoScale,updatedAt) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(gameId) DO UPDATE SET hero=excluded.hero,logo=excluded.logo,logoPosition=excluded.logoPosition,logoScale=excluded.logoScale,updatedAt=excluded.updatedAt",
        params![
            game_id,
            custom.hero,
            custom.logo,
            custom.logo_position.as_str(),
            custom.logo_scale,
            now_ms()
        ],
    )?;
    Ok(())
}

pub fn all_page_custom(db: &Connection) -> Result<Vec<GamePageCustomEntry>> {
    let mut stmt = db.prepare(
        "SELECT * FROM game_page_custom WHERE gameId IN (SELECT id FROM games UNION SELECT memberId FROM game_links) ORDER BY gameId",
    )?;
    let rows = stmt
        .query_map([], |row| {
            Ok(GamePageCustomEntry::new(
                &col_text(row, "gameId")?.unwrap_or_default(),
                &read_page_custom(row)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn settings_object(db: &Connection) -> Result<Map<String, Value>> {
    let mut merged = match serde_json::to_value(Settings::default())? {
        Value::Object(map) => map,
        _ => unreachable!(),
    };
    let stored: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key='app'", [], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(Value::Object(stored)) = stored.and_then(|s| serde_json::from_str(&s).ok()) {
        merged.extend(stored);
    }
    Ok(merged)
}

pub fn get_settings(db: &Connection) -> Result<Settings> {
    serde_json::from_value(Value::Object(settings_object(db)?)).or_else(|_| Ok(Settings::default()))
}

pub fn put_settings(db: &Connection, patch: Map<String, Value>) -> Result<Settings> {
    let mut next = settings_object(db)?;
    for (key, value) in patch {
        if value.is_null() {
            next.remove(&key);
        } else {
            next.insert(key, value);
        }
    }
    let settings: Settings = serde_json::from_value(Value::Object(next))
        .map_err(|e| anyhow!("Settings could not be saved: {e}"))?;
    db.execute(
        "INSERT INTO settings(key,value) VALUES('app',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [serde_json::to_string(&settings)?],
    )?;
    Ok(settings)
}

pub fn store_detection(db: &Connection) -> Result<HashMap<String, StoreDetection>> {
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM library_connections WHERE key='stores'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub fn put_store_detection(db: &Connection, found: &HashMap<String, StoreDetection>) -> Result<()> {
    let mut all = store_detection(db)?;
    all.extend(found.clone());
    db.execute(
        "INSERT INTO library_connections(key,value) VALUES('stores',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [serde_json::to_string(&all)?],
    )?;
    Ok(())
}

pub fn get_connection_values(db: &Connection) -> Result<ConnectionValues> {
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM library_connections WHERE key='main'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub fn put_connection_values(
    db: &Connection,
    input: &ConnectionValues,
) -> Result<ConnectionValues> {
    let clean = ConnectionValues {
        gog_database_path: input.gog_database_path.trim().into(),
    };
    db.execute(
        "INSERT INTO library_connections(key,value) VALUES('main',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [serde_json::to_string(&clean)?],
    )?;
    Ok(clean)
}

pub fn read_secret(db: &Connection, key: &str) -> Result<Option<Vec<u8>>> {
    Ok(db
        .query_row("SELECT value FROM secrets WHERE key=?", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

pub fn write_secret(db: &Connection, key: &str, value: &[u8]) -> Result<()> {
    db.execute(
        "INSERT INTO secrets(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn delete_secret(db: &Connection, key: &str) -> Result<()> {
    db.execute("DELETE FROM secrets WHERE key=?", [key])?;
    Ok(())
}

pub fn emulator_profiles(db: &Connection) -> Result<Vec<EmulatorProfile>> {
    let mut stmt = db.prepare(
        "SELECT id,name,executable,args,romFolders,extensions,systems,enabled,source,detectedAs,addedAt FROM emulators ORDER BY name COLLATE NOCASE,executable COLLATE NOCASE,addedAt,id",
    )?;
    let rows = stmt
        .query_map([], |row| {
            let json = |i: usize| -> rusqlite::Result<Vec<String>> {
                Ok(row
                    .get::<_, Option<String>>(i)?
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default())
            };
            Ok(EmulatorProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                executable: row.get(2)?,
                args: row.get(3)?,
                rom_folders: json(4)?,
                extensions: json(5)?,
                systems: json(6)?,
                enabled: row.get::<_, Option<i64>>(7)?.unwrap_or(1) != 0,
                source: row
                    .get::<_, Option<String>>(8)?
                    .unwrap_or_else(|| "manual".into()),
                detected_as: row.get::<_, Option<String>>(9)?.filter(|s| !s.is_empty()),
                available: false,
                needs_configuration: false,
                added_at: row.get::<_, Option<i64>>(10)?.unwrap_or(0),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|mut p| {
            p.needs_configuration = crate::emulators::needs_configuration(&p);
            p
        })
        .collect())
}

pub fn emulator_profile(db: &Connection, id: &str) -> Result<Option<EmulatorProfile>> {
    Ok(emulator_profiles(db)?.into_iter().find(|p| p.id == id))
}

pub fn save_emulator(db: &Connection, p: &EmulatorProfile) -> Result<Vec<EmulatorProfile>> {
    db.execute(
        "INSERT INTO emulators(id,name,executable,args,romFolders,extensions,systems,enabled,source,detectedAs,addedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name,executable=excluded.executable,args=excluded.args,romFolders=excluded.romFolders,extensions=excluded.extensions,systems=excluded.systems,enabled=excluded.enabled,source=excluded.source,detectedAs=excluded.detectedAs",
        params![
            p.id,
            p.name,
            p.executable,
            p.args,
            serde_json::to_string(&p.rom_folders)?,
            serde_json::to_string(&p.extensions)?,
            serde_json::to_string(&p.systems)?,
            p.enabled as i64,
            p.source,
            p.detected_as,
            if p.added_at > 0 { p.added_at } else { now_ms() },
        ],
    )?;
    emulator_profiles(db)
}

pub fn remove_emulator(db: &Connection, id: &str) -> Result<bool> {
    let Some(profile) = emulator_profile(db, id)? else {
        return Ok(false);
    };
    let tx = db.unchecked_transaction()?;
    if let Some(key) = crate::localscan::path_key(&profile.executable) {
        add_ignore(&tx, IGNORE_EMULATOR, &key, &profile.executable)?;
    }
    tx.execute("DELETE FROM emulators WHERE id=?", [id])?;
    for row in all_rows(&tx)? {
        if row
            .routes
            .iter()
            .any(|r| r.emulator_id.as_deref() == Some(id))
        {
            let routes = row
                .routes
                .iter()
                .cloned()
                .map(|mut r| {
                    if r.emulator_id.as_deref() == Some(id) {
                        r.emulator_id = None;
                    }
                    r
                })
                .collect();
            set_routes(&tx, &row.id, routes)?;
        }
    }
    tx.commit()?;
    Ok(true)
}

pub const IGNORE_EMULATOR: &str = "emulator";
pub const IGNORE_PATH: &str = "path";
pub const IGNORE_NOT_GAME: &str = "not-game";

pub fn add_ignore(db: &Connection, kind: &str, key: &str, path: &str) -> Result<()> {
    db.execute(
        "INSERT INTO scan_ignore(kind,key,path,addedAt) VALUES(?,?,?,?) ON CONFLICT(kind,key) DO NOTHING",
        params![kind, key, path, now_ms()],
    )?;
    Ok(())
}

pub fn remove_ignore(db: &Connection, kind: &str, key: &str) -> Result<bool> {
    Ok(db.execute(
        "DELETE FROM scan_ignore WHERE kind=? AND key=?",
        params![kind, key],
    )? > 0)
}

pub fn ignores(db: &Connection, kind: &str) -> Result<Vec<(String, String, i64)>> {
    let mut stmt =
        db.prepare("SELECT key,path,addedAt FROM scan_ignore WHERE kind=? ORDER BY addedAt,key")?;
    let rows = stmt
        .query_map([kind], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn ignore_keys(db: &Connection, kind: &str) -> Result<HashSet<String>> {
    Ok(ignores(db, kind)?.into_iter().map(|(k, _, _)| k).collect())
}

pub fn root_state_key(root_id: &str) -> String {
    format!("root:{root_id}")
}

pub fn mark_local_routes_missing(
    db: &mut Connection,
    state_key: Option<&str>,
    missing: &dyn Fn(&GameRoute) -> bool,
) -> Result<(usize, usize)> {
    let rows = all_rows(db)?;
    let customized = customized_game_ids(db)?;
    let tx = db.transaction()?;
    let (mut marked, mut removed) = (0, 0);
    for row in rows {
        let mut changed = false;
        let mut updated = Vec::with_capacity(row.routes.len());
        for route in &row.routes {
            let mut states = route.install_states.clone().unwrap_or_default();
            let keys: Vec<String> = states
                .iter()
                .filter(|(k, v)| {
                    **v && match state_key {
                        Some(key) => k.as_str() == key,
                        None => k.starts_with("root:"),
                    }
                })
                .map(|(k, _)| k.clone())
                .collect();
            if keys.is_empty() || !missing(route) {
                updated.push(route.clone());
                continue;
            }
            for key in keys {
                states.insert(key, false);
            }
            let installed = states.values().any(|v| *v);
            let mut next = route.clone();
            next.install_states = Some(states);
            next.installed = Some(installed);
            changed = true;
            if !installed {
                next.install_path = None;
                marked += 1;
                if next.owned != Some(true) && !has_user_data(&row, &customized) {
                    continue;
                }
            }
            updated.push(next);
        }
        if !changed {
            continue;
        }
        if updated.is_empty() {
            delete_game_rows(&tx, &row.id)?;
            removed += 1;
        } else {
            set_routes(&tx, &row.id, updated)?;
        }
    }
    tx.commit()?;
    Ok((marked, removed))
}

pub const MASS_REMOVAL_MIN: usize = 20;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LocalReconcile {
    pub marked: usize,
    pub removed_games: usize,
    pub held: usize,
}

pub fn reconcile_local_root(
    db: &mut Connection,
    root_id: &str,
    found: &HashSet<String>,
    protected: &dyn Fn(&GameRoute) -> bool,
) -> Result<LocalReconcile> {
    if found.is_empty() {
        return Ok(LocalReconcile::default());
    }
    let key = root_state_key(root_id);
    let missing = |route: &GameRoute| !found.contains(&route_identity(route)) && !protected(route);
    let (mut total, mut would_mark) = (0, 0);
    for row in all_rows(db)? {
        for route in &row.routes {
            let active = route
                .install_states
                .as_ref()
                .is_some_and(|s| s.get(&key) == Some(&true));
            if active {
                total += 1;
                if missing(route) {
                    would_mark += 1;
                }
            }
        }
    }
    if would_mark > MASS_REMOVAL_MIN && would_mark * 2 > total {
        return Ok(LocalReconcile {
            held: would_mark,
            ..Default::default()
        });
    }
    let (marked, removed_games) = mark_local_routes_missing(db, Some(&key), &missing)?;
    Ok(LocalReconcile {
        marked,
        removed_games,
        held: 0,
    })
}

pub fn shortcut_confirmations(db: &Connection) -> Result<HashMap<String, (String, String)>> {
    let mut stmt = db.prepare("SELECT shortcutKey,target,arguments FROM local_shortcut_ok")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn confirm_shortcut(db: &Connection, key: &str, target: &str, arguments: &str) -> Result<()> {
    db.execute(
        "INSERT INTO local_shortcut_ok(shortcutKey,target,arguments,confirmedAt) VALUES(?,?,?,?) ON CONFLICT(shortcutKey) DO UPDATE SET target=excluded.target,arguments=excluded.arguments,confirmedAt=excluded.confirmedAt",
        params![key, target, arguments, now_ms()],
    )?;
    Ok(())
}

pub fn games_with_user_data(db: &Connection) -> Result<Vec<(Game, bool)>> {
    let customized = customized_game_ids(db)?;
    Ok(all_rows(db)?
        .into_iter()
        .map(|row| {
            let user = has_user_data(&row, &customized);
            (row_to_game(row), user)
        })
        .collect())
}

pub fn set_routes(db: &Connection, id: &str, routes: Vec<GameRoute>) -> Result<()> {
    persist_game(
        db,
        &GamePatch {
            routes: Some(routes),
            ..GamePatch::new(id)
        },
    )?;
    Ok(())
}

pub fn restore_backup(db: &mut Connection, backup: &Backup) -> Result<usize> {
    let games: Vec<Game> = backup
        .games
        .iter()
        .map(|g| Game {
            routes: g.routes.iter().map(without_legendary).collect(),
            ..g.clone()
        })
        .collect();
    let backup = &Backup {
        games,
        ..backup.clone()
    };
    let tx = db.transaction()?;
    for game in &backup.games {
        persist_game(&tx, &GamePatch::from(game))?;
    }
    if let Some(settings) = &backup.settings {
        let Value::Object(mut patch) = serde_json::to_value(settings)? else {
            unreachable!()
        };
        crate::appearance::keep_pictures(&tx, &mut patch)?;
        put_settings(&tx, patch)?;
    }
    for emulator in backup.emulators.iter().flatten() {
        save_emulator(&tx, emulator)?;
    }
    for launcher in backup.launchers.iter().flatten() {
        crate::launchers::save(&tx, launcher)?;
        crate::launchers::forget_confirmed(&tx, &launcher.id)?;
    }
    let parked = match &backup.game_links {
        Some(links) => crate::links::restore_records(&tx, links)?,
        None => HashSet::new(),
    };
    for entry in backup.game_page_custom.iter().flatten() {
        if parked.contains(&entry.game_id) {
            write_page_custom(&tx, &entry.game_id, &entry.custom())?;
        } else {
            put_page_custom(&tx, &entry.game_id, &entry.custom())?;
        }
    }
    if let Some(notes) = &backup.game_notes {
        crate::notes::restore_backup(&tx, notes, &parked)?;
    }
    if let Some(collections) = &backup.collections {
        crate::collections::restore_backup(&tx, collections)?;
    }
    if let Some(backlog) = &backup.backlog {
        crate::backlog::restore_backup(&tx, backlog, &parked)?;
    }
    if let Some(reviews) = &backup.reviews {
        crate::reviews::restore_backup(&tx, reviews, &parked)?;
    }
    if let Some(times) = &backup.beat_times {
        crate::beat_times::restore_backup(&tx, times, &parked)?;
    }
    if let Some(sources) = &backup.game_achievement_sources {
        crate::achievements::restore_sources(&tx, sources, &parked)?;
    }
    if let Some(matches) = &backup.retro_matches {
        crate::achievements::retro_db::restore_backup(&tx, matches, &parked)?;
    }
    let ids: Vec<&str> = backup.games.iter().map(|g| g.id.as_str()).collect();
    crate::storage::restore_added(&tx, &ids, backup.game_added.as_deref())?;
    if let Some(sessions) = &backup.play_sessions {
        crate::sessions::restore(&tx, sessions, now_ms())?;
    }
    crate::blocked::restore_backup(&tx, backup.blocked_games.as_deref())?;
    tx.commit()?;
    Ok(backup.games.len())
}

pub fn migrate_from_electron(data_dir: &Path) -> Result<bool> {
    let target = data_dir.join("library.sqlite");
    if target.exists() {
        return Ok(false);
    }
    let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return Ok(false);
    };
    copy_library_from(&appdata.join("game-lobby"), data_dir)
}

pub(crate) fn copy_library_from(old_dir: &Path, data_dir: &Path) -> Result<bool> {
    let target = data_dir.join("library.sqlite");
    let old = old_dir.join("library.sqlite");
    if target.exists() || !old.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(data_dir)?;
    let copied = crate::dbrepair::open_source(&old, false)
        .and_then(|source| crate::dbrepair::backup_to(&source, &target));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&target);
        return Err(e);
    }
    let old_covers = old_dir.join("covers");
    if old_covers.is_dir() {
        let covers = data_dir.join("covers");
        std::fs::create_dir_all(&covers)?;
        for entry in std::fs::read_dir(old_covers)?.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_file()) {
                std::fs::copy(entry.path(), covers.join(entry.file_name()))?;
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
#[path = "db.tests.rs"]
mod tests;
