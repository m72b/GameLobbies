// Save backups: folder mappings, snapshots, cleanup and the snapshot store.
// A snapshot is captured into `tmp`, checked, and moved to `snapshots/<id>` in one rename; only then
// does it get a database row, so an unfinished one never shows up. Every snapshot carries its own
// `manifest.json` (portable, no machine paths) and `record.json` (this PC's details), from which
// `clean_up` adds snapshots the database lost again. Deleting renames to `tmp/deleted-<id>` first.
// The database lock is never held while files are read or copied. Automatic cleanup runs only after
// a new snapshot was stored and never takes a pinned one, the newest usable one of a folder set, or
// one that an unfinished restore still needs. A chosen location without its marker file (a drive
// that isn't connected) is an error, never a reason to start an empty store.

use crate::db::Db;
use crate::save_files::{self as files, Ctl, Manifest, ManifestFile, Phase};
use crate::types::now_ms;
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PREFS_KEY: &str = "saveBackups";
const MARKER: &str = "gamelobbies-save-store.json";
const MANIFEST: &str = "manifest.json";
const RECORD: &str = "record.json";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
const ATTEMPTS: usize = 4;
const RETRY_WAIT: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 2_000 });
pub const MAX_KEEP: u32 = 200;
pub const MAX_BUDGET_MB: u64 = 10 * 1024 * 1024;
pub const MAX_LABEL: usize = 80;

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS save_mappings(id TEXT PRIMARY KEY,gameId TEXT NOT NULL,originId TEXT NOT NULL,routeKey TEXT,label TEXT NOT NULL DEFAULT '',source TEXT NOT NULL,roots TEXT NOT NULL,enabled INTEGER NOT NULL DEFAULT 1,exclusions TEXT NOT NULL DEFAULT '[]',createdAt INTEGER NOT NULL,updatedAt INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS save_mappings_game ON save_mappings(gameId);
         CREATE TABLE IF NOT EXISTS save_snapshots(id TEXT PRIMARY KEY,gameId TEXT NOT NULL,originId TEXT NOT NULL,gameTitle TEXT NOT NULL,mappingId TEXT,routeKey TEXT,routeLabel TEXT,createdAt INTEGER NOT NULL,reason TEXT NOT NULL,label TEXT,pinned INTEGER NOT NULL DEFAULT 0,bytes INTEGER NOT NULL,files INTEGER NOT NULL,fingerprint TEXT NOT NULL,manifestVersion INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS save_snapshots_game ON save_snapshots(gameId,createdAt);
         CREATE TABLE IF NOT EXISTS save_game_prefs(gameId TEXT PRIMARY KEY,automatic TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS save_jobs(id TEXT PRIMARY KEY,gameId TEXT NOT NULL,operation TEXT NOT NULL,state TEXT NOT NULL,message TEXT,startedAt INTEGER NOT NULL,finishedAt INTEGER);
         CREATE INDEX IF NOT EXISTS save_jobs_game ON save_jobs(gameId,startedAt);",
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    pub automatic: bool,
    pub keep: u32,
    pub budget_mb: u64,
    pub notify_success: bool,
    pub notify_failure: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            location: None,
            previous: None,
            automatic: false,
            keep: 20,
            budget_mb: 10 * 1024,
            notify_success: false,
            notify_failure: true,
        }
    }
}

pub fn prefs(conn: &Connection) -> Result<Prefs> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key=?",
            [PREFS_KEY],
            |row| row.get(0),
        )
        .optional()?;
    match raw {
        None => Ok(Prefs::default()),
        Some(raw) => serde_json::from_str(&raw)
            .map_err(|_| anyhow!("The save backup settings could not be read.")),
    }
}

pub fn put_prefs(conn: &Connection, prefs: &Prefs) -> Result<()> {
    if prefs.keep == 0 || prefs.keep > MAX_KEEP {
        bail!("Keep between 1 and {MAX_KEEP} backups.");
    }
    if prefs.budget_mb > MAX_BUDGET_MB {
        bail!("The storage budget is too large.");
    }
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![PREFS_KEY, serde_json::to_string(prefs)?],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StoredRoot {
    pub id: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mapping {
    pub id: String,
    pub game_id: String,
    pub route_key: Option<String>,
    pub label: String,
    pub source: String,
    pub roots: Vec<StoredRoot>,
    pub enabled: bool,
    pub exclusions: Vec<String>,
}

const MAPPING_SELECT: &str =
    "SELECT id,gameId,routeKey,label,source,roots,enabled,exclusions FROM save_mappings";

fn read_mapping(row: &Row) -> rusqlite::Result<Mapping> {
    Ok(Mapping {
        id: row.get(0)?,
        game_id: row.get(1)?,
        route_key: row.get(2)?,
        label: row.get(3)?,
        source: row.get(4)?,
        roots: serde_json::from_str(&row.get::<_, String>(5)?).unwrap_or_default(),
        enabled: row.get::<_, i64>(6)? != 0,
        exclusions: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(),
    })
}

pub fn mappings(conn: &Connection, game_id: &str) -> Result<Vec<Mapping>> {
    let mut stmt = conn.prepare(&format!(
        "{MAPPING_SELECT} WHERE gameId=? ORDER BY createdAt,id"
    ))?;
    let rows = stmt
        .query_map([game_id], read_mapping)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn all_mappings(conn: &Connection) -> Result<Vec<Mapping>> {
    let mut stmt = conn.prepare(MAPPING_SELECT)?;
    let rows = stmt
        .query_map([], read_mapping)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn mapping(conn: &Connection, id: &str) -> Result<Mapping> {
    conn.query_row(&format!("{MAPPING_SELECT} WHERE id=?"), [id], read_mapping)
        .optional()?
        .ok_or_else(|| anyhow!("That save folder is no longer set up."))
}

pub fn put_mapping(conn: &Connection, mapping: &Mapping) -> Result<()> {
    if mapping.roots.is_empty() || mapping.roots.len() > files::MAX_ROOTS {
        bail!("Choose between 1 and {} folders.", files::MAX_ROOTS);
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO save_mappings(id,gameId,originId,routeKey,label,source,roots,enabled,exclusions,createdAt,updatedAt) VALUES(?1,?2,?2,?3,?4,?5,?6,?7,?8,?9,?9)
         ON CONFLICT(id) DO UPDATE SET routeKey=excluded.routeKey,label=excluded.label,source=excluded.source,roots=excluded.roots,enabled=excluded.enabled,exclusions=excluded.exclusions,updatedAt=excluded.updatedAt",
        params![
            mapping.id,
            mapping.game_id,
            mapping.route_key,
            mapping.label,
            mapping.source,
            serde_json::to_string(&mapping.roots)?,
            mapping.enabled,
            serde_json::to_string(&mapping.exclusions)?,
            now
        ],
    )?;
    Ok(())
}

pub fn remove_mapping(conn: &Connection, game_id: &str, id: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM save_mappings WHERE id=? AND gameId=?",
        [id, game_id],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Manual,
    GameClosed,
    PreRestore,
    Import,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::GameClosed => "gameClosed",
            Self::PreRestore => "preRestore",
            Self::Import => "import",
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub game_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapping_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_label: Option<String>,
    pub created_at: i64,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub pinned: bool,
    pub bytes: u64,
    pub files: u64,
    pub missing: bool,
    #[serde(skip)]
    pub game_title: String,
    #[serde(skip)]
    pub fingerprint: String,
}

const SNAPSHOT_SELECT: &str = "SELECT id,gameId,mappingId,routeKey,routeLabel,createdAt,reason,label,pinned,bytes,files,gameTitle,fingerprint FROM save_snapshots";

fn read_snapshot(row: &Row) -> rusqlite::Result<Snapshot> {
    Ok(Snapshot {
        id: row.get(0)?,
        game_id: row.get(1)?,
        mapping_id: row.get(2)?,
        route_key: row.get(3)?,
        route_label: row.get(4)?,
        created_at: row.get(5)?,
        reason: row.get(6)?,
        label: row.get(7)?,
        pinned: row.get::<_, i64>(8)? != 0,
        bytes: row.get::<_, i64>(9)?.max(0) as u64,
        files: row.get::<_, i64>(10)?.max(0) as u64,
        missing: false,
        game_title: row.get(11)?,
        fingerprint: row.get(12)?,
    })
}

pub fn snapshots(conn: &Connection, game_id: Option<&str>) -> Result<Vec<Snapshot>> {
    let mut stmt = conn.prepare(&format!(
        "{SNAPSHOT_SELECT} WHERE ?1 IS NULL OR gameId=?1 ORDER BY createdAt DESC,rowid DESC"
    ))?;
    let rows = stmt
        .query_map([game_id], read_snapshot)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn snapshot(conn: &Connection, id: &str) -> Result<Snapshot> {
    conn.query_row(
        &format!("{SNAPSHOT_SELECT} WHERE id=?"),
        [id],
        read_snapshot,
    )
    .optional()?
    .ok_or_else(|| anyhow!("That backup no longer exists."))
}

pub fn clean_label(raw: Option<&str>) -> Result<Option<String>> {
    let label = raw
        .map(crate::validation::plain_text)
        .filter(|l| !l.is_empty());
    if label
        .as_ref()
        .is_some_and(|l| l.chars().count() > MAX_LABEL)
    {
        bail!("A name can be at most {MAX_LABEL} characters.");
    }
    Ok(label)
}

pub fn update_snapshot(
    conn: &Connection,
    id: &str,
    label: Option<&str>,
    pinned: bool,
) -> Result<()> {
    let label = clean_label(label)?;
    let changed = conn.execute(
        "UPDATE save_snapshots SET label=?2,pinned=?3 WHERE id=?1",
        params![id, label, pinned],
    )?;
    if changed == 0 {
        bail!("That backup no longer exists.");
    }
    Ok(())
}

pub fn game_override(conn: &Connection, game_id: &str) -> Result<Option<bool>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT automatic FROM save_game_prefs WHERE gameId=?",
            [game_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(raw.map(|v| v == "on"))
}

pub fn set_override(conn: &Connection, game_id: &str, value: Option<bool>) -> Result<()> {
    match value {
        None => conn.execute("DELETE FROM save_game_prefs WHERE gameId=?", [game_id])?,
        Some(on) => conn.execute(
            "INSERT OR REPLACE INTO save_game_prefs(gameId,automatic) VALUES(?,?)",
            [game_id, if on { "on" } else { "off" }],
        )?,
    };
    Ok(())
}

pub fn link_game(conn: &Connection, keep: &str, source: &str) -> Result<()> {
    for sql in [
        "UPDATE save_mappings SET gameId=?1 WHERE gameId=?2",
        "UPDATE save_snapshots SET gameId=?1 WHERE gameId=?2",
        "UPDATE save_jobs SET gameId=?1 WHERE gameId=?2",
        "UPDATE OR IGNORE save_game_prefs SET gameId=?1 WHERE gameId=?2",
    ] {
        conn.execute(sql, [keep, source])?;
    }
    conn.execute("DELETE FROM save_game_prefs WHERE gameId=?", [source])?;
    Ok(())
}

pub fn unlink_game(
    conn: &Connection,
    from: &str,
    to: &str,
    route_keys: &[String],
    member: Option<&str>,
) -> Result<()> {
    let moved: Vec<String> = conn
        .prepare("SELECT id,routeKey,originId FROM save_mappings WHERE gameId=?")?
        .query_map([from], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(_, key, origin)| match key {
            Some(key) => route_keys.contains(key),
            None => member == Some(origin.as_str()),
        })
        .map(|(id, _, _)| id)
        .collect();
    let kept: HashSet<String> = mappings(conn, from)?
        .into_iter()
        .map(|m| m.id)
        .filter(|id| !moved.contains(id))
        .collect();
    let snapshots: Vec<String> = conn
        .prepare("SELECT id,mappingId,routeKey,originId FROM save_snapshots WHERE gameId=?")?
        .query_map([from], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(_, mapping, key, origin)| match (mapping, key) {
            (Some(id), _) if moved.contains(id) => true,
            (Some(id), _) if kept.contains(id) => false,
            (_, Some(key)) => route_keys.contains(key),
            _ => member == Some(origin.as_str()),
        })
        .map(|(id, ..)| id)
        .collect();
    for id in moved {
        conn.execute("UPDATE save_mappings SET gameId=? WHERE id=?", [to, &id])?;
    }
    for id in snapshots {
        conn.execute("UPDATE save_snapshots SET gameId=? WHERE id=?", [to, &id])?;
    }
    Ok(())
}

pub fn start_job(conn: &Connection, id: &str, game_id: &str, operation: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM save_jobs WHERE gameId=? AND finishedAt IS NOT NULL",
        [game_id],
    )?;
    conn.execute(
        "INSERT INTO save_jobs(id,gameId,operation,state,startedAt) VALUES(?,?,?,'running',?)",
        params![id, game_id, operation, now_ms()],
    )?;
    Ok(())
}

pub fn finish_job(conn: &Connection, id: &str, state: &str, message: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE save_jobs SET state=?2,message=?3,finishedAt=?4 WHERE id=?1",
        params![id, state, message, now_ms()],
    )?;
    Ok(())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobResult {
    pub operation: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub finished_at: i64,
}

pub fn last_job(conn: &Connection, game_id: &str) -> Result<Option<JobResult>> {
    Ok(conn
        .query_row(
            "SELECT operation,state,message,finishedAt FROM save_jobs WHERE gameId=? AND finishedAt IS NOT NULL ORDER BY startedAt DESC,rowid DESC LIMIT 1",
            [game_id],
            |row| {
                Ok(JobResult {
                    operation: row.get(0)?,
                    state: row.get(1)?,
                    message: row.get(2)?,
                    finished_at: row.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn interrupt_jobs(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE save_jobs SET state='interrupted',message='GameLobbies closed before this finished.',finishedAt=? WHERE finishedAt IS NULL",
        [now_ms()],
    )?)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub dir: PathBuf,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    game_id: String,
    title: String,
    mapping_id: Option<String>,
    route_key: Option<String>,
    route_label: Option<String>,
}

pub fn default_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("save-backups")
}

impl Store {
    pub fn open(data_dir: &Path, prefs: &Prefs) -> Result<Self> {
        match &prefs.location {
            None => Self::create(&default_dir(data_dir)),
            Some(dir) => {
                let dir = PathBuf::from(dir);
                if !dir.join(MARKER).is_file() {
                    bail!(
                        "The backup location {} isn't available. Connect the drive or choose another location in Settings.",
                        dir.display()
                    );
                }
                Ok(Self { dir })
            }
        }
    }

    pub fn peek(data_dir: &Path, prefs: &Prefs) -> Option<Self> {
        match &prefs.location {
            None => Some(Self {
                dir: default_dir(data_dir),
            }),
            Some(_) => Self::open(data_dir, prefs).ok(),
        }
    }

    pub fn is_store(dir: &Path) -> bool {
        dir.join(MARKER).is_file()
    }

    pub fn create(dir: &Path) -> Result<Self> {
        let store = Self { dir: dir.into() };
        for folder in [store.snapshots(), store.tmp()] {
            std::fs::create_dir_all(&folder)
                .with_context(|| format!("The folder {} could not be created", folder.display()))?;
        }
        let marker = dir.join(MARKER);
        if !marker.is_file() {
            files::write_json(
                &marker,
                &serde_json::json!({"format":"gamelobbies-save-store","version":1}),
            )?;
        }
        Ok(store)
    }

    pub fn snapshots(&self) -> PathBuf {
        self.dir.join("snapshots")
    }

    fn is_same_place(&self, other: &Store) -> Result<bool> {
        if same_file::is_same_file(self.snapshots(), other.snapshots())
            .with_context(|| format!("{} could not be read", other.dir.display()))?
        {
            return Ok(true);
        }
        let name = format!("probe-{}", uuid::Uuid::new_v4());
        let probe = self.snapshots().join(&name);
        std::fs::File::create_new(&probe)
            .with_context(|| format!("{} could not be written", self.dir.display()))?;
        let seen = other.snapshots().join(&name).try_exists();
        let _ = std::fs::remove_file(&probe);
        seen.with_context(|| format!("{} could not be read", other.dir.display()))
    }

    pub fn tmp(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    pub fn snapshot_dir(&self, id: &str) -> PathBuf {
        self.snapshots().join(id)
    }

    pub fn has(&self, id: &str) -> bool {
        files::valid_id(id) && self.snapshot_dir(id).join(MANIFEST).is_file()
    }

    pub fn manifest(&self, id: &str) -> Result<Manifest> {
        if !self.has(id) {
            bail!("The files of this backup are missing.");
        }
        let manifest = read_manifest(&self.snapshot_dir(id))?;
        if manifest.snapshot_id != id {
            bail!("The backup's file list is damaged.");
        }
        Ok(manifest)
    }

    pub fn file(&self, id: &str, file: &ManifestFile) -> PathBuf {
        data_file(&self.snapshot_dir(id), &file.root, &file.path)
    }

    pub fn commit(&self, temp: &Path, id: &str) -> Result<()> {
        let target = self.snapshot_dir(id);
        if target.exists() {
            bail!("A backup with this id already exists.");
        }
        files::rename(temp, &target).context("The finished backup could not be stored")
    }
}

pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    files::parse_manifest(&files::read_limited(
        &dir.join(MANIFEST),
        MAX_MANIFEST_BYTES,
    )?)
}

pub fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<()> {
    files::write_json(&dir.join(MANIFEST), manifest)
}

pub fn data_file(dir: &Path, root: &str, relative: &str) -> PathBuf {
    files::join(&dir.join("files").join(root), relative)
}

pub fn verify(dir: &Path, manifest: &Manifest, ctl: &Ctl) -> Result<()> {
    let total: u64 = manifest.files.iter().map(|f| f.size).sum();
    let mut done = 0;
    for file in &manifest.files {
        (ctl.progress)(Phase::Verifying, done, total);
        let (size, hash) = files::hash_file(&data_file(dir, &file.root, &file.path), ctl)?;
        if size != file.size || hash != file.sha256 {
            bail!("The backup's copy of {} is damaged.", file.path);
        }
        done += size;
    }
    (ctl.progress)(Phase::Verifying, total, total);
    Ok(())
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(store: &Store) -> Result<Self> {
        let dir = store.tmp().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("The folder {} could not be created", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if self.0.exists() {
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                log::warn!("Could not remove unfinished backup files: {e}");
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub title: String,
    pub source_id: Option<String>,
    pub app_id: Option<String>,
    pub route_label: Option<String>,
    pub must_include: HashSet<(String, String)>,
}

#[derive(Debug, PartialEq)]
pub enum Captured {
    Stored {
        snapshot: Box<Snapshot>,
        links: usize,
    },
    Unchanged,
    Empty,
}

struct Listed {
    root: String,
    base: PathBuf,
    file: files::Found,
}

fn list(
    mapping: &Mapping,
    request: &Request,
    reason: Reason,
    ctl: &Ctl,
) -> Result<(Vec<Listed>, usize)> {
    let mut out = Vec::new();
    let mut links = 0;
    let mut bytes = 0u64;
    for root in &mapping.roots {
        let base = PathBuf::from(&root.path);
        match std::fs::symlink_metadata(&base) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if reason == Reason::PreRestore {
                    continue;
                }
                bail!("The save folder {} is missing.", root.path);
            }
            Err(e) => {
                return Err(e)
                    .with_context(|| format!("The folder {} could not be read", root.path))
            }
        }
        let listing = files::list_files(&base, ctl)?;
        links += listing.links;
        for file in listing.files {
            if files::excluded(&mapping.exclusions, &file.path)
                && !request
                    .must_include
                    .contains(&(root.id.clone(), files::fold(&file.path)))
            {
                continue;
            }
            bytes = bytes.saturating_add(file.size);
            out.push(Listed {
                root: root.id.clone(),
                base: base.clone(),
                file,
            });
        }
    }
    if out.len() > files::MAX_FILES || bytes > files::MAX_BYTES {
        bail!("These folders hold too many files for a save backup. Choose the folders that hold only the saves.");
    }
    Ok((out, links))
}

fn same_listing(a: &[Listed], b: &[Listed]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.root == b.root && a.file == b.file)
}

fn entry(listed: &Listed, sha256: String) -> ManifestFile {
    ManifestFile {
        root: listed.root.clone(),
        path: listed.file.path.clone(),
        size: listed.file.size,
        sha256,
        modified: files::millis(listed.file.modified),
    }
}

fn source_of(listed: &Listed) -> PathBuf {
    files::join(&listed.base, &listed.file.path)
}

fn hash_live(listed: &[Listed], ctl: &Ctl) -> Result<Vec<ManifestFile>> {
    let total: u64 = listed.iter().map(|l| l.file.size).sum();
    let mut done = 0;
    listed
        .iter()
        .map(|l| {
            (ctl.progress)(Phase::Checking, done, total);
            let (_, hash) = files::hash_file(&source_of(l), ctl)?;
            done += l.file.size;
            Ok(entry(l, hash))
        })
        .collect()
}

fn copy_once(
    mapping: &Mapping,
    request: &Request,
    reason: Reason,
    listed: &[Listed],
    dir: &Path,
    ctl: &Ctl,
) -> Result<Option<Vec<ManifestFile>>> {
    let total: u64 = listed.iter().map(|l| l.file.size).sum();
    let mut done = 0u64;
    let mut out = Vec::with_capacity(listed.len());
    for l in listed {
        let target = data_file(dir, &l.root, &l.file.path);
        let (size, hash) = files::copy_file(
            &source_of(l),
            &target,
            Some(l.file.modified),
            ctl,
            &mut |n| {
                done += n;
                (ctl.progress)(Phase::Copying, done.min(total), total);
            },
        )?;
        if size != l.file.size {
            return Ok(None);
        }
        out.push(entry(l, hash));
    }
    let (again, _) = list(mapping, request, reason, ctl)?;
    Ok(same_listing(listed, &again).then_some(out))
}

pub fn capture(
    db: &Db,
    store: &Store,
    mapping: &Mapping,
    reason: Reason,
    request: &Request,
    ctl: &Ctl,
) -> Result<Captured> {
    (ctl.progress)(Phase::Checking, 0, 0);
    let (mut listed, mut links) = list(mapping, request, reason, ctl)?;
    if listed.is_empty() {
        return Ok(Captured::Empty);
    }
    if reason != Reason::PreRestore {
        let newest = snapshots(&db.lock(), Some(&mapping.game_id))?
            .into_iter()
            .find(|s| s.mapping_id.as_deref() == Some(mapping.id.as_str()));
        if let Some(newest) = newest.filter(|s| store.has(&s.id)) {
            let size: u64 = listed.iter().map(|l| l.file.size).sum();
            if newest.files == listed.len() as u64 && newest.bytes == size {
                match hash_live(&listed, ctl) {
                    Ok(live) if files::fingerprint(&live) == newest.fingerprint => {
                        return Ok(Captured::Unchanged)
                    }
                    Err(e) if e.is::<files::Cancelled>() => return Err(e),
                    _ => {}
                }
            }
        }
    }
    let mut last_error = None;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            ctl.pause(RETRY_WAIT)?;
            (listed, links) = list(mapping, request, reason, ctl)?;
            if listed.is_empty() {
                return Ok(Captured::Empty);
            }
        }
        let total: u64 = listed.iter().map(|l| l.file.size).sum();
        files::enough_space(files::free_space(&store.dir), total, &store.dir)?;
        let temp = TempDir::new(store)?;
        let copied = match copy_once(mapping, request, reason, &listed, &temp.0, ctl) {
            Ok(copied) => copied,
            Err(e) if e.is::<files::Cancelled>() => return Err(e),
            Err(e) => {
                last_error = Some(e);
                continue;
            }
        };
        let Some(copied) = copied else {
            last_error = None;
            continue;
        };
        let id = uuid::Uuid::new_v4().to_string();
        let used: HashSet<&str> = copied.iter().map(|f| f.root.as_str()).collect();
        let manifest = Manifest {
            format: files::FORMAT.into(),
            version: files::VERSION,
            snapshot_id: id.clone(),
            created_at: now_ms(),
            reason: reason.as_str().into(),
            game: files::ManifestGame {
                title: request.title.clone(),
                source_id: request.source_id.clone(),
                app_id: request.app_id.clone(),
            },
            roots: mapping
                .roots
                .iter()
                .filter(|r| used.contains(r.id.as_str()))
                .map(|r| files::ManifestRoot { id: r.id.clone() })
                .collect(),
            fingerprint: files::fingerprint(&copied),
            files: copied,
        };
        files::check_manifest(&manifest)?;
        verify(&temp.0, &manifest, ctl)?;
        let snapshot = keep(
            db,
            store,
            &temp,
            &manifest,
            Meta {
                game_id: &mapping.game_id,
                title: &request.title,
                mapping_id: Some(&mapping.id),
                route_key: mapping.route_key.as_deref(),
                route_label: request.route_label.as_deref(),
                reason,
                pinned: false,
            },
        )?;
        return Ok(Captured::Stored {
            snapshot: Box::new(snapshot),
            links,
        });
    }
    Err(last_error.unwrap_or_else(|| {
        anyhow!("The save files kept changing while they were copied. Nothing was stored; try again when the game is closed.")
    }))
}

pub struct Meta<'a> {
    pub game_id: &'a str,
    pub title: &'a str,
    pub mapping_id: Option<&'a str>,
    pub route_key: Option<&'a str>,
    pub route_label: Option<&'a str>,
    pub reason: Reason,
    pub pinned: bool,
}

pub fn keep(
    db: &Db,
    store: &Store,
    temp: &TempDir,
    manifest: &Manifest,
    meta: Meta,
) -> Result<Snapshot> {
    write_manifest(&temp.0, manifest)?;
    files::write_json(
        &temp.0.join(RECORD),
        &Record {
            game_id: meta.game_id.into(),
            title: meta.title.into(),
            mapping_id: meta.mapping_id.map(Into::into),
            route_key: meta.route_key.map(Into::into),
            route_label: meta.route_label.map(Into::into),
        },
    )?;
    store.commit(&temp.0, &manifest.snapshot_id)?;
    let conn = db.lock();
    insert(&conn, manifest, &meta)?;
    snapshot(&conn, &manifest.snapshot_id)
}

fn insert(conn: &Connection, manifest: &Manifest, meta: &Meta) -> Result<()> {
    let bytes: u64 = manifest.files.iter().map(|f| f.size).sum();
    conn.execute(
        "INSERT INTO save_snapshots(id,gameId,originId,gameTitle,mappingId,routeKey,routeLabel,createdAt,reason,pinned,bytes,files,fingerprint,manifestVersion)
         VALUES(?1,COALESCE((SELECT gameId FROM save_mappings WHERE id=?3),(SELECT gameId FROM game_links WHERE memberId=?2),?2),?2,?4,?3,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            manifest.snapshot_id,
            meta.game_id,
            meta.mapping_id,
            meta.title,
            meta.route_key,
            meta.route_label,
            manifest.created_at,
            meta.reason.as_str(),
            meta.pinned,
            bytes as i64,
            manifest.files.len() as i64,
            manifest.fingerprint,
            manifest.version
        ],
    )?;
    Ok(())
}

pub fn delete_snapshot(db: &Db, store: &Store, id: &str, needed: &HashSet<String>) -> Result<()> {
    if !files::valid_id(id) {
        bail!("That backup no longer exists.");
    }
    if needed.contains(id) {
        bail!("This backup is needed to undo a restore that didn't finish. Resolve that first.");
    }
    let dir = store.snapshot_dir(id);
    let trash = store.tmp().join(format!("deleted-{id}"));
    if dir.exists() {
        std::fs::create_dir_all(store.tmp())?;
        files::rename(&dir, &trash).context("The backup could not be deleted")?;
    }
    db.lock()
        .execute("DELETE FROM save_snapshots WHERE id=?", [id])?;
    if trash.exists() {
        if let Err(e) = std::fs::remove_dir_all(&trash) {
            log::warn!("Could not remove the files of a deleted save backup yet: {e}");
        }
    }
    Ok(())
}

pub struct Cleanup {
    pub delete: Vec<String>,
    pub over_budget: bool,
}

pub fn plan_cleanup(
    all: &[Snapshot],
    keep: usize,
    budget: Option<u64>,
    needed: &HashSet<String>,
) -> Cleanup {
    let group = |s: &Snapshot| {
        s.mapping_id
            .clone()
            .unwrap_or_else(|| format!("game:{}", s.game_id))
    };
    let mut order: Vec<&Snapshot> = all.iter().filter(|s| !s.missing).collect();
    order.sort_by_key(|s| std::cmp::Reverse(s.created_at));
    let mut newest: HashSet<String> = HashSet::new();
    let mut unpinned: HashMap<String, usize> = HashMap::new();
    let mut delete = Vec::new();
    let mut removable = Vec::new();
    let mut total: u64 = order.iter().map(|s| s.bytes).sum();
    for s in &order {
        let first = newest.insert(group(s));
        if s.pinned {
            continue;
        }
        let count = unpinned.entry(group(s)).or_default();
        *count += 1;
        if first || needed.contains(&s.id) {
            continue;
        }
        if *count > keep {
            delete.push(s.id.clone());
            total = total.saturating_sub(s.bytes);
        } else {
            removable.push(*s);
        }
    }
    let Some(budget) = budget else {
        return Cleanup {
            delete,
            over_budget: false,
        };
    };
    while total > budget {
        let Some(oldest) = removable.pop() else { break };
        delete.push(oldest.id.clone());
        total = total.saturating_sub(oldest.bytes);
    }
    Cleanup {
        delete,
        over_budget: total > budget,
    }
}

pub fn with_presence(store: Option<&Store>, mut list: Vec<Snapshot>) -> Vec<Snapshot> {
    for s in &mut list {
        s.missing = store.is_some_and(|store| !store.has(&s.id));
    }
    list
}

pub fn budget_of(prefs: &Prefs) -> Option<u64> {
    (prefs.budget_mb > 0).then(|| prefs.budget_mb.saturating_mul(1024 * 1024))
}

pub fn apply_retention(
    db: &Db,
    store: &Store,
    prefs: &Prefs,
    needed: &HashSet<String>,
) -> Result<bool> {
    let all = snapshots(&db.lock(), None)?;
    let all = with_presence(Some(store), all);
    let plan = plan_cleanup(&all, prefs.keep as usize, budget_of(prefs), needed);
    for id in &plan.delete {
        delete_snapshot(db, store, id, needed)?;
    }
    if !plan.delete.is_empty() {
        log::info!("Removed {} old save backups.", plan.delete.len());
    }
    Ok(plan.over_budget)
}

pub fn clean_up(db: &Db, store: &Store) -> Result<()> {
    for entry in std::fs::read_dir(store.tmp())?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let deleted = name.strip_prefix("deleted-");
        if !files::valid_id(deleted.unwrap_or(&name)) || !entry.file_type()?.is_dir() {
            continue;
        }
        if let Some(id) = deleted {
            if !store.has(id) {
                db.lock()
                    .execute("DELETE FROM save_snapshots WHERE id=?", [id])?;
            }
        }
        if let Err(e) = std::fs::remove_dir_all(entry.path()) {
            log::warn!("Could not remove unfinished save backup files: {e}");
        }
    }
    adopt_unknown(db, store)
}

pub fn check_target(db: &Db, target: &Path) -> Result<()> {
    let known = snapshots(&db.lock(), None)?;
    if known.is_empty() || !Store::is_store(target) {
        return Ok(());
    }
    let store = Store { dir: target.into() };
    let mut unknown = 0;
    for entry in std::fs::read_dir(store.snapshots())? {
        let id = entry?.file_name().to_string_lossy().into_owned();
        if store.has(&id) && !known.iter().any(|s| s.id == id) {
            unknown += 1;
        }
    }
    if unknown > 0 {
        bail!(
            "{} already holds other save backups ({unknown}), for example of another PC or from an earlier location. Nothing was changed. Choose another folder, or delete that one yourself if you don't need them.",
            target.display()
        );
    }
    Ok(())
}

pub fn adopt_unknown(db: &Db, store: &Store) -> Result<()> {
    let known: HashSet<String> = snapshots(&db.lock(), None)?
        .into_iter()
        .map(|s| s.id)
        .collect();
    for entry in std::fs::read_dir(store.snapshots())?.flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        if known.contains(&id) || !store.has(&id) {
            continue;
        }
        if let Err(e) = adopt(db, store, &id) {
            log::warn!("A save backup without a library entry could not be added: {e:#}");
        }
    }
    Ok(())
}

fn adopt(db: &Db, store: &Store, id: &str) -> Result<()> {
    let manifest = store.manifest(id)?;
    let raw = files::read_limited(&store.snapshot_dir(id).join(RECORD), 1024 * 1024)?;
    let record: Record = serde_json::from_slice(&raw)?;
    if record.game_id.is_empty() {
        bail!("the record names no game");
    }
    let reason = serde_json::from_value(serde_json::json!(manifest.reason))?;
    insert(
        &db.lock(),
        &manifest,
        &Meta {
            game_id: &record.game_id,
            title: &record.title,
            mapping_id: record.mapping_id.as_deref(),
            route_key: record.route_key.as_deref(),
            route_label: record.route_label.as_deref(),
            reason,
            pinned: true,
        },
    )
}

pub fn copy_store(store: &Store, target: &Path, ctl: &Ctl) -> Result<Store> {
    let ids: Vec<String> = std::fs::read_dir(store.snapshots())?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|id| store.has(id))
        .collect();
    let manifests = ids
        .iter()
        .map(|id| store.manifest(id))
        .collect::<Result<Vec<_>>>()?;
    let total: u64 = manifests
        .iter()
        .flat_map(|m| m.files.iter().map(|f| f.size))
        .sum();
    files::enough_space(files::free_space(target), total, target)?;
    let next = Store::create(target)?;
    if next.is_same_place(store)? {
        bail!("That is the current backup location under another name. Choose another folder.");
    }
    let mut done = 0u64;
    for manifest in &manifests {
        let id = &manifest.snapshot_id;
        if next.has(id) {
            verify(&next.snapshot_dir(id), &next.manifest(id)?, ctl)?;
            if next.manifest(id)?.fingerprint == manifest.fingerprint {
                continue;
            }
            bail!("The new location already holds a different backup with the same id.");
        }
        let temp = TempDir::new(&next)?;
        for file in &manifest.files {
            let (size, hash) = files::copy_file(
                &store.file(id, file),
                &data_file(&temp.0, &file.root, &file.path),
                file.time(),
                ctl,
                &mut |n| {
                    done += n;
                    (ctl.progress)(Phase::Copying, done.min(total), total);
                },
            )?;
            if size != file.size || hash != file.sha256 {
                bail!(
                    "A backup in the current location is damaged ({}). Nothing was changed.",
                    file.path
                );
            }
        }
        verify(&temp.0, manifest, ctl)?;
        write_manifest(&temp.0, manifest)?;
        let record = store.snapshot_dir(id).join(RECORD);
        if record.is_file() {
            files::copy_file(&record, &temp.0.join(RECORD), None, ctl, &mut |_| {})?;
        }
        next.commit(&temp.0, id)?;
    }
    Ok(next)
}

#[derive(Debug, PartialEq)]
pub enum OldCopy {
    Deleted,
    Kept(usize),
    Gone,
}

fn same_backup(old: &Store, current: &Store, id: &str) -> bool {
    match (old.manifest(id), current.manifest(id)) {
        (Ok(a), Ok(b)) => a.fingerprint == b.fingerprint,
        _ => false,
    }
}

pub fn remove_old_store(db: &Db, old: &Path, current: &Store, ctl: &Ctl) -> Result<OldCopy> {
    let old = Store { dir: old.into() };
    let gone = matches!(old.dir.try_exists(), Ok(false));
    if gone && old.dir.parent().is_some_and(Path::is_dir) {
        return Ok(OldCopy::Gone);
    }
    if !old.dir.join(MARKER).is_file() {
        bail!(
            "The old backup location {} isn't available.",
            old.dir.display()
        );
    }
    if files::fold(&old.dir.to_string_lossy()) == files::fold(&current.dir.to_string_lossy()) {
        bail!("That is the current backup location.");
    }
    if current.is_same_place(&old)? {
        bail!("The old location is the current backup location under another name, so nothing was deleted.");
    }
    if snapshots(&db.lock(), None)?
        .iter()
        .any(|s| old.has(&s.id) && !current.has(&s.id))
    {
        bail!("The old location still holds a backup that the current one doesn't have, so nothing was deleted.");
    }
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(old.snapshots())? {
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().into_owned();
        if !files::valid_id(&id) || !entry.file_type()?.is_dir() {
            continue;
        }
        let kept = current.snapshot_dir(&id);
        if kept.exists() && same_file::is_same_file(entry.path(), &kept)? {
            bail!("The current location uses files of the old one, so nothing was deleted.");
        }
        ids.push(id);
    }
    std::fs::create_dir_all(old.tmp())?;
    let mut only_here = std::fs::read_dir(old.tmp())?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("deleted-"))
        .count();
    for id in ids {
        if !same_backup(&old, current, &id) {
            only_here += 1;
            continue;
        }
        let dir = old.snapshot_dir(&id);
        let trash = old.tmp().join(format!("deleted-{id}"));
        files::rename(&dir, &trash)
            .with_context(|| format!("{} could not be deleted", dir.display()))?;
        let checked = current
            .manifest(&id)
            .and_then(|manifest| verify(&current.snapshot_dir(&id), &manifest, ctl));
        if let Err(e) = checked {
            files::rename(&trash, &dir).with_context(|| {
                format!("A backup of the old location is now in {}", trash.display())
            })?;
            return Err(e.context(
                "A backup in the current location couldn't be confirmed, so its old copy was kept",
            ));
        }
        std::fs::remove_dir_all(&trash)
            .with_context(|| format!("{} could not be deleted", trash.display()))?;
    }
    if only_here > 0 {
        return Ok(OldCopy::Kept(only_here));
    }
    std::fs::remove_file(old.dir.join(MARKER))?;
    for dir in [old.snapshots(), old.tmp(), old.dir] {
        let _ = std::fs::remove_dir(dir);
    }
    Ok(OldCopy::Deleted)
}
#[cfg(test)]
#[path = "save_backups.tests.rs"]
pub mod tests;
