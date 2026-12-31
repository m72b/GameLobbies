// RetroAchievements throttling, account binding and the refreshes that talk to the API.

use super::notices::{self, Candidate};
use super::retro::{self, Api, RetroError, RetroUnlock};
use super::retro_db::{self, LastCheck, Overview};
use super::{
    fresh, lock, Mode, ProblemKind, Provider, FAILURE_RETRY_MS, MANUAL_MIN_GAP_MS, PROGRESS_TTL_MS,
};
use crate::db::Db;
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const RATE_LIMIT_AUTO_MS: i64 = 10 * 60_000;
pub const RATE_LIMIT_MANUAL_MS: i64 = 60_000;
pub const BACKOFF_BASE_MS: i64 = 60_000;
pub const BACKOFF_MAX_MS: i64 = 3_600_000;
pub const EMPTY_SET_TTL_MS: i64 = 24 * 3_600_000;
pub const OVERVIEW_TTL_MS: i64 = 15 * 60_000;
pub const PAGE_KICK_GAP_MS: i64 = 60_000;
pub const OVERVIEW_RETRY_MS: i64 = 60_000;
pub const SEARCH_RETRY_MS: i64 = 60_000;

#[derive(Clone, Default)]
pub struct RetroCredentials {
    pub username: Option<String>,
    pub key: Option<String>,
}

impl std::fmt::Debug for RetroCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RetroCredentials(hidden)")
    }
}

impl RetroCredentials {
    pub fn pair(&self) -> Option<(&str, &str)> {
        Some((self.username.as_deref()?, self.key.as_deref()?))
    }
}

#[derive(Clone, Copy, Debug)]
struct Failure {
    kind: ProblemKind,
    at: i64,
}

#[derive(Default)]
struct Throttle {
    auto_until: Option<i64>,
    manual_until: Option<i64>,
    limited: bool,
    failures: u32,
    backoff_until: Option<i64>,
    rejected: bool,
    unknown_user: bool,
    failed: HashMap<String, Failure>,
    last_manual: HashMap<String, i64>,
    epoch: u64,
}

#[derive(Default)]
pub struct RetroState {
    throttle: Mutex<Throttle>,
    generation: AtomicU64,
    slots: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub stop: AtomicBool,
    pub worker_running: AtomicBool,
    pub worker_dirty: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub overview_running: AtomicBool,
    overview_tried: AtomicI64,
    pub retry_scheduled: AtomicBool,
    pub priority: Mutex<Option<String>>,
    page_kicks: Mutex<HashMap<String, i64>>,
    search_failed: Mutex<HashMap<u32, i64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    Paused,
    Throttled,
}

fn kind_of(error: &RetroError) -> ProblemKind {
    match error {
        RetroError::Rejected => ProblemKind::Rejected,
        RetroError::UnknownUser => ProblemKind::UnknownUser,
        RetroError::RateLimited(_) => ProblemKind::RateLimited,
        RetroError::Network(_) => ProblemKind::Network,
        _ => ProblemKind::Unavailable,
    }
}

impl RetroState {
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn epoch(&self) -> u64 {
        lock(&self.throttle).epoch
    }

    pub async fn lock_scope(&self, scope: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let slot = lock(&self.slots)
            .entry(scope.to_string())
            .or_default()
            .clone();
        slot.lock_owned().await
    }

    pub fn forget_failures(&self) {
        let mut t = lock(&self.throttle);
        t.epoch += 1;
        t.failed.clear();
        t.rejected = false;
        t.unknown_user = false;
        t.failures = 0;
        t.backoff_until = None;
        self.overview_tried.store(0, Ordering::SeqCst);
    }

    pub fn overview_due(&self, now: i64) -> bool {
        let tried = self.overview_tried.load(Ordering::SeqCst);
        if tried > 0 && now >= tried && now - tried < OVERVIEW_RETRY_MS {
            return false;
        }
        if self.admit(Mode::Auto, OVERVIEW_SCOPE, now).is_err() {
            return false;
        }
        self.overview_tried.store(now, Ordering::SeqCst);
        true
    }

    pub fn account_changed(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.forget_failures();
    }

    pub fn matching(&self) -> Option<(usize, usize)> {
        let total = self.total.load(Ordering::SeqCst);
        (self.worker_running.load(Ordering::SeqCst) && total > 0)
            .then(|| (self.done.load(Ordering::SeqCst).min(total), total))
    }

    pub fn stops_all(&self, now: i64) -> bool {
        let t = lock(&self.throttle);
        t.rejected || t.unknown_user || t.auto_until.is_some_and(|until| now < until)
    }

    pub fn forget_manual(&self, scope: &str) {
        lock(&self.throttle).last_manual.remove(scope);
    }

    pub fn page_kick_due(&self, game_id: &str, now: i64) -> bool {
        let mut kicks = lock(&self.page_kicks);
        kicks.retain(|_, at| now >= *at && now - *at < PAGE_KICK_GAP_MS);
        if kicks.contains_key(game_id) {
            return false;
        }
        kicks.insert(game_id.to_string(), now);
        true
    }

    pub fn search_list_due(&self, console_id: u32, now: i64) -> bool {
        !lock(&self.search_failed)
            .get(&console_id)
            .is_some_and(|at| now >= *at && now - at < SEARCH_RETRY_MS)
    }

    pub fn search_list_failed(&self, console_id: u32, now: i64) {
        lock(&self.search_failed).insert(console_id, now);
    }

    pub fn admit(&self, mode: Mode, scope: &str, now: i64) -> std::result::Result<(), Blocked> {
        let mut t = lock(&self.throttle);
        if mode == Mode::Manual {
            if t.manual_until.is_some_and(|until| now < until) {
                return Err(Blocked::Paused);
            }
            if t.last_manual
                .get(scope)
                .is_some_and(|at| now >= *at && now - at < MANUAL_MIN_GAP_MS)
            {
                return Err(Blocked::Throttled);
            }
            t.last_manual.insert(scope.to_string(), now);
            return Ok(());
        }
        if t.rejected
            || t.unknown_user
            || t.auto_until.is_some_and(|until| now < until)
            || t.backoff_until.is_some_and(|until| now < until)
        {
            return Err(Blocked::Paused);
        }
        if t.failed
            .get(scope)
            .is_some_and(|f| now >= f.at && now - f.at < FAILURE_RETRY_MS)
        {
            return Err(Blocked::Paused);
        }
        Ok(())
    }

    pub fn record_error(&self, epoch: u64, scope: &str, error: &RetroError, mode: Mode, now: i64) {
        let mut t = lock(&self.throttle);
        if let RetroError::RateLimited(retry) = error {
            let after = retry.map(|s| s.min(retro::MAX_RETRY_AFTER_S) as i64 * 1000);
            t.auto_until = Some(now + after.unwrap_or(RATE_LIMIT_AUTO_MS));
            t.manual_until = Some(now + after.unwrap_or(RATE_LIMIT_MANUAL_MS));
            t.limited = true;
            return;
        }
        if t.epoch != epoch {
            return;
        }
        match error {
            RetroError::Rejected => t.rejected = true,
            RetroError::UnknownUser => t.unknown_user = true,
            other => {
                if other.is_transient() && mode != Mode::Manual {
                    t.failures = t.failures.saturating_add(1);
                    let shift = (t.failures - 1).min(10);
                    let wait = (BACKOFF_BASE_MS << shift).min(BACKOFF_MAX_MS);
                    t.backoff_until = Some(now + wait);
                }
                t.failed.insert(
                    scope.to_string(),
                    Failure {
                        kind: kind_of(other),
                        at: now,
                    },
                );
            }
        }
    }

    pub fn record_degraded(&self, epoch: u64, scope: &str, now: i64) {
        let mut t = lock(&self.throttle);
        if t.epoch == epoch {
            t.failed.insert(
                scope.to_string(),
                Failure {
                    kind: ProblemKind::Unavailable,
                    at: now,
                },
            );
        }
    }

    pub fn record_success(&self, epoch: u64, scope: &str) {
        let mut t = lock(&self.throttle);
        if t.epoch != epoch {
            return;
        }
        t.failed.remove(scope);
        t.rejected = false;
        t.unknown_user = false;
        t.failures = 0;
        t.backoff_until = None;
        t.limited = false;
    }

    pub fn problem(&self, scope: &str, now: i64) -> Option<ProblemKind> {
        let t = lock(&self.throttle);
        if t.rejected {
            return Some(ProblemKind::Rejected);
        }
        if t.unknown_user {
            return Some(ProblemKind::UnknownUser);
        }
        if t.limited && t.auto_until.is_some_and(|until| now < until) {
            return Some(ProblemKind::RateLimited);
        }
        t.failed.get(scope).map(|f| f.kind)
    }
}

pub fn game_scope(retro_id: u32) -> String {
    format!("game:{retro_id}")
}

pub const OVERVIEW_SCOPE: &str = "overview";
pub const ACCOUNT_SCOPE: &str = "account";

pub fn list_scope(console_id: u32) -> String {
    format!("list:{console_id}")
}

pub struct RetroCtx<'a> {
    pub db: &'a Db,
    pub state: &'a RetroState,
    pub api: &'a Api,
    pub clock: &'a (dyn Fn() -> i64 + Send + Sync),
    pub creds: &'a (dyn Fn() -> RetroCredentials + Send + Sync),
}

#[derive(Debug, Default, PartialEq)]
pub struct Refreshed {
    pub asked: bool,
    pub changed: bool,
    pub notices: Vec<Candidate>,
    pub title: Option<String>,
    pub account: Option<String>,
}

pub fn usable(conn: &rusqlite::Connection, creds: &RetroCredentials) -> Result<bool> {
    Ok(creds.pair().is_some() && retro_db::enabled(conn)?)
}

fn new_candidates(
    prev: Option<&Vec<RetroUnlock>>,
    next: &[RetroUnlock],
    definitions: &[retro::RetroDefinition],
) -> Vec<Candidate> {
    let Some(prev) = prev else {
        return Vec::new();
    };
    let before: HashMap<&str, &RetroUnlock> = prev.iter().map(|u| (u.id.as_str(), u)).collect();
    let defs: HashMap<&str, &retro::RetroDefinition> =
        definitions.iter().map(|d| (d.id.as_str(), d)).collect();
    let mut out = Vec::new();
    for unlock in next {
        let hardcore_new =
            unlock.hardcore && !before.get(unlock.id.as_str()).is_some_and(|b| b.hardcore);
        let new = !before.contains_key(unlock.id.as_str());
        if !new && !hardcore_new {
            continue;
        }
        let Some(def) = defs.get(unlock.id.as_str()) else {
            continue;
        };
        out.push(Candidate {
            id: unlock.id.clone(),
            name: def.name.clone(),
            icon: def
                .badge
                .as_deref()
                .and_then(|b| retro::badge_url(b, false)),
            points: Some(def.points),
            hardcore: unlock.hardcore,
            at: if unlock.hardcore {
                unlock.hardcore_at.or(unlock.at)
            } else {
                unlock.at
            },
        });
    }
    out
}

pub async fn refresh_game(ctx: &RetroCtx<'_>, retro_id: u32, mode: Mode) -> Result<Refreshed> {
    let scope = game_scope(retro_id);
    let _slot = ctx.state.lock_scope(&scope).await;
    let epoch = ctx.state.epoch();
    let generation = ctx.state.generation();
    let creds = (ctx.creds)();
    let now = (ctx.clock)();
    let (cache, account) = {
        let conn = ctx.db.lock();
        if !usable(&conn, &creds)? {
            return Ok(Refreshed::default());
        }
        (
            retro_db::load_cache(&conn, retro_id)?,
            retro_db::account(&conn)?,
        )
    };
    let Some((user, key)) = creds.pair() else {
        return Ok(Refreshed::default());
    };
    let Some(account) = account else {
        return Ok(Refreshed::default());
    };
    let prev = cache.progress_for(Some(&account));
    if mode == Mode::Auto {
        let empty_set = cache.definitions.as_ref().is_some_and(Vec::is_empty);
        let ttl = if empty_set {
            EMPTY_SET_TTL_MS
        } else {
            PROGRESS_TTL_MS
        };
        let checked_at = if empty_set {
            cache.definitions_at
        } else {
            cache.progress_at
        };
        if (prev.is_some() || empty_set) && fresh(checked_at, ttl, now) {
            return Ok(Refreshed::default());
        }
    }
    if ctx.state.admit(mode, &scope, now).is_err() {
        return Ok(Refreshed::default());
    }
    let answer = ctx.api.game(user, key, retro_id, now).await;
    let now = (ctx.clock)();
    let progress = match answer {
        Ok(p) => p,
        Err(e) => {
            ctx.state.record_error(epoch, &scope, &e, mode, now);
            return Ok(Refreshed {
                asked: true,
                ..Default::default()
            });
        }
    };
    let had_set = cache.definitions.as_ref().is_some_and(|d| !d.is_empty());
    if progress.meta.id != retro_id || (progress.definitions.is_empty() && had_set) {
        ctx.state.record_degraded(epoch, &scope, now);
        return Ok(Refreshed {
            asked: true,
            ..Default::default()
        });
    }
    let unlocks = progress.unlocks.clone();
    let degraded_progress = progress.unlocks.is_none() && prev.is_some();
    let mut notices = Vec::new();
    let mut bound = None;
    {
        let conn = ctx.db.lock();
        let same_account = retro_db::account(&conn)?.as_deref() == Some(account.as_str())
            && ctx.state.generation() == generation;
        let bind = unlocks
            .as_deref()
            .filter(|_| same_account)
            .map(|u| (account.as_str(), u));
        retro_db::store_game(&conn, &progress, bind, now)?;
        if let Some((a, u)) = bind {
            notices = new_candidates(prev, u, &progress.definitions);
            bound = Some(a.to_string());
        }
    }
    if degraded_progress {
        ctx.state.record_degraded(epoch, &scope, now);
    } else {
        ctx.state.record_success(epoch, &scope);
    }
    Ok(Refreshed {
        asked: true,
        changed: true,
        notices,
        title: Some(progress.meta.title.clone()),
        account: bound,
    })
}

pub fn announce_retro(
    conn: &rusqlite::Connection,
    account: &str,
    retro_id: u32,
    game_id: Option<&str>,
    title: &str,
    candidates: Vec<Candidate>,
    now: i64,
) -> Result<Vec<notices::UnlockNotice>> {
    notices::announce(
        conn,
        Provider::RetroAchievements,
        account,
        &retro_id.to_string(),
        game_id,
        title,
        candidates,
        now,
    )
}

pub fn overview_stale(conn: &rusqlite::Connection, now: i64) -> Result<bool> {
    let Some(account) = retro_db::account(conn)? else {
        return Ok(false);
    };
    Ok(!retro_db::load_overview(conn, &account)?
        .is_some_and(|o| fresh(o.fetched_at, OVERVIEW_TTL_MS, now)))
}

pub async fn refresh_overview(ctx: &RetroCtx<'_>, mode: Mode) -> Result<bool> {
    let _slot = ctx.state.lock_scope(OVERVIEW_SCOPE).await;
    let epoch = ctx.state.epoch();
    let generation = ctx.state.generation();
    let creds = (ctx.creds)();
    let now = (ctx.clock)();
    let account = {
        let conn = ctx.db.lock();
        if !usable(&conn, &creds)? {
            return Ok(false);
        }
        let Some(account) = retro_db::account(&conn)? else {
            return Ok(false);
        };
        if mode != Mode::Manual
            && retro_db::load_overview(&conn, &account)?
                .is_some_and(|o| fresh(o.fetched_at, OVERVIEW_TTL_MS, now))
        {
            return Ok(false);
        }
        account
    };
    let Some((user, key)) = creds.pair() else {
        return Ok(false);
    };
    if ctx.state.admit(mode, OVERVIEW_SCOPE, now).is_err() {
        return Ok(false);
    }
    let games = match ctx.api.completion(user, key, now).await {
        Ok(g) => g,
        Err(e) => {
            ctx.state
                .record_error(epoch, OVERVIEW_SCOPE, &e, mode, (ctx.clock)());
            return Ok(false);
        }
    };
    let recent = match ctx.api.recent(user, key, (ctx.clock)()).await {
        Ok(r) => r,
        Err(e) => {
            ctx.state
                .record_error(epoch, OVERVIEW_SCOPE, &e, mode, (ctx.clock)());
            if matches!(
                e,
                RetroError::Rejected | RetroError::UnknownUser | RetroError::RateLimited(_)
            ) {
                return Ok(false);
            }
            Vec::new()
        }
    };
    let stored_at = (ctx.clock)();
    let conn = ctx.db.lock();
    if ctx.state.generation() != generation
        || retro_db::account(&conn)?.as_deref() != Some(account.as_str())
    {
        return Ok(false);
    }
    retro_db::store_overview(
        &conn,
        &account,
        &Overview {
            games,
            recent,
            fetched_at: 0,
        },
        stored_at,
    )?;
    ctx.state.record_success(epoch, OVERVIEW_SCOPE);
    Ok(true)
}

pub async fn test_connection(ctx: &RetroCtx<'_>, after_save: bool) -> Result<LastCheck> {
    if after_save {
        ctx.state.forget_manual(ACCOUNT_SCOPE);
    }
    let epoch = ctx.state.epoch();
    let creds = (ctx.creds)();
    let now = (ctx.clock)();
    let Some((user, key)) = creds.pair() else {
        return Ok(LastCheck {
            ok: false,
            message: "Enter your RetroAchievements username and Web API key.".into(),
            checked_at: now,
        });
    };
    if ctx.state.admit(Mode::Manual, ACCOUNT_SCOPE, now).is_err() {
        return Ok(LastCheck {
            ok: false,
            message: RetroError::RateLimited(None).message(),
            checked_at: now,
        });
    }
    let result = ctx.api.profile(user, key).await;
    let now = (ctx.clock)();
    let last = match result {
        Ok(_) => {
            ctx.state.record_success(epoch, ACCOUNT_SCOPE);
            LastCheck {
                ok: true,
                message: "Connected to RetroAchievements.".into(),
                checked_at: now,
            }
        }
        Err(e) => {
            ctx.state
                .record_error(epoch, ACCOUNT_SCOPE, &e, Mode::Manual, now);
            LastCheck {
                ok: false,
                message: e.message(),
                checked_at: now,
            }
        }
    };
    retro_db::set_last_check(&ctx.db.lock(), Some(&last))?;
    Ok(last)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MatchingProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetroStatus {
    pub key_set: bool,
    pub username: Option<String>,
    pub enabled: bool,
    pub last: Option<LastCheck>,
    pub matching: Option<MatchingProgress>,
}

pub fn status(
    conn: &rusqlite::Connection,
    state: &RetroState,
    key_set: bool,
    username: Option<String>,
) -> Result<RetroStatus> {
    Ok(RetroStatus {
        key_set,
        username,
        enabled: retro_db::enabled(conn)?,
        last: retro_db::last_check(conn)?,
        matching: state
            .matching()
            .map(|(done, total)| MatchingProgress { done, total }),
    })
}

#[cfg(test)]
#[path = "retro_sync.tests.rs"]
pub(crate) mod tests;
