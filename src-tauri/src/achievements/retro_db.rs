// SQLite storage for RetroAchievements: game lists, ROM hashes, matches, overviews and notices.

use super::retro::{
    self, CompletionEntry, ListedGame, RecentUnlock, RetroDefinition, RetroMeta, RetroUnlock,
};
use super::{Percents, Provider};
use crate::romhash::{RomHash, Unhashable};
use crate::types::now_ms;
use anyhow::{anyhow, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub const RETRO: &str = "retroachievements";
const MAX_BACKUP_ROWS: usize = 100_000;
const MAX_GAME_ID_CHARS: usize = 512;
pub const MAX_CANDIDATES: usize = 20;
pub const MAX_RECENT: usize = 500;

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS retro_state(key TEXT PRIMARY KEY,value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS retro_game_list(consoleId INTEGER PRIMARY KEY,fetchedAt INTEGER NOT NULL,games INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS retro_game(consoleId INTEGER NOT NULL,gameId INTEGER NOT NULL,title TEXT NOT NULL,titleKey TEXT NOT NULL,consoleName TEXT,icon TEXT,achievements INTEGER NOT NULL DEFAULT 0,points INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(consoleId,gameId));
         CREATE INDEX IF NOT EXISTS retro_game_id ON retro_game(gameId);
         CREATE TABLE IF NOT EXISTS retro_game_hash(md5 TEXT NOT NULL,consoleId INTEGER NOT NULL,gameId INTEGER NOT NULL,PRIMARY KEY(md5,consoleId,gameId));
         CREATE TABLE IF NOT EXISTS retro_rom_hash(pathKey TEXT PRIMARY KEY,size INTEGER NOT NULL,modified INTEGER NOT NULL,system TEXT NOT NULL,hashes TEXT,failure TEXT,hashedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS retro_match(gameId TEXT PRIMARY KEY,status TEXT NOT NULL,chosenBy TEXT,retroId INTEGER,candidates TEXT NOT NULL DEFAULT '[]',reason TEXT,romKey TEXT,updatedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS retro_overview(account TEXT PRIMARY KEY,games TEXT NOT NULL,recent TEXT NOT NULL,fetchedAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS achievement_announced(provider TEXT NOT NULL,account TEXT NOT NULL,externalId TEXT NOT NULL,achievementId TEXT NOT NULL,hardcore INTEGER NOT NULL DEFAULT 0,announcedAt INTEGER NOT NULL,PRIMARY KEY(provider,account,externalId,achievementId,hardcore));",
    )?;
    let columns: HashSet<String> = db
        .prepare("SELECT name FROM pragma_table_info('achievement_cache')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for (name, decl) in [("meta", "TEXT"), ("progressAccount", "TEXT")] {
        if !columns.contains(name) {
            db.execute_batch(&format!(
                "ALTER TABLE achievement_cache ADD COLUMN {name} {decl};"
            ))?;
        }
    }
    Ok(())
}

pub fn account_tag(provider: Provider, identity: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(provider.id().as_bytes());
    hasher.update(b":");
    hasher.update(identity.trim().to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn get_state(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM retro_state WHERE key=?", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn set_state(conn: &Connection, key: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(v) => conn.execute(
            "INSERT INTO retro_state(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, v],
        )?,
        None => conn.execute("DELETE FROM retro_state WHERE key=?", [key])?,
    };
    Ok(())
}

pub fn enabled(conn: &Connection) -> Result<bool> {
    Ok(get_state(conn, "enabled")?.as_deref() != Some("0"))
}

pub fn account(conn: &Connection) -> Result<Option<String>> {
    get_state(conn, "account")
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LastCheck {
    pub ok: bool,
    pub message: String,
    pub checked_at: i64,
}

pub fn last_check(conn: &Connection) -> Result<Option<LastCheck>> {
    Ok(get_state(conn, "last")?.and_then(|s| serde_json::from_str(&s).ok()))
}

pub fn set_last_check(conn: &Connection, last: Option<&LastCheck>) -> Result<()> {
    let text = last.map(serde_json::to_string).transpose()?;
    set_state(conn, "last", text.as_deref())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RetroCache {
    pub definitions: Option<Vec<RetroDefinition>>,
    pub definitions_at: i64,
    pub percents: Option<Percents>,
    pub progress: Option<Vec<RetroUnlock>>,
    pub progress_at: i64,
    pub progress_account: Option<String>,
    pub meta: Option<RetroMeta>,
}

impl RetroCache {
    pub fn progress_for(&self, account: Option<&str>) -> Option<&Vec<RetroUnlock>> {
        let account = account?;
        (self.progress_account.as_deref() == Some(account))
            .then_some(self.progress.as_ref())
            .flatten()
    }
}

fn json_column<T: serde::de::DeserializeOwned>(raw: Option<String>) -> Option<T> {
    raw.and_then(|s| serde_json::from_str(&s).ok())
}

pub fn load_cache(conn: &Connection, retro_id: u32) -> Result<RetroCache> {
    let row = conn
        .query_row(
            "SELECT definitions,definitionsAt,percents,progress,progressAt,progressAccount,meta FROM achievement_cache WHERE provider=?1 AND externalId=?2",
            params![RETRO, retro_id.to_string()],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((d, d_at, p, g, g_at, account, meta)) = row else {
        return Ok(RetroCache::default());
    };
    let definitions: Option<Vec<RetroDefinition>> = json_column(d);
    let progress: Option<Vec<RetroUnlock>> = json_column(g);
    Ok(RetroCache {
        definitions_at: if definitions.is_some() { d_at } else { 0 },
        definitions,
        percents: json_column(p),
        progress_at: if progress.is_some() { g_at } else { 0 },
        progress_account: progress.as_ref().and(account),
        progress,
        meta: json_column(meta),
    })
}

pub fn store_game(
    conn: &Connection,
    progress: &retro::GameProgress,
    account: Option<(&str, &[RetroUnlock])>,
    now: i64,
) -> Result<()> {
    let id = progress.meta.id.to_string();
    conn.execute(
        "INSERT INTO achievement_cache(provider,externalId,definitions,definitionsAt,percents,percentsAt,meta) VALUES(?1,?2,?3,?4,?5,?4,?6)
         ON CONFLICT(provider,externalId) DO UPDATE SET definitions=excluded.definitions,definitionsAt=excluded.definitionsAt,percents=excluded.percents,percentsAt=excluded.percentsAt,meta=excluded.meta",
        params![
            RETRO,
            id,
            serde_json::to_string(&progress.definitions)?,
            now,
            serde_json::to_string(&progress.percents)?,
            serde_json::to_string(&progress.meta)?
        ],
    )?;
    if let Some((account, unlocks)) = account {
        conn.execute(
            "UPDATE achievement_cache SET progress=?3,progressAt=?4,progressFrom='account',progressAccount=?5 WHERE provider=?1 AND externalId=?2",
            params![RETRO, id, serde_json::to_string(unlocks)?, now, account],
        )?;
    }
    Ok(())
}

pub fn clear_account_data(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE achievement_cache SET progress=NULL,progressAt=0,progressAccount=NULL WHERE provider=?",
        [RETRO],
    )?;
    conn.execute("DELETE FROM retro_overview", [])?;
    Ok(())
}

pub fn title_key(raw: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in raw.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            '\'' => {}
            _ => out.push(' '),
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let words = match words.first() {
        Some(&"the") if words.len() > 1 => &words[1..],
        _ => &words[..],
    };
    words.join(" ")
}

pub fn list_fetched_at(conn: &Connection, console_id: u32) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT fetchedAt FROM retro_game_list WHERE consoleId=?",
            [console_id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn store_list(
    conn: &Connection,
    console_id: u32,
    games: &[ListedGame],
    now: i64,
) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM retro_game WHERE consoleId=?", [console_id])?;
    tx.execute(
        "DELETE FROM retro_game_hash WHERE consoleId=?",
        [console_id],
    )?;
    {
        let mut game = tx.prepare(
            "INSERT OR REPLACE INTO retro_game(consoleId,gameId,title,titleKey,consoleName,icon,achievements,points) VALUES(?,?,?,?,?,?,?,?)",
        )?;
        let mut hash = tx
            .prepare("INSERT OR IGNORE INTO retro_game_hash(md5,consoleId,gameId) VALUES(?,?,?)")?;
        for g in games {
            game.execute(params![
                console_id,
                g.id,
                g.title,
                title_key(&g.title),
                g.console_name,
                g.icon,
                g.achievements,
                g.points
            ])?;
            for h in &g.hashes {
                hash.execute(params![h, console_id, g.id])?;
            }
        }
    }
    tx.execute(
        "INSERT INTO retro_game_list(consoleId,fetchedAt,games) VALUES(?1,?2,?3) ON CONFLICT(consoleId) DO UPDATE SET fetchedAt=excluded.fetchedAt,games=excluded.games",
        params![console_id, now, games.len() as i64],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn games_for_hash(conn: &Connection, console_id: u32, md5: &str) -> Result<Vec<u32>> {
    let ids = conn
        .prepare("SELECT gameId FROM retro_game_hash WHERE md5=? AND consoleId=? ORDER BY gameId")?
        .query_map(params![md5.to_ascii_lowercase(), console_id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<u32>>>()?;
    Ok(ids)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetroGame {
    pub id: u32,
    pub title: String,
    pub console_name: String,
    pub icon: Option<String>,
    pub achievements: u32,
    pub points: u32,
}

fn read_game(r: &rusqlite::Row) -> rusqlite::Result<(RetroGame, String)> {
    let icon: Option<String> = r.get(4)?;
    Ok((
        RetroGame {
            id: r.get(0)?,
            title: r.get(1)?,
            console_name: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            icon: icon.as_deref().and_then(retro::image_url),
            achievements: r.get(5)?,
            points: r.get(6)?,
        },
        r.get(2)?,
    ))
}

pub fn listed_game(conn: &Connection, retro_id: u32) -> Result<Option<RetroGame>> {
    Ok(conn
        .query_row(
            "SELECT gameId,title,titleKey,consoleName,icon,achievements,points FROM retro_game WHERE gameId=? ORDER BY consoleId LIMIT 1",
            [retro_id],
            read_game,
        )
        .optional()?
        .map(|(g, _)| g))
}

pub fn search(
    conn: &Connection,
    consoles: Option<&[u32]>,
    query: &str,
    limit: usize,
) -> Result<Vec<RetroGame>> {
    let q = title_key(query);
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT gameId,title,titleKey,consoleName,icon,achievements,points,consoleId FROM retro_game",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((read_game(r)?, r.get::<_, u32>(7)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut scored: Vec<(u32, usize, RetroGame)> = Vec::new();
    let mut seen = HashSet::new();
    for ((game, key), console) in rows {
        if consoles.is_some_and(|c| !c.contains(&console)) {
            continue;
        }
        let words: Vec<&str> = key.split_whitespace().collect();
        let hits = tokens
            .iter()
            .filter(|t| words.iter().any(|w| w.starts_with(*t)))
            .count();
        if hits == 0 {
            continue;
        }
        let score = if key == q {
            0
        } else if key.starts_with(&q) {
            1
        } else if hits == tokens.len() && key.contains(&q) {
            2
        } else if hits == tokens.len() {
            3
        } else {
            10 + (tokens.len() - hits) as u32
        };
        if seen.insert(game.id) {
            scored.push((score, key.len(), game));
        }
    }
    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then_with(|| a.2.title.cmp(&b.2.title))
            .then(a.2.id.cmp(&b.2.id))
    });
    Ok(scored.into_iter().take(limit).map(|(_, _, g)| g).collect())
}

pub fn unhashable_id(u: Unhashable) -> &'static str {
    match u {
        Unhashable::System => "system",
        Unhashable::Format => "format",
        Unhashable::Unreadable => "unreadable",
        Unhashable::TooLarge => "tooLarge",
        Unhashable::Damaged => "damaged",
        Unhashable::Cancelled => "cancelled",
    }
}

fn unhashable_from(id: &str) -> Option<Unhashable> {
    Some(match id {
        "system" => Unhashable::System,
        "format" => Unhashable::Format,
        "tooLarge" => Unhashable::TooLarge,
        "damaged" => Unhashable::Damaged,
        _ => return None,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredHash {
    console_id: u32,
    md5: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size: i64,
    pub modified: i64,
}

type HashRow = (i64, i64, String, Option<String>, Option<String>);
type MatchColumns = (
    String,
    Option<String>,
    Option<i64>,
    String,
    Option<String>,
    Option<String>,
    i64,
);

pub type HashOutcome = std::result::Result<Vec<RomHash>, Unhashable>;

pub fn cached_hash(
    conn: &Connection,
    path_key: &str,
    stamp: FileStamp,
    system: &str,
) -> Result<Option<HashOutcome>> {
    let row: Option<HashRow> = conn
        .query_row(
            "SELECT size,modified,system,hashes,failure FROM retro_rom_hash WHERE pathKey=?",
            [path_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((size, modified, cached_system, hashes, failure)) = row else {
        return Ok(None);
    };
    if size != stamp.size || modified != stamp.modified || cached_system != system {
        return Ok(None);
    }
    if let Some(reason) = failure.as_deref().and_then(unhashable_from) {
        return Ok(Some(Err(reason)));
    }
    let Some(list) = hashes.and_then(|h| serde_json::from_str::<Vec<StoredHash>>(&h).ok()) else {
        return Ok(None);
    };
    Ok(Some(Ok(list
        .into_iter()
        .filter(|h| retro::valid_md5(&h.md5))
        .map(|h| RomHash {
            console_id: h.console_id,
            md5: h.md5.to_ascii_lowercase(),
        })
        .collect())))
}

pub fn store_hash(
    conn: &Connection,
    path_key: &str,
    stamp: FileStamp,
    system: &str,
    outcome: &HashOutcome,
    now: i64,
) -> Result<()> {
    let (hashes, failure) = match outcome {
        Ok(list) => (
            Some(serde_json::to_string(
                &list
                    .iter()
                    .map(|h| StoredHash {
                        console_id: h.console_id,
                        md5: h.md5.clone(),
                    })
                    .collect::<Vec<_>>(),
            )?),
            None,
        ),
        Err(Unhashable::Cancelled | Unhashable::Unreadable) => return Ok(()),
        Err(reason) => (None, Some(unhashable_id(*reason))),
    };
    conn.execute(
        "INSERT OR REPLACE INTO retro_rom_hash(pathKey,size,modified,system,hashes,failure,hashedAt) VALUES(?,?,?,?,?,?,?)",
        params![path_key, stamp.size, stamp.modified, system, hashes, failure, now],
    )?;
    Ok(())
}

pub fn forget_hash(conn: &Connection, path_key: &str) -> Result<()> {
    conn.execute("DELETE FROM retro_rom_hash WHERE pathKey=?", [path_key])?;
    Ok(())
}

pub fn prune_hashes(conn: &Connection, keep: &HashSet<String>) -> Result<usize> {
    let keys: Vec<String> = conn
        .prepare("SELECT pathKey FROM retro_rom_hash")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut removed = 0;
    for key in keys.iter().filter(|k| !keep.contains(*k)) {
        removed += conn.execute("DELETE FROM retro_rom_hash WHERE pathKey=?", [key])?;
    }
    Ok(removed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchStatus {
    Matched,
    Ambiguous,
    Unmatched,
    Unsupported,
    Pending,
    Removed,
}

impl MatchStatus {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Matched => "matched",
            Self::Ambiguous => "ambiguous",
            Self::Unmatched => "unmatched",
            Self::Unsupported => "unsupported",
            Self::Pending => "pending",
            Self::Removed => "removed",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "matched" => Self::Matched,
            "ambiguous" => Self::Ambiguous,
            "unmatched" => Self::Unmatched,
            "unsupported" => Self::Unsupported,
            "pending" => Self::Pending,
            "removed" => Self::Removed,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchBy {
    Hash,
    User,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchRow {
    pub status: MatchStatus,
    pub by: Option<MatchBy>,
    pub retro_id: Option<u32>,
    pub candidates: Vec<u32>,
    pub reason: Option<String>,
    pub rom_key: Option<String>,
    pub updated_at: i64,
}

impl MatchRow {
    pub fn by_user(&self) -> bool {
        self.by == Some(MatchBy::User)
    }

    pub fn matched_id(&self) -> Option<u32> {
        (self.status == MatchStatus::Matched)
            .then_some(self.retro_id)
            .flatten()
    }
}

pub fn load_match(conn: &Connection, game_id: &str) -> Result<Option<MatchRow>> {
    let row: Option<MatchColumns> = conn
        .query_row(
            "SELECT status,chosenBy,retroId,candidates,reason,romKey,updatedAt FROM retro_match WHERE gameId=?",
            [game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?;
    let Some((status, by, id, candidates, reason, rom_key, updated_at)) = row else {
        return Ok(None);
    };
    let Some(status) = MatchStatus::from_id(&status) else {
        return Ok(None);
    };
    let by = match by.as_deref() {
        Some("user") => Some(MatchBy::User),
        Some("hash") => Some(MatchBy::Hash),
        _ => None,
    };
    let retro_id = id
        .filter(|n| *n >= 1 && *n <= i64::from(u32::MAX))
        .map(|n| n as u32);
    if status == MatchStatus::Matched && retro_id.is_none() {
        return Ok(None);
    }
    Ok(Some(MatchRow {
        status,
        by,
        retro_id,
        candidates: serde_json::from_str::<Vec<u32>>(&candidates)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| *n >= 1)
            .take(MAX_CANDIDATES)
            .collect(),
        reason,
        rom_key,
        updated_at,
    }))
}

pub fn save_auto_match(conn: &Connection, game_id: &str, row: &MatchRow) -> Result<bool> {
    let changed = conn.execute(
        "INSERT INTO retro_match(gameId,status,chosenBy,retroId,candidates,reason,romKey,updatedAt)
         SELECT ?1,?2,?3,?4,?5,?6,?7,?8 WHERE EXISTS(SELECT 1 FROM games WHERE id=?1)
         ON CONFLICT(gameId) DO UPDATE SET status=excluded.status,chosenBy=excluded.chosenBy,retroId=excluded.retroId,candidates=excluded.candidates,reason=excluded.reason,romKey=excluded.romKey,updatedAt=excluded.updatedAt
         WHERE retro_match.chosenBy IS NOT 'user'",
        params![
            game_id,
            row.status.id(),
            row.by.map(|b| match b {
                MatchBy::Hash => "hash",
                MatchBy::User => "user",
            }),
            row.retro_id,
            serde_json::to_string(&row.candidates)?,
            row.reason,
            row.rom_key,
            row.updated_at
        ],
    )?;
    Ok(changed > 0)
}

pub fn set_user_match(conn: &Connection, game_id: &str, retro_id: Option<u32>) -> Result<()> {
    let status = if retro_id.is_some() {
        MatchStatus::Matched
    } else {
        MatchStatus::Removed
    };
    conn.execute(
        "INSERT OR REPLACE INTO retro_match(gameId,status,chosenBy,retroId,candidates,reason,romKey,updatedAt) VALUES(?1,?2,'user',?3,'[]',NULL,NULL,?4)",
        params![game_id, status.id(), retro_id, now_ms()],
    )?;
    Ok(())
}

pub fn forget_match(conn: &Connection, game_id: &str) -> Result<()> {
    conn.execute("DELETE FROM retro_match WHERE gameId=?", [game_id])?;
    Ok(())
}

pub fn forget_automatic(conn: &Connection, game_id: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM retro_match WHERE gameId=? AND chosenBy IS NOT 'user'",
        [game_id],
    )?;
    Ok(())
}

pub fn matched_games(conn: &Connection) -> Result<Vec<(String, u32)>> {
    Ok(conn
        .prepare("SELECT m.gameId,m.retroId FROM retro_match m JOIN games g ON g.id=m.gameId WHERE m.status='matched' AND m.retroId>=1 ORDER BY m.gameId")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub games: Vec<CompletionEntry>,
    pub recent: Vec<RecentUnlock>,
    #[serde(skip)]
    pub fetched_at: i64,
}

pub fn load_overview(conn: &Connection, account: &str) -> Result<Option<Overview>> {
    let row: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT games,recent,fetchedAt FROM retro_overview WHERE account=?",
            [account],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(row.and_then(|(games, recent, at)| {
        Some(Overview {
            games: serde_json::from_str(&games).ok()?,
            recent: serde_json::from_str(&recent).unwrap_or_default(),
            fetched_at: at,
        })
    }))
}

pub fn store_overview(
    conn: &Connection,
    account: &str,
    overview: &Overview,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO retro_overview(account,games,recent,fetchedAt) VALUES(?,?,?,?)",
        params![
            account,
            serde_json::to_string(&overview.games)?,
            serde_json::to_string(&overview.recent.iter().take(MAX_RECENT).collect::<Vec<_>>())?,
            now
        ],
    )?;
    Ok(())
}

pub fn announced(
    conn: &Connection,
    provider: Provider,
    account: &str,
    external_id: &str,
    achievement_id: &str,
    hardcore: bool,
) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM achievement_announced WHERE provider=? AND account=? AND externalId=? AND achievementId=? AND hardcore=?",
            params![provider.id(), account, external_id, achievement_id, hardcore],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn mark_announced(
    conn: &Connection,
    provider: Provider,
    account: &str,
    external_id: &str,
    achievement_id: &str,
    hardcore: bool,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO achievement_announced(provider,account,externalId,achievementId,hardcore,announcedAt) VALUES(?,?,?,?,?,?)",
        params![provider.id(), account, external_id, achievement_id, hardcore, now],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchBackup {
    pub game_id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retro_id: Option<u32>,
}

fn check_backup(list: &[MatchBackup]) -> Result<()> {
    let invalid = || anyhow!("Backup RetroAchievements choices are invalid.");
    if list.len() > MAX_BACKUP_ROWS {
        return Err(invalid());
    }
    let mut seen = HashSet::new();
    for entry in list {
        let ok_status = match (entry.status.as_str(), entry.retro_id) {
            ("matched", Some(id)) => id >= 1,
            ("removed", None) => true,
            _ => false,
        };
        if entry.game_id.is_empty()
            || entry.game_id.chars().count() > MAX_GAME_ID_CHARS
            || entry.game_id.chars().any(char::is_control)
            || !ok_status
            || !seen.insert(entry.game_id.as_str())
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn export_backup(conn: &Connection) -> Result<Vec<MatchBackup>> {
    let rows = conn
        .prepare("SELECT gameId,status,retroId FROM retro_match WHERE chosenBy='user' AND status IN ('matched','removed') ORDER BY gameId")?
        .query_map([], |r| {
            Ok(MatchBackup {
                game_id: r.get(0)?,
                status: r.get(1)?,
                retro_id: r
                    .get::<_, Option<i64>>(2)?
                    .filter(|n| *n >= 1 && *n <= i64::from(u32::MAX))
                    .map(|n| n as u32),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|mut m| {
            if m.status == "removed" {
                m.retro_id = None;
            }
            m
        })
        .filter(|m| check_backup(std::slice::from_ref(m)).is_ok())
        .collect())
}

pub fn validate_backup(value: &serde_json::Value) -> Result<Vec<MatchBackup>> {
    let list = value
        .as_array()
        .filter(|l| l.len() <= MAX_BACKUP_ROWS)
        .ok_or_else(|| anyhow!("Backup RetroAchievements choices are invalid."))?;
    let parsed: Vec<MatchBackup> = list
        .iter()
        .map(|entry| serde_json::from_value(entry.clone()))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| anyhow!("Backup RetroAchievements choices are invalid."))?;
    check_backup(&parsed)?;
    Ok(parsed)
}

pub fn restore_backup(
    conn: &Connection,
    list: &[MatchBackup],
    parked: &HashSet<String>,
) -> Result<()> {
    check_backup(list)?;
    for entry in list {
        if !parked.contains(&entry.game_id) && crate::db::get_game(conn, &entry.game_id)?.is_none()
        {
            continue;
        }
        set_user_match(conn, &entry.game_id, entry.retro_id)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "retro_db.tests.rs"]
mod tests;
