// Finds the RetroAchievements game of each ROM by its hash, never by its title.

use super::retro::RetroError;
use super::retro_db::{self, FileStamp, HashOutcome, MatchBy, MatchRow, MatchStatus};
use super::retro_sync::{self, RetroCtx};
use super::Mode;
use crate::db;
use crate::romhash::{RomHash, Unhashable};
use crate::types::{Game, GameRoute};
use anyhow::{bail, Result};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const LIST_TTL_MS: i64 = 7 * 24 * 3_600_000;
pub const LIST_RECHECK_MS: i64 = 24 * 3_600_000;
pub const FILE_PAUSE: Duration = Duration::from_millis(250);
const BUSY_PAUSE: Duration = Duration::from_secs(5);
const PROGRESS_EVERY: Duration = Duration::from_secs(1);
pub const MAX_SEARCH: usize = 50;

pub type Identify = dyn Fn(&Path, &str, &dyn Fn() -> bool) -> std::result::Result<Vec<RomHash>, Unhashable>
    + Send
    + Sync;

pub type Cancelled = dyn Fn() -> bool + Send + Sync;

pub fn rom_route(game: &Game) -> Option<&GameRoute> {
    let usable = |r: &&GameRoute| !r.launch_target.trim().is_empty();
    let rom = |r: &&GameRoute| r.source_id == crate::local::ROM_SOURCE;
    let launcher = |r: &&GameRoute| {
        crate::launchers::is_launcher_route(r)
            && r.system.as_deref().is_some_and(|s| s != crate::catalog::PC)
    };
    game.routes
        .iter()
        .filter(usable)
        .filter(|r| rom(r) || launcher(r))
        .min_by_key(|r| (r.installed != Some(true), !rom(r)))
}

pub fn system_of(game: &Game) -> Option<String> {
    rom_route(game).and_then(|r| r.system.clone())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub game_id: String,
    pub path: String,
    pub path_key: String,
    pub system: String,
    pub launcher: bool,
    pub previous: Option<MatchRow>,
}

pub fn job_for(conn: &rusqlite::Connection, game: &Game) -> Result<Option<Job>> {
    let Some(route) = rom_route(game) else {
        return Ok(None);
    };
    let previous = retro_db::load_match(conn, &game.id)?;
    if previous.as_ref().is_some_and(MatchRow::by_user) {
        return Ok(None);
    }
    let Some(path_key) = crate::localscan::path_key(&route.launch_target) else {
        return Ok(None);
    };
    Ok(Some(Job {
        game_id: game.id.clone(),
        path: route.launch_target.clone(),
        path_key,
        system: route.system.clone().unwrap_or_default(),
        launcher: route.source_id != crate::local::ROM_SOURCE,
        previous,
    }))
}

pub fn jobs(conn: &rusqlite::Connection) -> Result<Vec<Job>> {
    let mut out = Vec::new();
    for game in db::all_games(conn)? {
        if let Some(job) = job_for(conn, &game)? {
            out.push(job);
        }
    }
    Ok(out)
}

fn library_paths(conn: &rusqlite::Connection) -> Result<HashSet<String>> {
    Ok(db::all_games(conn)?
        .iter()
        .filter_map(rom_route)
        .filter_map(|r| crate::localscan::path_key(&r.launch_target))
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    File(FileStamp),
    Missing,
    NotFile,
}

pub fn stamp_of(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64);
    Some(FileStamp {
        size: meta.len().min(i64::MAX as u64) as i64,
        modified,
    })
}

pub fn file_state(job: &Job) -> FileState {
    let path = Path::new(&job.path);
    match stamp_of(path) {
        Some(stamp) => FileState::File(stamp),
        None if job.launcher || path.exists() => FileState::NotFile,
        None => FileState::Missing,
    }
}

pub fn rom_key(job: &Job, state: FileState) -> String {
    match state {
        FileState::File(stamp) => format!(
            "{}|{}|{}|{}",
            job.path_key, stamp.size, stamp.modified, job.system
        ),
        FileState::Missing => format!("{}|missing|{}", job.path_key, job.system),
        FileState::NotFile => format!("{}|notfile|{}", job.path_key, job.system),
    }
}

pub fn reason_for(u: Unhashable) -> &'static str {
    match u {
        Unhashable::System => "RetroAchievements can't identify games of this system automatically. Choose the game manually.",
        Unhashable::Format => "This file format can't be identified automatically. Choose the game manually.",
        Unhashable::TooLarge => "This file is too large to identify automatically. Choose the game manually.",
        Unhashable::Unreadable => "The ROM file could not be read. Check that it is still there, or choose the game manually.",
        Unhashable::Damaged => "The ROM file looks damaged, so it could not be identified. Choose the game manually.",
        Unhashable::Cancelled => "Identifying the ROM was stopped.",
    }
}

pub const UNKNOWN_HASH: &str = "This ROM is not in the RetroAchievements database. It may be a different version; choose the game manually.";
pub const NOT_FOUND: &str =
    "The ROM file was not found. Check that it is still there, or choose the game manually.";
pub const NOT_A_FILE: &str =
    "This launch entry does not point to a ROM file, so it can't be identified. Choose the game manually.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassEvent<'a> {
    Started(usize),
    Progress(usize, usize),
    Decided(&'a str),
    Finished,
}

pub struct MatchCtx<'a> {
    pub retro: RetroCtx<'a>,
    pub identify: Arc<Identify>,
    pub busy: &'a (dyn Fn() -> bool + Send + Sync),
    pub cancelled: Arc<Cancelled>,
    pub pause: Duration,
    pub events: &'a (dyn Fn(PassEvent<'_>) + Send + Sync),
    pub first: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pass {
    pub hashed: usize,
    pub decided: usize,
    pub stopped: bool,
    pub skipped: usize,
    pub changed: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFailure {
    Stop,
    Skip,
}

pub async fn ensure_list(
    ctx: &RetroCtx<'_>,
    console_id: u32,
    recheck: bool,
    mode: Mode,
) -> std::result::Result<bool, ListFailure> {
    let scope = retro_sync::list_scope(console_id);
    let _slot = ctx.state.lock_scope(&scope).await;
    let creds = (ctx.creds)();
    let now = (ctx.clock)();
    let (fetched, usable) = {
        let conn = ctx.db.lock();
        let fetched =
            retro_db::list_fetched_at(&conn, console_id).map_err(|_| ListFailure::Skip)?;
        let usable = retro_sync::usable(&conn, &creds).map_err(|_| ListFailure::Skip)?;
        (fetched, usable)
    };
    let age_ok = |ttl: i64| fetched.is_some_and(|at| super::fresh(at, ttl, now));
    if age_ok(LIST_TTL_MS) && (!recheck || age_ok(LIST_RECHECK_MS)) {
        return Ok(false);
    }
    let Some((_, key)) = creds.pair().filter(|_| usable) else {
        return Err(ListFailure::Stop);
    };
    if ctx.state.admit(mode, &scope, now).is_err() {
        return Err(if ctx.state.stops_all(now) {
            ListFailure::Stop
        } else {
            ListFailure::Skip
        });
    }
    let epoch = ctx.state.epoch();
    let answer = ctx.api.game_list(key, console_id).await;
    let now = (ctx.clock)();
    match answer {
        Ok(games) => {
            if games.is_empty() && fetched.is_some() {
                ctx.state.record_degraded(epoch, &scope, now);
                return Err(ListFailure::Skip);
            }
            retro_db::store_list(&ctx.db.lock(), console_id, &games, now)
                .map_err(|_| ListFailure::Skip)?;
            ctx.state.record_success(epoch, &scope);
            Ok(true)
        }
        Err(e) => {
            ctx.state.record_error(epoch, &scope, &e, mode, now);
            Err(match e {
                RetroError::RateLimited(_) | RetroError::Rejected | RetroError::UnknownUser => {
                    ListFailure::Stop
                }
                _ => ListFailure::Skip,
            })
        }
    }
}

fn lookup(conn: &rusqlite::Connection, hashes: &[RomHash]) -> Result<BTreeSet<u32>> {
    let mut ids = BTreeSet::new();
    for h in hashes {
        ids.extend(retro_db::games_for_hash(conn, h.console_id, &h.md5)?);
    }
    Ok(ids)
}

fn consoles(hashes: &[RomHash]) -> BTreeSet<u32> {
    hashes.iter().map(|h| h.console_id).collect()
}

async fn hash_file(ctx: &MatchCtx<'_>, job: &Job, stamp: FileStamp) -> Result<(HashOutcome, bool)> {
    let cached = retro_db::cached_hash(&ctx.retro.db.lock(), &job.path_key, stamp, &job.system)?;
    if let Some(cached) = cached {
        return Ok((cached, false));
    }
    let path = std::path::PathBuf::from(&job.path);
    let system = job.system.clone();
    let identify = ctx.identify.clone();
    let cancelled = ctx.cancelled.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        crate::platform::lower_thread_priority();
        let result = identify(&path, &system, &|| cancelled());
        crate::platform::restore_thread_priority();
        result
    })
    .await
    .unwrap_or(Err(Unhashable::Unreadable));
    let now = (ctx.retro.clock)();
    retro_db::store_hash(
        &ctx.retro.db.lock(),
        &job.path_key,
        stamp,
        &job.system,
        &outcome,
        now,
    )?;
    Ok((outcome, true))
}

fn row(
    status: MatchStatus,
    by: Option<MatchBy>,
    id: Option<u32>,
    candidates: Vec<u32>,
    reason: Option<&str>,
    key: &str,
    now: i64,
) -> MatchRow {
    MatchRow {
        status,
        by,
        retro_id: id,
        candidates,
        reason: reason.map(str::to_string),
        rom_key: Some(key.to_string()),
        updated_at: now,
    }
}

enum Undecided {
    Stop,
    Skip(BTreeSet<u32>),
}

async fn decide(
    ctx: &MatchCtx<'_>,
    key: &str,
    hashes: &[RomHash],
) -> std::result::Result<MatchRow, Undecided> {
    let now = (ctx.retro.clock)();
    if hashes.is_empty() {
        return Ok(row(
            MatchStatus::Unsupported,
            None,
            None,
            Vec::new(),
            Some(reason_for(Unhashable::Format)),
            key,
            now,
        ));
    }
    let mut fetched_now = BTreeSet::new();
    let mut failed = BTreeSet::new();
    for console in consoles(hashes) {
        match ensure_list(&ctx.retro, console, false, Mode::Auto).await {
            Ok(true) => {
                fetched_now.insert(console);
            }
            Ok(false) => {}
            Err(ListFailure::Stop) => return Err(Undecided::Stop),
            Err(ListFailure::Skip) => {
                failed.insert(console);
            }
        }
    }
    if !failed.is_empty() {
        return Err(Undecided::Skip(failed));
    }
    let lookup_now =
        || lookup(&ctx.retro.db.lock(), hashes).map_err(|_| Undecided::Skip(consoles(hashes)));
    let mut ids = lookup_now()?;
    if ids.is_empty() {
        for console in consoles(hashes).difference(&fetched_now) {
            match ensure_list(&ctx.retro, *console, true, Mode::Auto).await {
                Ok(_) => {}
                Err(ListFailure::Stop) => return Err(Undecided::Stop),
                Err(ListFailure::Skip) => {
                    failed.insert(*console);
                }
            }
        }
        if !failed.is_empty() {
            return Err(Undecided::Skip(failed));
        }
        ids = lookup_now()?;
    }
    let now = (ctx.retro.clock)();
    Ok(match ids.len() {
        0 => row(
            MatchStatus::Unmatched,
            None,
            None,
            Vec::new(),
            Some(UNKNOWN_HASH),
            key,
            now,
        ),
        1 => row(
            MatchStatus::Matched,
            Some(MatchBy::Hash),
            ids.first().copied(),
            Vec::new(),
            None,
            key,
            now,
        ),
        _ => row(
            MatchStatus::Ambiguous,
            None,
            None,
            ids.into_iter().take(retro_db::MAX_CANDIDATES).collect(),
            None,
            key,
            now,
        ),
    })
}

pub fn needs_work(conn: &rusqlite::Connection, job: &Job, state: FileState) -> Result<bool> {
    let key = rom_key(job, state);
    let Some(prev) = &job.previous else {
        return Ok(true);
    };
    if prev.rom_key.as_deref() != Some(key.as_str())
        || prev.reason.as_deref() == Some(reason_for(Unhashable::Unreadable))
    {
        return Ok(true);
    }
    if prev.status != MatchStatus::Unmatched || prev.reason.as_deref() != Some(UNKNOWN_HASH) {
        return Ok(false);
    }
    for console in crate::romhash::console_ids(&job.system) {
        if retro_db::list_fetched_at(conn, *console)?.is_some_and(|at| at > prev.updated_at) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn game_needs_work(db: &crate::db::Db, game_id: &str) -> Result<bool> {
    let job = {
        let conn = db.lock();
        let Some(game) = db::get_game(&conn, game_id)? else {
            return Ok(false);
        };
        job_for(&conn, &game)?
    };
    let Some(job) = job else {
        return Ok(false);
    };
    let state = file_state(&job);
    needs_work(&db.lock(), &job, state)
}

struct Progress<'a> {
    events: &'a (dyn Fn(PassEvent<'_>) + Send + Sync),
    last: Option<Instant>,
}

impl Progress<'_> {
    fn tick(&mut self, state: &retro_sync::RetroState) {
        let done = state.done.fetch_add(1, Ordering::SeqCst) + 1;
        let total = state.total.load(Ordering::SeqCst);
        if self.last.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
            self.last = Some(Instant::now());
            (self.events)(PassEvent::Progress(done.min(total), total));
        }
    }
}

pub async fn run_pass(ctx: &MatchCtx<'_>) -> Result<Pass> {
    let mut pass = Pass::default();
    let creds = (ctx.retro.creds)();
    let (mut jobs, library) = {
        let conn = ctx.retro.db.lock();
        if !retro_sync::usable(&conn, &creds)? {
            return Ok(pass);
        }
        (jobs(&conn)?, library_paths(&conn)?)
    };
    if let Some(first) = &ctx.first {
        jobs.sort_by_key(|j| j.game_id != *first);
    }
    let states = {
        let list = jobs.clone();
        tokio::task::spawn_blocking(move || list.iter().map(file_state).collect::<Vec<_>>())
            .await
            .unwrap_or_default()
    };
    let work: Vec<(Job, FileState)> = {
        let conn = ctx.retro.db.lock();
        let mut out = Vec::new();
        for (job, state) in jobs.into_iter().zip(states) {
            if needs_work(&conn, &job, state)? {
                out.push((job, state));
            }
        }
        out
    };
    let state = ctx.retro.state;
    state.total.store(work.len(), Ordering::SeqCst);
    state.done.store(0, Ordering::SeqCst);
    (ctx.events)(PassEvent::Started(work.len()));
    let mut progress = Progress {
        events: ctx.events,
        last: Some(Instant::now()),
    };
    let mut skipped: BTreeSet<u32> = BTreeSet::new();
    for (job, file) in work {
        while (ctx.busy)() && !(ctx.cancelled)() {
            tokio::time::sleep(BUSY_PAUSE).await;
        }
        if (ctx.cancelled)() {
            pass.stopped = true;
            break;
        }
        let key = rom_key(&job, file);
        let now = (ctx.retro.clock)();
        let mut hashed = false;
        let decided = match file {
            FileState::Missing => row(
                MatchStatus::Unmatched,
                None,
                None,
                Vec::new(),
                Some(NOT_FOUND),
                &key,
                now,
            ),
            FileState::NotFile => row(
                MatchStatus::Unsupported,
                None,
                None,
                Vec::new(),
                Some(NOT_A_FILE),
                &key,
                now,
            ),
            FileState::File(stamp) => {
                let (outcome, fresh_hash) = hash_file(ctx, &job, stamp).await?;
                hashed = fresh_hash;
                if fresh_hash {
                    pass.hashed += 1;
                }
                match outcome {
                    Err(Unhashable::Cancelled) => {
                        pass.stopped = true;
                        break;
                    }
                    Err(reason) => {
                        let status = match reason {
                            Unhashable::System | Unhashable::Format | Unhashable::TooLarge => {
                                MatchStatus::Unsupported
                            }
                            _ => MatchStatus::Unmatched,
                        };
                        row(
                            status,
                            None,
                            None,
                            Vec::new(),
                            Some(reason_for(reason)),
                            &key,
                            (ctx.retro.clock)(),
                        )
                    }
                    Ok(hashes) if consoles(&hashes).iter().any(|c| skipped.contains(c)) => {
                        pass.skipped += 1;
                        progress.tick(state);
                        continue;
                    }
                    Ok(hashes) => match decide(ctx, &key, &hashes).await {
                        Ok(r) => r,
                        Err(Undecided::Stop) => {
                            pass.stopped = true;
                            break;
                        }
                        Err(Undecided::Skip(failed)) => {
                            skipped.extend(failed);
                            pass.skipped += 1;
                            progress.tick(state);
                            continue;
                        }
                    },
                }
            }
        };
        let saved = retro_db::save_auto_match(&ctx.retro.db.lock(), &job.game_id, &decided)?;
        if saved {
            pass.decided += 1;
            pass.changed.push(job.game_id.clone());
            (ctx.events)(PassEvent::Decided(&job.game_id));
        }
        progress.tick(state);
        if hashed && !ctx.pause.is_zero() {
            tokio::time::sleep(ctx.pause).await;
        }
    }
    if !pass.stopped && skipped.is_empty() {
        retro_db::prune_hashes(&ctx.retro.db.lock(), &library)?;
    }
    (ctx.events)(PassEvent::Finished);
    Ok(pass)
}

pub fn consoles_for(game: &Game) -> Option<Vec<u32>> {
    let system = system_of(game)?;
    let ids = crate::romhash::console_ids(&system);
    (!ids.is_empty()).then(|| ids.to_vec())
}

pub const LISTS_UNAVAILABLE: &str =
    "RetroAchievements could not send its game list for this system right now. Try again in a minute.";

pub async fn search(
    ctx: &RetroCtx<'_>,
    game_id: &str,
    query: &str,
) -> Result<Vec<retro_db::RetroGame>> {
    let query = crate::validation::plain_text(query);
    let query: String = query.chars().take(200).collect();
    let consoles = {
        let conn = ctx.db.lock();
        let game =
            db::get_game(&conn, game_id)?.ok_or_else(|| anyhow::anyhow!("Game not found."))?;
        consoles_for(&game)
    };
    if let Some(list) = &consoles {
        for console in list {
            let now = (ctx.clock)();
            if !ctx.state.search_list_due(*console, now) {
                continue;
            }
            if ensure_list(ctx, *console, false, Mode::Manual)
                .await
                .is_err()
            {
                ctx.state.search_list_failed(*console, (ctx.clock)());
            }
        }
        let conn = ctx.db.lock();
        let mut any = false;
        for console in list {
            any |= retro_db::list_fetched_at(&conn, *console)?.is_some();
        }
        if !any {
            bail!("{LISTS_UNAVAILABLE}");
        }
    }
    retro_db::search(&ctx.db.lock(), consoles.as_deref(), &query, MAX_SEARCH)
}

#[cfg(test)]
#[path = "matching.tests.rs"]
mod tests;
