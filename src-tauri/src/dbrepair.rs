// Detects and repairs a damaged `library.sqlite`. `open_or_repair` is the start-up path: a library
// that fails `PRAGMA quick_check` is copied with the online backup API, repaired into a new file
// (every readable row, salvaged row by row where a b-tree is damaged) and swapped in before any
// connection is kept; the damaged files are kept next to it. The source is only opened read-only
// and the result is checked with `integrity_check`. `backup_to` makes every app-made copy with the
// online backup API, so a copy is a consistent snapshot including the WAL.

use anyhow::{anyhow, bail, Context, Result};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, DatabaseName, OpenFlags};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

const CHECK_LIMIT: u32 = 200;
const PROBE_MARGIN: i64 = 1_000;
const MAX_PROBES: i64 = 2_000_000;

pub fn quick_check(conn: &Connection) -> Vec<String> {
    check(conn, "quick_check")
}

pub fn integrity_check(conn: &Connection) -> Vec<String> {
    check(conn, "integrity_check")
}

fn check(conn: &Connection, pragma: &str) -> Vec<String> {
    let run = || -> rusqlite::Result<Vec<String>> {
        let mut stmt = conn.prepare(&format!("PRAGMA {pragma}({CHECK_LIMIT})"))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    };
    match run() {
        Ok(rows) if rows.len() == 1 && rows[0] == "ok" => Vec::new(),
        Ok(rows) if rows.is_empty() => vec![format!("{pragma} returned nothing")],
        Ok(rows) => rows,
        Err(e) => vec![format!("{pragma} failed: {e}")],
    }
}

pub fn backup_to(conn: &Connection, dest: &Path) -> Result<()> {
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    conn.backup(DatabaseName::Main, dest, None)
        .with_context(|| format!("backing up the library to {}", dest.display()))
}

fn file_uri(path: &Path, query: &str) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file:");
    if !raw.starts_with('/') {
        out.push_str("///");
    } else {
        out.push_str("//");
    }
    for c in raw.chars() {
        match c {
            '%' => out.push_str("%25"),
            '?' => out.push_str("%3f"),
            '#' => out.push_str("%23"),
            _ => out.push(c),
        }
    }
    if !query.is_empty() {
        out.push('?');
        out.push_str(query);
    }
    out
}

pub fn open_source(path: &Path, ignore_wal: bool) -> Result<Connection> {
    if !path.is_file() {
        bail!("{} does not exist", path.display());
    }
    let query = if ignore_wal { "immutable=1" } else { "mode=ro" };
    let conn = Connection::open_with_flags(
        file_uri(path, query),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .with_context(|| format!("opening {} read-only", path.display()))?;
    Ok(conn)
}

#[derive(Debug, Clone, Default)]
pub struct RepairOptions {
    pub ignore_wal: bool,
    pub drop_caches: bool,
    pub screenshots_dir: Option<PathBuf>,
    pub known_good: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableReport {
    pub name: String,
    pub in_source: bool,
    pub damaged: bool,
    pub copied: usize,
    pub rejected: usize,
    pub unreadable: usize,
    pub dropped: bool,
    pub from_backup: usize,
    pub from_files: usize,
    pub orphans_removed: usize,
}

#[derive(Debug, Clone, Default)]
pub struct RepairReport {
    pub source_findings: Vec<String>,
    pub tables: Vec<TableReport>,
    pub integrity: Vec<String>,
}

impl RepairReport {
    pub fn healthy(&self) -> bool {
        self.integrity.is_empty()
    }

    #[cfg(test)]
    pub fn table(&self, name: &str) -> Option<&TableReport> {
        self.tables.iter().find(|t| t.name == name)
    }

    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        for t in &self.tables {
            if t.dropped {
                lines.push(format!(
                    "{}: cleared (cache, rebuilt automatically)",
                    t.name
                ));
            } else if t.damaged || t.rejected > 0 || t.unreadable > 0 || t.orphans_removed > 0 {
                let mut parts = vec![format!("{} kept", t.copied)];
                if t.unreadable > 0 {
                    parts.push(format!("{} unreadable", t.unreadable));
                }
                if t.rejected > 0 {
                    parts.push(format!("{} invalid", t.rejected));
                }
                if t.from_backup > 0 {
                    parts.push(format!("{} from backup", t.from_backup));
                }
                if t.from_files > 0 {
                    parts.push(format!("{} rebuilt from files", t.from_files));
                }
                if t.orphans_removed > 0 {
                    parts.push(format!("{} orphaned links removed", t.orphans_removed));
                }
                lines.push(format!("{}: {}", t.name, parts.join(", ")));
            }
        }
        lines.join("\n")
    }
}

const CACHE_TABLES: &[&str] = &[
    "cover_cache",
    "cover_failures",
    "game_metadata",
    "wikimedia_match",
    "achievement_cache",
    "retro_game_list",
    "retro_game",
    "retro_game_hash",
    "retro_rom_hash",
    "retro_overview",
];

#[derive(Debug, Clone)]
struct Column {
    name: String,
    decl: String,
    not_null: bool,
    pk: bool,
}

fn columns(conn: &Connection, schema: &str, table: &str) -> Result<Vec<Column>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT name,type,\"notnull\",pk FROM {schema}.pragma_table_info(?)"
    ))?;
    let cols = stmt
        .query_map([table], |r| {
            Ok(Column {
                name: r.get(0)?,
                decl: r.get::<_, String>(1)?.to_ascii_uppercase(),
                not_null: r.get::<_, i64>(2)? != 0,
                pk: r.get::<_, i64>(3)? != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(cols)
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn damaged_tables(source: &Connection, findings: &[String]) -> HashSet<String> {
    let mut by_root: HashMap<i64, String> = HashMap::new();
    let mut by_name: HashMap<String, String> = HashMap::new();
    if let Ok(mut stmt) =
        source.prepare("SELECT name,tbl_name,rootpage FROM sqlite_master WHERE rootpage>0")
    {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for (name, table, root) in rows.flatten() {
                by_root.insert(root, table.clone());
                by_name.insert(name, table);
            }
        }
    }
    let tree = regex::Regex::new(r"Tree (\d+) page").unwrap();
    let index = regex::Regex::new(r"index (\S+)").unwrap();
    let value = regex::Regex::new(r"value in (\w+)\.").unwrap();
    let mut out = HashSet::new();
    for f in findings {
        for c in tree.captures_iter(f) {
            if let Some(t) = c[1].parse().ok().and_then(|r: i64| by_root.get(&r)) {
                out.insert(t.clone());
            }
        }
        for c in index.captures_iter(f).chain(value.captures_iter(f)) {
            if let Some(t) = by_name.get(&c[1]) {
                out.insert(t.clone());
            }
        }
    }
    out
}

fn fits(col: &Column, v: &ValueRef) -> bool {
    match v {
        ValueRef::Null => !(col.not_null || col.pk),
        ValueRef::Text(t) => {
            std::str::from_utf8(t).is_ok()
                && !(col.decl.contains("INT")
                    || col.decl.contains("REAL")
                    || col.decl.contains("FLOA")
                    || col.decl.contains("DOUB"))
        }
        ValueRef::Integer(_) => {
            !(col.decl.contains("CHAR") || col.decl.contains("CLOB") || col.decl.contains("TEXT"))
        }
        ValueRef::Real(_) => {
            !(col.decl.contains("INT")
                || col.decl.contains("CHAR")
                || col.decl.contains("CLOB")
                || col.decl.contains("TEXT"))
        }
        ValueRef::Blob(_) => {
            !(col.decl.contains("INT")
                || col.decl.contains("CHAR")
                || col.decl.contains("CLOB")
                || col.decl.contains("TEXT")
                || col.decl.contains("REAL"))
        }
    }
}

type Row = Vec<Value>;

fn read_row(r: &rusqlite::Row, cols: &[Column]) -> rusqlite::Result<Option<Row>> {
    let mut out = Vec::with_capacity(cols.len());
    for (i, col) in cols.iter().enumerate() {
        let v = r.get_ref(i)?;
        if !fits(col, &v) {
            return Ok(None);
        }
        out.push(Value::from(v));
    }
    Ok(Some(out))
}

fn plausible(table: &str, names: &[String], row: &Row, game_ids: &HashSet<String>) -> bool {
    let get = |name: &str| names.iter().position(|n| n == name).map(|i| &row[i]);
    let text = |name: &str| match get(name) {
        Some(Value::Text(s)) => Some(s.as_str()),
        _ => None,
    };
    match table {
        "cover_cache" => {
            text("url").is_some_and(|u| u.starts_with("https://"))
                && text("file").is_some_and(crate::covercache::is_cache_file_name)
        }
        "game_metadata" => {
            text("gameId").is_some_and(|g| game_ids.contains(g))
                && match get("json") {
                    Some(Value::Text(j)) => serde_json::from_str::<serde_json::Value>(j).is_ok(),
                    Some(Value::Null) | None => true,
                    _ => false,
                }
        }
        "achievement_cache" => {
            ["definitions", "percents", "progress", "meta"]
                .iter()
                .all(|column| match get(column) {
                    Some(Value::Text(j)) => serde_json::from_str::<serde_json::Value>(j).is_ok(),
                    Some(Value::Null) | None => true,
                    _ => false,
                })
        }
        "game_screenshots" => {
            let (Some(game), Some(file), Some(hash)) = (text("gameId"), text("file"), text("hash"))
            else {
                return false;
            };
            crate::screenshots::valid_relative(file).is_some_and(|(dir, name)| {
                dir == crate::screenshots::dir_for(game) && name.starts_with(hash)
            }) && hash.len() == 32
        }
        "retro_match" => {
            text("gameId").is_some_and(|g| game_ids.contains(g))
                && text("status").is_some_and(|s| {
                    matches!(
                        s,
                        "matched"
                            | "ambiguous"
                            | "unmatched"
                            | "unsupported"
                            | "pending"
                            | "removed"
                    )
                })
                && match get("candidates") {
                    Some(Value::Text(j)) => serde_json::from_str::<Vec<u32>>(j).is_ok(),
                    _ => false,
                }
        }
        _ => true,
    }
}

struct Read {
    rows: Vec<Row>,
    rejected: usize,
    unreadable: usize,
    clean: bool,
}

fn scan(source: &Connection, table: &str, cols: &[Column]) -> (Vec<(i64, Option<Row>)>, bool) {
    let list = cols
        .iter()
        .map(|c| quote(&c.name))
        .collect::<Vec<_>>()
        .join(",");
    let mut out = Vec::new();
    let Ok(mut stmt) = source.prepare(&format!("SELECT rowid,{list} FROM main.{}", quote(table)))
    else {
        return (out, false);
    };
    let Ok(mut rows) = stmt.query([]) else {
        return (out, false);
    };
    loop {
        match rows.next() {
            Ok(Some(r)) => {
                let Ok(rowid) = r.get::<_, i64>(0) else {
                    return (out, false);
                };
                let mut values = Vec::with_capacity(cols.len());
                let mut ok = true;
                for (i, col) in cols.iter().enumerate() {
                    match r.get_ref(i + 1) {
                        Ok(v) if fits(col, &v) => values.push(Value::from(v)),
                        Ok(_) => ok = false,
                        Err(_) => return (out, false),
                    }
                }
                out.push((rowid, ok.then_some(values)));
            }
            Ok(None) => return (out, true),
            Err(_) => return (out, false),
        }
    }
}

fn salvage(source: &Connection, table: &str, cols: &[Column]) -> Read {
    let (scanned, _) = scan(source, table, cols);
    let list = cols
        .iter()
        .map(|c| quote(&c.name))
        .collect::<Vec<_>>()
        .join(",");
    let max_seen = scanned.iter().map(|(id, _)| *id).max().unwrap_or(0);
    let max_rowid: i64 = source
        .query_row(
            &format!("SELECT max(rowid) FROM main.{}", quote(table)),
            [],
            |r| r.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten()
        .unwrap_or(0);
    let upper = max_seen
        .max(max_rowid)
        .saturating_add(PROBE_MARGIN)
        .min(MAX_PROBES);
    let mut found: BTreeMap<i64, Option<Row>> = BTreeMap::new();
    let mut unreadable = 0;
    if let Ok(mut stmt) = source.prepare(&format!(
        "SELECT {list} FROM main.{} WHERE rowid=?",
        quote(table)
    )) {
        let mut errors = HashSet::new();
        for rowid in 1..=upper {
            let mut rows = match stmt.query([rowid]) {
                Ok(rows) => rows,
                Err(_) => {
                    errors.insert(rowid);
                    continue;
                }
            };
            match rows.next() {
                Ok(Some(r)) => match read_row(r, cols) {
                    Ok(row) => {
                        found.insert(rowid, row);
                    }
                    Err(_) => {
                        errors.insert(rowid);
                    }
                },
                Ok(None) => {}
                Err(_) => {
                    errors.insert(rowid);
                }
            }
        }
        for (rowid, row) in &scanned {
            if !found.contains_key(rowid) {
                errors.remove(rowid);
                found.insert(*rowid, row.clone());
            }
        }
        unreadable = errors.len();
    } else {
        for (rowid, row) in scanned {
            found.entry(rowid).or_insert(row);
        }
    }
    let rejected = found.values().filter(|r| r.is_none()).count();
    Read {
        rows: found.into_values().flatten().collect(),
        rejected,
        unreadable,
        clean: false,
    }
}

fn read_table(source: &Connection, table: &str, cols: &[Column], damaged: bool) -> Read {
    if !damaged {
        let (scanned, complete) = scan(source, table, cols);
        let ids: HashSet<i64> = scanned.iter().map(|(id, _)| *id).collect();
        let valid = scanned.iter().all(|(_, r)| r.is_some());
        if complete && valid && ids.len() == scanned.len() {
            return Read {
                rows: scanned.into_iter().filter_map(|(_, r)| r).collect(),
                rejected: 0,
                unreadable: 0,
                clean: true,
            };
        }
    }
    salvage(source, table, cols)
}

fn insert_sql(table: &str, names: &[String]) -> String {
    format!(
        "INSERT INTO main.{}({}) VALUES({})",
        quote(table),
        names.iter().map(|n| quote(n)).collect::<Vec<_>>().join(","),
        vec!["?"; names.len()].join(",")
    )
}

fn insert_rows(
    dest: &Connection,
    table: &str,
    names: &[String],
    rows: &[Row],
) -> Result<(usize, usize)> {
    let mut stmt = dest.prepare(&insert_sql(table, names))?;
    let (mut ok, mut rejected) = (0, 0);
    for row in rows {
        match stmt.execute(rusqlite::params_from_iter(row.iter())) {
            Ok(_) => ok += 1,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                rejected += 1
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok((ok, rejected))
}

pub fn repair_library(source: &Path, dest: &Path, options: &RepairOptions) -> Result<RepairReport> {
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    let src = open_source(source, options.ignore_wal)?;
    let result = build(&src, dest, options);
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut p = dest.as_os_str().to_owned();
            p.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(p));
        }
    }
    result
}

fn build(src: &Connection, dest_path: &Path, options: &RepairOptions) -> Result<RepairReport> {
    let mut report = RepairReport {
        source_findings: integrity_check(src),
        ..Default::default()
    };
    let named = damaged_tables(src, &report.source_findings);
    let dest =
        Connection::open(dest_path).with_context(|| format!("creating {}", dest_path.display()))?;
    crate::db::create_schema(&dest)?;
    dest.pragma_update(None, "foreign_keys", "OFF")?;
    let triggers: Vec<(String, String)> = dest
        .prepare("SELECT name,sql FROM sqlite_master WHERE type='trigger'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let tx = dest.unchecked_transaction()?;
    for (name, _) in &triggers {
        tx.execute_batch(&format!("DROP TRIGGER {}", quote(name)))?;
    }
    let dest_tables: Vec<String> = tx
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY rowid")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for t in &dest_tables {
        tx.execute_batch(&format!("DELETE FROM {}", quote(t)))?;
    }
    let src_tables: Vec<(String, String)> = src
        .prepare("SELECT name,sql FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql IS NOT NULL ORDER BY rowid")
        .and_then(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap_or_default();
    let mut order = dest_tables.clone();
    for (name, sql) in &src_tables {
        if !order.contains(name) && tx.execute_batch(sql).is_ok() {
            order.push(name.clone());
        }
    }
    let src_names: HashSet<&String> = src_tables.iter().map(|(n, _)| n).collect();
    order.sort_by_key(|t| (t != "games", t != "game_links"));
    let mut game_ids: HashSet<String> = HashSet::new();
    let mut known: HashSet<String> = HashSet::new();
    for table in &order {
        let mut t = TableReport {
            name: table.clone(),
            ..Default::default()
        };
        t.in_source = src_names.contains(table);
        if !t.in_source {
            report.tables.push(t);
            continue;
        }
        if options.drop_caches && CACHE_TABLES.contains(&table.as_str()) {
            t.dropped = true;
            t.damaged = named.contains(table);
            report.tables.push(t);
            continue;
        }
        let dest_cols = columns(&tx, "main", table)?;
        let src_cols = columns(src, "main", table).unwrap_or_default();
        let shared: Vec<Column> = src_cols
            .into_iter()
            .filter(|c| dest_cols.iter().any(|d| d.name == c.name))
            .collect();
        if shared.is_empty() {
            t.damaged = true;
            report.tables.push(t);
            continue;
        }
        let names: Vec<String> = shared.iter().map(|c| c.name.clone()).collect();
        let read = read_table(src, table, &shared, named.contains(table));
        t.damaged = !read.clean;
        t.unreadable = read.unreadable;
        t.rejected = read.rejected;
        let total = read.rows.len();
        let rows: Vec<Row> = if read.clean {
            read.rows
        } else {
            read.rows
                .into_iter()
                .filter(|r| {
                    let ids = if table == "retro_match" {
                        &known
                    } else {
                        &game_ids
                    };
                    plausible(table, &names, r, ids)
                })
                .collect()
        };
        t.rejected += total - rows.len();
        let (ok, dupes) = insert_rows(&tx, table, &names, &rows)?;
        t.copied = ok;
        t.rejected += dupes;
        if table == "games" {
            game_ids = tx
                .prepare("SELECT id FROM games")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
        if table == "games" || table == "game_links" {
            known = tx
                .prepare("SELECT id FROM games UNION SELECT memberId FROM game_links")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
        report.tables.push(t);
    }
    if let Some(i) = report
        .tables
        .iter()
        .position(|t| t.name == "game_screenshots")
    {
        if let Some(path) = &options.known_good {
            report.tables[i].from_backup =
                merge_screenshots(&tx, path, options.screenshots_dir.as_deref())?;
        }
        if let Some(dir) = &options.screenshots_dir {
            report.tables[i].from_files = screenshots_from_files(&tx, dir)?;
        }
    }
    // A history entry only refers to its session, so it stays when that session could not be saved.
    if report.tables.iter().any(|t| t.name == "game_completions") {
        tx.execute(
            "UPDATE game_completions SET sessionId=NULL WHERE sessionId IS NOT NULL AND sessionId NOT IN (SELECT id FROM play_sessions)",
            [],
        )?;
    }
    let violations: Vec<(String, i64)> = tx
        .prepare("PRAGMA foreign_key_check")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (table, rowid) in violations {
        tx.execute(
            &format!("DELETE FROM {} WHERE rowid=?", quote(&table)),
            [rowid],
        )?;
        if let Some(t) = report.tables.iter_mut().find(|t| t.name == table) {
            t.orphans_removed += 1;
            t.copied = t.copied.saturating_sub(1);
        }
    }
    for (_, sql) in &triggers {
        tx.execute_batch(sql)?;
    }
    let version: i64 = src
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(0);
    if version > crate::db::SCHEMA_VERSION {
        tx.pragma_update(None, "user_version", version)?;
    }
    tx.commit()?;
    dest.pragma_update(None, "foreign_keys", "ON")?;
    report.integrity = integrity_check(&dest);
    dest.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    drop(dest);
    Ok(report)
}

fn merge_screenshots(dest: &Connection, backup: &Path, dir: Option<&Path>) -> Result<usize> {
    let good = open_source(backup, false)?;
    if !integrity_check(&good).is_empty() {
        bail!("the known-good backup {} is damaged too", backup.display());
    }
    let has_table: bool = good.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='game_screenshots'",
        [],
        |r| r.get::<_, i64>(0),
    )? > 0;
    if !has_table {
        return Ok(0);
    }
    let cols = columns(&good, "main", "game_screenshots")?;
    let dest_cols = columns(dest, "main", "game_screenshots")?;
    let shared: Vec<Column> = cols
        .into_iter()
        .filter(|c| dest_cols.iter().any(|d| d.name == c.name))
        .collect();
    let names: Vec<String> = shared.iter().map(|c| c.name.clone()).collect();
    let game_ids: HashSet<String> = dest
        .prepare("SELECT id FROM games")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let (rows, _) = scan(&good, "game_screenshots", &shared);
    let file_at = names.iter().position(|n| n == "file");
    let mut added = 0;
    let mut stmt = dest
        .prepare(&insert_sql("game_screenshots", &names).replace("INSERT", "INSERT OR IGNORE"))?;
    for row in rows.into_iter().filter_map(|(_, r)| r) {
        if !plausible("game_screenshots", &names, &row, &game_ids) {
            continue;
        }
        let gid = names.iter().position(|n| n == "gameId").map(|i| &row[i]);
        if !matches!(gid, Some(Value::Text(g)) if game_ids.contains(g)) {
            continue;
        }
        if let (Some(dir), Some(i)) = (dir, file_at) {
            let Value::Text(rel) = &row[i] else { continue };
            if !dir.join(rel).is_file() {
                continue;
            }
        }
        added += stmt.execute(rusqlite::params_from_iter(row.iter()))?;
    }
    Ok(added)
}

fn screenshots_from_files(dest: &Connection, root: &Path) -> Result<usize> {
    let Ok(dirs) = std::fs::read_dir(root) else {
        return Ok(0);
    };
    let by_dir: HashMap<String, String> = dest
        .prepare("SELECT id FROM games")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|id| (crate::screenshots::dir_for(&id), id))
        .collect();
    let known: HashSet<String> = dest
        .prepare("SELECT file FROM game_screenshots")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut added = 0;
    let mut entries: Vec<(String, String, PathBuf)> = Vec::new();
    for dir in dirs.flatten() {
        let dir_name = dir.file_name().to_string_lossy().into_owned();
        if !dir.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for f in files.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let rel = format!("{dir_name}/{name}");
            if crate::screenshots::valid_relative(&rel).is_some() && !known.contains(&rel) {
                entries.push((dir_name.clone(), name, f.path()));
            }
        }
    }
    entries.sort();
    for (dir_name, name, path) in entries {
        let Some(game_id) = by_dir.get(&dir_name) else {
            continue;
        };
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= crate::screenshots::MAX_SCREENSHOT_BYTES => m,
            _ => continue,
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(picture) = crate::screenshots::prepare(bytes) else {
            continue;
        };
        let hash = name.split('.').next().unwrap_or_default().to_string();
        let added_at = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or_else(crate::types::now_ms);
        added += dest.execute(
            "INSERT OR IGNORE INTO game_screenshots(id,gameId,file,hash,width,height,addedAt,source) VALUES(?,?,?,?,?,?,?,'user')",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                game_id,
                format!("{dir_name}/{name}"),
                hash,
                picture.width,
                picture.height,
                added_at,
            ],
        )?;
    }
    Ok(added)
}

#[derive(Debug, Clone)]
pub struct RepairNotice {
    pub replaced: bool,
    pub damaged_copy: Option<PathBuf>,
    pub damaged_raw: Option<PathBuf>,
    pub repaired: Option<PathBuf>,
    pub findings: Vec<String>,
    pub summary: String,
    pub error: Option<String>,
}

impl RepairNotice {
    pub fn message(&self) -> String {
        // the findings, the summary and the error were written in English when the library was opened
        use crate::messages::{tr, translate, word};
        let mut text = word("GameLobbies found damage in its library database.");
        text.push_str("\n\n");
        if self.replaced {
            text.push_str(&word(
                "It was repaired automatically and the repaired library is now in use.",
            ));
            text.push('\n');
            if !self.summary.is_empty() {
                text.push('\n');
                text.push_str(&word("What changed:"));
                text.push('\n');
                text.push_str(&translate(&self.summary));
                text.push('\n');
            }
        } else {
            text.push_str(&word("It could not be repaired automatically, so the library is used as it is. Some games, covers or screenshots may be missing or fail to save."));
            text.push('\n');
            if !self.findings.is_empty() {
                let found: Vec<String> =
                    self.findings.iter().take(3).map(|f| translate(f)).collect();
                text.push('\n');
                text.push_str(&tr("Found: {1}", &[&found.join("; ")]));
                text.push('\n');
            }
            if let Some(e) = &self.error {
                text.push_str(&tr("\nReason: {1}\n", &[&translate(e)]));
            }
            if let Some(p) = &self.repaired {
                text.push_str(&tr(
                    "\nA repaired copy was saved as {1}.\n",
                    &[&p.display().to_string()],
                ));
            }
        }
        if let Some(p) = &self.damaged_copy {
            text.push_str(&tr(
                "\nA copy of the damaged library was kept as {1}.",
                &[&p.display().to_string()],
            ));
        }
        if let Some(p) = &self.damaged_raw {
            text.push_str(&tr(
                "\nThe damaged files were kept as {1}.",
                &[&p.display().to_string()],
            ));
        }
        text
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

pub fn open_or_repair(
    file: &Path,
    screenshots_dir: Option<&Path>,
) -> Result<(Connection, Option<RepairNotice>)> {
    let conn = Connection::open(file).with_context(|| format!("opening {}", file.display()))?;
    let findings = quick_check(&conn);
    if findings.is_empty() {
        return Ok((conn, None));
    }
    log::error!(
        "The library failed its quick check:\n  {}",
        findings.join("\n  ")
    );
    let stamp = crate::types::now_ms();
    let name = file
        .file_name()
        .ok_or_else(|| anyhow!("the library has no file name"))?
        .to_string_lossy()
        .into_owned();
    let sibling = |suffix: String| file.with_file_name(format!("{name}{suffix}"));
    let mut notice = RepairNotice {
        replaced: false,
        damaged_copy: None,
        damaged_raw: None,
        repaired: None,
        findings,
        summary: String::new(),
        error: None,
    };
    let copy = sibling(format!(".damaged-{stamp}"));
    match backup_to(&conn, &copy) {
        Ok(()) => notice.damaged_copy = Some(copy),
        Err(e) => log::warn!("Could not copy the damaged library: {e:#}"),
    }
    let repaired = sibling(format!(".repaired-{stamp}"));
    let options = RepairOptions {
        screenshots_dir: screenshots_dir.map(Path::to_path_buf),
        ..Default::default()
    };
    let report = match repair_library(file, &repaired, &options) {
        Ok(report) => report,
        Err(e) => {
            notice.error = Some(format!("{e:#}"));
            return Ok((conn, Some(notice)));
        }
    };
    notice.summary = report.summary();
    log::info!("Library repair:\n{}", notice.summary);
    if !report.healthy() {
        notice.error = Some(format!(
            "the repaired copy failed its check ({})",
            report.integrity.join("; ")
        ));
        notice.repaired = Some(repaired);
        return Ok((conn, Some(notice)));
    }
    drop(conn);
    let raw = sibling(format!(".damaged-{stamp}.raw"));
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut failed = None;
    for suffix in ["", "-wal", "-shm"] {
        let from = with_suffix(file, suffix);
        if !from.exists() {
            continue;
        }
        let to = with_suffix(&raw, suffix);
        match std::fs::rename(&from, &to) {
            Ok(()) => moved.push((from, to)),
            Err(e) => {
                failed = Some(format!("{} could not be moved aside: {e}", from.display()));
                break;
            }
        }
    }
    if failed.is_none() {
        if let Err(e) = std::fs::rename(&repaired, file) {
            failed = Some(format!(
                "the repaired library could not be put in place: {e}"
            ));
        }
    }
    if let Some(e) = failed {
        for (from, to) in moved.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
        notice.error = Some(e);
        notice.repaired = Some(repaired);
        let conn = Connection::open(file).with_context(|| format!("opening {}", file.display()))?;
        return Ok((conn, Some(notice)));
    }
    notice.replaced = true;
    notice.damaged_raw = Some(raw);
    let conn = Connection::open(file).with_context(|| format!("opening {}", file.display()))?;
    Ok((conn, Some(notice)))
}

#[cfg(test)]
#[path = "dbrepair.tests.rs"]
mod tests;
