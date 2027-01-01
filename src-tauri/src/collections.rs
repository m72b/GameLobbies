// Collections: named groups of games made by the user. A game can be in several, and a collection
// doubles as a tag. Membership is user data: it keeps a game from being cleaned up, follows links
// and unlinks, and is part of the library backup.

use crate::validation::is_bidi_or_hidden;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub const MAX_COLLECTIONS: usize = 100;
pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_GAMES_PER_COLLECTION: usize = 100_000;
const MAX_ID_CHARS: usize = 512;

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS collections(id TEXT PRIMARY KEY,name TEXT NOT NULL COLLATE NOCASE UNIQUE,createdAt INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS collection_games(collectionId TEXT NOT NULL,gameId TEXT NOT NULL,addedAt INTEGER NOT NULL,PRIMARY KEY(collectionId,gameId));
         CREATE INDEX IF NOT EXISTS collection_games_game ON collection_games(gameId);",
    )?;
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub game_ids: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollectionBackup {
    pub name: String,
    #[serde(default)]
    pub game_ids: Vec<String>,
}

pub fn clean_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    let length = name.chars().count();
    if length == 0 || length > MAX_NAME_CHARS {
        bail!("A collection name must be 1 to {MAX_NAME_CHARS} characters.");
    }
    if name.chars().any(|c| c.is_control() || is_bidi_or_hidden(c)) {
        bail!("A collection name cannot contain control characters or hidden formatting.");
    }
    Ok(name.to_string())
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub fn list(db: &Connection) -> Result<Vec<Collection>> {
    let mut members: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut stmt =
        db.prepare("SELECT collectionId,gameId FROM collection_games ORDER BY addedAt,gameId")?;
    for row in stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (collection, game) = row?;
        members.entry(collection).or_default().push(game);
    }
    let mut stmt = db.prepare("SELECT id,name,createdAt FROM collections")?;
    let mut collections = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|(id, name, created_at)| Collection {
            game_ids: members.remove(&id).unwrap_or_default(),
            id,
            name,
            created_at,
        })
        .collect::<Vec<_>>();
    collections.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id.clone()));
    Ok(collections)
}

fn names(db: &Connection) -> Result<Vec<(String, String)>> {
    let mut stmt = db.prepare("SELECT id,name FROM collections")?;
    let rows = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn check_unused(db: &Connection, name: &str, except: Option<&str>) -> Result<()> {
    if names(db)?
        .iter()
        .any(|(id, other)| Some(id.as_str()) != except && same_name(other, name))
    {
        bail!("There is already a collection called \"{name}\".");
    }
    Ok(())
}

pub fn create(db: &Connection, raw: &str) -> Result<String> {
    let name = clean_name(raw)?;
    if names(db)?.len() >= MAX_COLLECTIONS {
        bail!("You can have at most {MAX_COLLECTIONS} collections.");
    }
    check_unused(db, &name, None)?;
    let id = format!("collection:{}", uuid::Uuid::new_v4().simple());
    db.execute(
        "INSERT INTO collections(id,name,createdAt) VALUES(?,?,?)",
        params![id, name, crate::types::now_ms()],
    )?;
    Ok(id)
}

fn require(db: &Connection, id: &str) -> Result<()> {
    let found = db
        .query_row("SELECT 1 FROM collections WHERE id=?", [id], |_| Ok(()))
        .optional()?;
    found.ok_or_else(|| anyhow!("That collection no longer exists."))
}

pub fn rename(db: &Connection, id: &str, raw: &str) -> Result<()> {
    let name = clean_name(raw)?;
    require(db, id)?;
    check_unused(db, &name, Some(id))?;
    db.execute(
        "UPDATE collections SET name=? WHERE id=?",
        params![name, id],
    )?;
    Ok(())
}

pub fn delete(db: &Connection, id: &str) -> Result<()> {
    require(db, id)?;
    let tx = db.unchecked_transaction()?;
    tx.execute("DELETE FROM collection_games WHERE collectionId=?", [id])?;
    tx.execute("DELETE FROM collections WHERE id=?", [id])?;
    tx.commit()?;
    Ok(())
}

/// Makes `ids` the collections the game is in.
pub fn set_for_game(db: &Connection, game_id: &str, ids: &[String]) -> Result<()> {
    if ids.len() > MAX_COLLECTIONS {
        bail!("You can have at most {MAX_COLLECTIONS} collections.");
    }
    let game_exists = db
        .query_row("SELECT 1 FROM games WHERE id=?", [game_id], |_| Ok(()))
        .optional()?;
    if game_exists.is_none() {
        bail!("That game is no longer in the library.");
    }
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    for id in &wanted {
        require(db, id)?;
    }
    let tx = db.unchecked_transaction()?;
    let current: Vec<String> = tx
        .prepare("SELECT collectionId FROM collection_games WHERE gameId=?")?
        .query_map([game_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in current.iter().filter(|id| !wanted.contains(id.as_str())) {
        tx.execute(
            "DELETE FROM collection_games WHERE collectionId=? AND gameId=?",
            params![id, game_id],
        )?;
    }
    for id in wanted {
        tx.execute(
            "INSERT OR IGNORE INTO collection_games(collectionId,gameId,addedAt) VALUES(?,?,?)",
            params![id, game_id, crate::types::now_ms()],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// The game is gone: it leaves every collection.
pub fn forget_game(db: &Connection, game_id: &str) -> Result<()> {
    db.execute("DELETE FROM collection_games WHERE gameId=?", [game_id])?;
    Ok(())
}

/// Linking folds `source` into `keep`: `keep` is in every collection either was in.
pub fn link_game(db: &Connection, keep: &str, source: &str) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO collection_games(collectionId,gameId,addedAt) SELECT collectionId,?1,addedAt FROM collection_games WHERE gameId=?2",
        [keep, source],
    )?;
    forget_game(db, source)
}

/// Unlinking splits `to` off `from`: both stay in the collections `from` was in.
pub fn unlink_game(db: &Connection, from: &str, to: &str) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO collection_games(collectionId,gameId,addedAt) SELECT collectionId,?2,addedAt FROM collection_games WHERE gameId=?1",
        [from, to],
    )?;
    Ok(())
}

pub fn export_backup(db: &Connection) -> Result<Vec<CollectionBackup>> {
    Ok(list(db)?
        .into_iter()
        .map(|c| CollectionBackup {
            name: c.name,
            game_ids: c.game_ids,
        })
        .collect())
}

pub fn validate_backup(value: &Value) -> Result<Vec<CollectionBackup>> {
    let list = value
        .as_array()
        .filter(|list| list.len() <= MAX_COLLECTIONS)
        .ok_or_else(|| anyhow!("Backup collections are invalid."))?;
    let mut out: Vec<CollectionBackup> = Vec::with_capacity(list.len());
    for entry in list {
        let mut item: CollectionBackup = serde_json::from_value(entry.clone())
            .map_err(|e| anyhow!("Backup collections are invalid: {e}"))?;
        item.name = clean_name(&item.name)?;
        if out.iter().any(|other| same_name(&other.name, &item.name)) {
            bail!("Backup lists the collection \"{}\" twice.", item.name);
        }
        if item.game_ids.len() > MAX_GAMES_PER_COLLECTION
            || item
                .game_ids
                .iter()
                .any(|id| id.is_empty() || id.chars().count() > MAX_ID_CHARS)
        {
            bail!("Backup collections are invalid.");
        }
        let mut seen = HashSet::new();
        item.game_ids.retain(|id| seen.insert(id.clone()));
        out.push(item);
    }
    Ok(out)
}

/// Adds the backup's collections to the ones that exist (matched by name), for games that exist.
/// Games the library does not have are skipped, and so is anything past the collection limit.
pub fn restore_backup(db: &Connection, backup: &[CollectionBackup]) -> Result<()> {
    for item in backup {
        let existing = names(db)?
            .into_iter()
            .find(|(_, name)| same_name(name, &item.name))
            .map(|(id, _)| id);
        let id = match existing {
            Some(id) => id,
            None if names(db)?.len() < MAX_COLLECTIONS => create(db, &item.name)?,
            None => continue,
        };
        for game_id in &item.game_ids {
            db.execute(
                "INSERT OR IGNORE INTO collection_games(collectionId,gameId,addedAt) SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM games WHERE id=?2)",
                params![id, game_id, crate::types::now_ms()],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "collections.tests.rs"]
mod tests;
