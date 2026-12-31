//! Backloggd logging: finished play sessions are added to the user's own Backloggd journal, at
//! the user's request, on their own account. Backloggd has no public API, so GameLobbies drives
//! the site's own log editor in a window the user signed in to ([`driver`]).
//!
//! - **What is sent** ([`plan`], [`store`]): finished sessions that started after the account
//!   was connected, per game and local day of the session's start; whole minutes of the day's
//!   total, minus what was sent for that day before. Never below a minute, never taken back,
//!   never for hidden games, games excluded from tracking or from Backloggd. Work is found by
//!   querying the sessions, so sessions credited later or recovered after a crash are included.
//!   A game is looked at only 90 s after its last session ended, and not while it runs.
//! - **Exactly once** ([`job`]): before Save is clicked, the day's time from before and the new
//!   total are stored. An attempt with an unknown outcome is settled by reading the day again:
//!   the new total means done, the old one means send again, anything else asks the user.
//! - **Gently**: one job at a time, at least 30 s apart, longer after failures; failed days are
//!   tried again a few times with growing pauses, then wait for the user. A page that is not
//!   Backloggd's own (a check, a block) stops everything until the user deals with it in the
//!   window (`needsYou`); nothing is ever solved, clicked or skipped on such a page.
//! - **Privacy**: the password is typed by the user into Backloggd's page only. GameLobbies never
//!   reads the login page's fields and never logs page text, cookies, the user name or notes.

mod driver;
mod job;
mod localtime;
pub mod plan;
mod script;
mod store;

#[cfg(test)]
mod tests;

use crate::state::AppState;
use crate::types::now_ms;
use crate::windows::MAIN;
use plan::{EntryState, NeedReason, RetryAction};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

type CmdResult<T> = Result<T, String>;

pub use store::migrate;

/// Most entries in a status.
const MAX_ENTRIES: i64 = 50;
/// How often the planner looks for work when nothing wakes it.
const TICK: Duration = Duration::from_secs(30);
/// A sign-in not finished after this long is cancelled.
const SIGN_IN_TIMEOUT_MS: i64 = 15 * 60_000;
/// Shown when another Backloggd account than the last one signed in.
const ACCOUNT_CHANGED: &str = "You are now connected to another Backloggd account. Days of the previous account that were not confirmed were not sent.";
/// A hidden page waiting for the user is closed after this long.
const NEEDS_YOU_HIDDEN_MS: i64 = 10 * 60_000;
/// The longest one job may take.
const JOB_TIMEOUT: Duration = Duration::from_secs(5 * 60);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Disconnected,
    Connecting,
    Connected,
    NeedsYou(NeedReason),
}

#[derive(Debug)]
struct Inner {
    phase: Phase,
    message: Option<String>,
    busy: bool,
    /// Failed jobs in a row (the pause before the next one grows).
    failures: u32,
    last_job_end: i64,
    /// Pages the window finished loading.
    loads: u64,
    window_seq: u64,
    /// `about:blank` is allowed only before the window's first page.
    blank_ok: bool,
    /// The generation of the running sign-in watcher.
    watching: Option<u64>,
    sign_in_started: i64,
    /// The entries of the job running now (all shown as being sent).
    batch: HashSet<i64>,
}

/// Memory-only state of the Backloggd connection and its one job.
pub struct BackloggdState {
    inner: Mutex<Inner>,
    /// Moves on with every cancel: a job or a watcher of an older generation stops.
    generation: AtomicU64,
    job: tokio::sync::Mutex<()>,
    wake: Notify,
    started: AtomicBool,
}

impl Default for BackloggdState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                phase: Phase::Disconnected,
                message: None,
                busy: false,
                failures: 0,
                last_job_end: 0,
                loads: 0,
                window_seq: 0,
                blank_ok: true,
                watching: None,
                sign_in_started: 0,
                batch: HashSet::new(),
            }),
            generation: AtomicU64::new(0),
            job: tokio::sync::Mutex::new(()),
            wake: Notify::new(),
            started: AtomicBool::new(false),
        }
    }
}

impl BackloggdState {
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn cancel(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn phase(&self) -> Phase {
        lock(&self.inner).phase
    }

    fn set_phase(&self, phase: Phase, message: Option<String>) {
        let mut inner = lock(&self.inner);
        inner.phase = phase;
        inner.message = message;
    }
}

// ---------------------------------------------------------------------------
// The contract with the renderer

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackloggdEntry {
    pub id: String,
    pub game_id: String,
    pub title: String,
    pub day: String,
    pub minutes: i64,
    pub state: &'static str,
    pub first: bool,
    pub status_not_set: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    pub updated_at: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackloggdStatus {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_at: Option<i64>,
    pub auto: bool,
    pub busy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub entries: Vec<BackloggdEntry>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackloggdGame {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    pub source: &'static str,
    pub excluded: bool,
}

fn entry(row: store::EntryRow, batch: &HashSet<i64>) -> BackloggdEntry {
    let minutes = if row.state == EntryState::Sent {
        row.sent
    } else {
        row.pending
    };
    // An attempt waiting to be read back says so, so it doesn't look like endless saving.
    let message = row.message.clone().or_else(|| {
        (row.in_flight() && row.state == EntryState::Sending && row.attempts > 0)
            .then(|| store::UNSURE.to_string())
    });
    BackloggdEntry {
        id: row.id.to_string(),
        game_id: row.game_id,
        title: row.title,
        day: row.day,
        minutes,
        // All days of a batch show as being sent together.
        state: if batch.contains(&row.id) && row.state != EntryState::Sent {
            EntryState::Sending.as_str()
        } else {
            row.state.as_str()
        },
        first: row.first,
        status_not_set: row.status_not_set,
        message,
        page: row.unit.slug().map(plan::page_url),
        updated_at: row.updated_at,
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Disconnected => "disconnected",
        Phase::Connecting => "connecting",
        Phase::Connected => "connected",
        Phase::NeedsYou(_) => "needsYou",
    }
}

fn status_of(app: &AppHandle) -> anyhow::Result<BackloggdStatus> {
    let state = app.state::<BackloggdState>();
    let (phase, message, busy, batch) = {
        let inner = lock(&state.inner);
        (
            inner.phase,
            inner.message.clone(),
            inner.busy,
            inner.batch.clone(),
        )
    };
    let app_state = app.state::<AppState>();
    let conn = app_state.db.lock();
    let account = store::account(&conn)?;
    let entries = match account.username.as_deref() {
        Some(user) => store::recent(&conn, user, MAX_ENTRIES)?
            .into_iter()
            .map(|e| entry(e, &batch))
            .collect(),
        None => Vec::new(),
    };
    let message = message.or_else(|| match phase {
        Phase::NeedsYou(reason) => Some(reason.message().to_string()),
        _ => None,
    });
    Ok(BackloggdStatus {
        state: phase_name(phase),
        username: account.username.filter(|_| account.connected_at.is_some()),
        connected_at: account.connected_at,
        auto: account.auto,
        busy,
        message,
        entries,
    })
}

fn notify(app: &AppHandle) {
    match status_of(app) {
        Ok(status) => {
            let _ = app.emit_to(MAIN, "backloggd:changed", status);
        }
        Err(e) => log::warn!("Backloggd status: {e:#}"),
    }
}

fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

// ---------------------------------------------------------------------------
// Start, the planner and the jobs

/// Called once at startup, after the library is open.
pub fn start(app: &AppHandle) {
    app.manage(BackloggdState::default());
    let state = app.state::<BackloggdState>();
    if state.started.swap(true, Ordering::SeqCst) {
        return;
    }
    let connected = store::account(&app.state::<AppState>().db.lock())
        .map(|a| a.connected_at.is_some())
        .unwrap_or(false);
    if connected {
        state.set_phase(Phase::Connected, None);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            tick(&app).await;
            let state = app.state::<BackloggdState>();
            tokio::select! {
                _ = tokio::time::sleep(TICK) => {}
                _ = state.wake.notified() => {}
            }
        }
    });
}

fn wake(app: &AppHandle) {
    app.state::<BackloggdState>().wake.notify_one();
}

/// Retries a pending profile deletion (after a disconnect).
fn retry_profile_delete(app: &AppHandle) {
    let state = app.state::<AppState>();
    let pending = store::account(&state.db.lock()).is_ok_and(|a| a.delete_profile);
    if pending && driver::delete_profile(app) {
        let _ = store::remove_value(&state.db.lock(), "deleteProfile");
        log::info!("Backloggd: the window's profile was deleted.");
    }
}

fn running_games(app: &AppHandle) -> HashSet<String> {
    app.state::<AppState>()
        .tracker
        .status()
        .into_iter()
        .map(|r| r.game_id)
        .collect()
}

/// Looks at the sessions (whenever an account is connected, also while the user is needed or
/// logging is paused, so every session's day and right to be logged are fixed when it is
/// first seen) and, when connected and idle, sends the next day.
async fn tick(app: &AppHandle) {
    retry_profile_delete(app);
    let state = app.state::<BackloggdState>();
    let running = running_games(app);
    let now = now_ms();
    let (changed, next, auto) = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let changed = match store::refresh(&conn, localtime::local_day, now) {
            Ok(changed) => changed,
            Err(e) => {
                log::error!("Backloggd: could not plan: {e:#}");
                false
            }
        };
        let auto = store::account(&conn).map(|a| a.auto).unwrap_or(false);
        let next = if state.phase() == Phase::Connected {
            store::next_job(&conn, now, &running, auto).unwrap_or_else(|e| {
                log::error!("Backloggd: could not pick a day: {e:#}");
                None
            })
        } else {
            None
        };
        (changed, next, auto)
    };
    if changed {
        notify(app);
    }
    let Some(row) = next else {
        return;
    };
    let gap = {
        let inner = lock(&state.inner);
        plan::job_gap_ms(inner.failures) - (now - inner.last_job_end)
    };
    if gap > 0 {
        log::debug!(
            "Backloggd: next day in {} s (automatic: {auto}).",
            gap / 1000
        );
        return;
    }
    run_one(app, row).await;
}

async fn run_one(app: &AppHandle, row: store::EntryRow) {
    let state = app.state::<BackloggdState>();
    let Ok(_guard) = state.job.try_lock() else {
        return;
    };
    let now = now_ms();
    let running = running_games(app);
    let prepared = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let auto = store::account(&conn).map(|a| a.auto).unwrap_or(false);
        let today = localtime::local_day(now).unwrap_or_else(|| plan::day_at_offset(now, 0));
        store::prepare_batch(&conn, &row, now, &running, auto, &today)
    };
    let plans = match prepared {
        Ok(plans) if !plans.is_empty() => plans,
        Ok(_) => return,
        Err(e) => {
            log::error!("Backloggd: could not prepare the day: {e:#}");
            return;
        }
    };
    let generation = state.generation();
    {
        let mut inner = lock(&state.inner);
        inner.busy = true;
        inner.batch = plans.iter().map(|p| p.entry_id).collect();
    }
    notify(app);
    let lead = &plans[0];
    log::info!(
        "Backloggd: sending {} day(s) of page {} from {} ({}, attempt {}).",
        plans.len(),
        lead.slug,
        lead.day,
        row.state.as_str(),
        row.attempts + 1
    );
    let results: Vec<(String, job::Outcome)> = match driver::ensure(app, false).await {
        Err(e) => vec![(
            lead.day.clone(),
            job::Outcome::Failed {
                message: "The Backloggd window could not be opened.",
                step: e,
                page: None,
            },
        )],
        Ok(_) => {
            let input = job::JobInput {
                slug: lead.slug.clone(),
                day: lead.day.clone(),
                today: localtime::local_day(now).unwrap_or_else(|| plan::day_at_offset(now, 0)),
                add: lead.add,
                pending: lead.pending,
                already_logged: lead.already_logged,
                status_owed: lead.status_owed,
                playing_allowed: lead.playing_allowed,
                user: lead.account.clone(),
                more: plans[1..].iter().map(|p| (p.day.clone(), p.add)).collect(),
            };
            let host = driver::WindowHost {
                app: app.clone(),
                generation,
                plans: plans.clone(),
            };
            match tokio::time::timeout(job_timeout(plans.len()), job::run(&host, &input)).await {
                Ok(results) => results,
                // Only days that were really tried (their attempt is stored) count a failure.
                Err(_) => {
                    log::info!("Backloggd: the job took too long.");
                    if let Err(e) =
                        store::timed_out(&app.state::<AppState>().db.lock(), &plans, now_ms())
                    {
                        log::error!("Backloggd: could not store the timeout: {e:#}");
                    }
                    Vec::new()
                }
            }
        }
    };
    apply(app, &plans, results);
    {
        let mut inner = lock(&state.inner);
        inner.busy = false;
        inner.batch.clear();
        inner.last_job_end = now_ms();
    }
    if !matches!(state.phase(), Phase::NeedsYou(_)) {
        driver::close(app);
    }
    notify(app);
    wake(app);
}

/// The longest a job of `days` days may take: five minutes, and half a minute per further day.
fn job_timeout(days: usize) -> Duration {
    JOB_TIMEOUT + Duration::from_secs(30 * days.saturating_sub(1) as u64)
}

fn apply(app: &AppHandle, plans: &[store::JobPlan], results: Vec<(String, job::Outcome)>) {
    let state = app.state::<BackloggdState>();
    // No results: the job ran out of time.
    let failed = results.is_empty()
        || results.iter().any(|(_, o)| {
            matches!(
                o,
                job::Outcome::Failed { .. } | job::Outcome::Unknown { .. }
            )
        });
    for (day, outcome) in &results {
        match outcome {
            job::Outcome::Failed { step, .. } => {
                log::info!("Backloggd: {day} not sent (step: {step}).")
            }
            job::Outcome::Unknown { .. } => {
                log::info!("Backloggd: {day}: the send was not confirmed.")
            }
            job::Outcome::Redirect { slug } => {
                log::info!("Backloggd: {day} moves to page {slug}.")
            }
            job::Outcome::NotSaved { .. } => log::info!(
                "Backloggd: {day}: the earlier attempt was not saved, and nothing is left to send."
            ),
            _ => {}
        }
    }
    let result = store::apply_batch(
        &app.state::<AppState>().db.lock(),
        plans,
        &results,
        now_ms(),
    );
    if let Err(e) = result {
        log::error!("Backloggd: could not store the outcome: {e:#}");
    }
    let need = results.iter().find_map(|(_, o)| match o {
        job::Outcome::Needs(reason) => Some(*reason),
        _ => None,
    });
    if let Some(reason) = need {
        log::info!("Backloggd: the user is needed ({reason:?}).");
        state.set_phase(Phase::NeedsYou(reason), None);
        spawn_watch(app, reason == NeedReason::SignedOut);
        return;
    }
    let mut inner = lock(&state.inner);
    inner.failures = if failed { inner.failures + 1 } else { 0 };
}

// ---------------------------------------------------------------------------
// Sign-in and the user's turn in the window

/// The window closed (by the user, or by GameLobbies).
fn window_closed(app: &AppHandle, seq: u64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<BackloggdState>();
        let (current, phase, busy) = {
            let inner = lock(&state.inner);
            (inner.window_seq == seq, inner.phase, inner.busy)
        };
        if !current {
            return;
        }
        if busy {
            state.cancel();
        }
        if phase == Phase::Connecting {
            end_sign_in(&app, Some("Sign-in was cancelled."));
        }
        notify(&app);
    });
}

/// Ends a sign-in without a result: back to connected (when it was) or disconnected.
fn end_sign_in(app: &AppHandle, message: Option<&str>) {
    let state = app.state::<BackloggdState>();
    let connected =
        store::account(&app.state::<AppState>().db.lock()).is_ok_and(|a| a.connected_at.is_some());
    let phase = if connected {
        Phase::Connected
    } else {
        Phase::Disconnected
    };
    state.set_phase(phase, message.map(str::to_string));
    driver::close(app);
}

/// Watches the window while the user signs in or deals with a page, until that is done.
fn spawn_watch(app: &AppHandle, go_login: bool) {
    let state = app.state::<BackloggdState>();
    let generation = state.generation();
    {
        let mut inner = lock(&state.inner);
        if inner.watching == Some(generation) {
            return;
        }
        inner.watching = Some(generation);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if go_login {
            if let Some(w) = driver::window(&app) {
                let _ = driver::navigate(&app, &w, plan::LOGIN).await;
            }
        }
        watch(&app, generation, go_login).await;
        let state = app.state::<BackloggdState>();
        let mut inner = lock(&state.inner);
        if inner.watching == Some(generation) {
            inner.watching = None;
        }
    });
}

async fn watch(app: &AppHandle, generation: u64, mut seen_login: bool) {
    let mut declined_at = 0;
    let mut last_nav = 0i64;
    let watch_started = now_ms();
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let state = app.state::<BackloggdState>();
        if state.generation() != generation {
            return;
        }
        let (phase, loads, started) = {
            let inner = lock(&state.inner);
            (inner.phase, inner.loads, inner.sign_in_started)
        };
        let want = match phase {
            Phase::Connecting => None,
            Phase::NeedsYou(reason) => Some(reason),
            _ => return,
        };
        let now = now_ms();
        if want.is_none() && now - started > SIGN_IN_TIMEOUT_MS {
            log::info!("Backloggd: the sign-in timed out.");
            end_sign_in(app, Some("The sign-in timed out."));
            notify(app);
            return;
        }
        let Some(w) = driver::window(app) else {
            if want.is_none() {
                end_sign_in(app, Some("Sign-in was cancelled."));
                notify(app);
            }
            return;
        };
        // A page that waits for the user but was never shown is closed after a while;
        // `backloggd_show` opens it again.
        if want.is_some()
            && !w.is_visible().unwrap_or(true)
            && now - watch_started > NEEDS_YOU_HIDDEN_MS
        {
            log::info!("Backloggd: closed the hidden page that waited for you.");
            driver::close(app);
            return;
        }
        let on_host = driver::on_allowed_host(&w);
        let facts = if on_host {
            match driver::execute(&w, script::build(script::Op::Probe, &serde_json::json!({})))
                .await
            {
                Ok(json) => script::probe(&json).ok().map(|p| p.facts),
                Err(_) => None,
            }
        } else {
            None
        };
        if facts.as_ref().is_some_and(|f| f.login) {
            seen_login = true;
        }
        let host = driver::WindowHost {
            app: app.clone(),
            generation,
            plans: Vec::new(),
        };
        match plan::watch_step(want, on_host, facts.as_ref(), seen_login) {
            plan::WatchStep::Wait => {}
            plan::WatchStep::DeclineConsent => {
                if declined_at != loads {
                    declined_at = loads;
                    if let Ok(json) = driver::execute(
                        &w,
                        script::build(
                            script::Op::Rect,
                            &serde_json::json!({ "name": "consentDecline" }),
                        ),
                    )
                    .await
                    {
                        if let Ok(Some(at)) = script::rect(&json) {
                            let _ = job::Host::click(&host, at).await;
                            log::info!("Backloggd: declined the consent dialog.");
                        }
                    }
                }
            }
            plan::WatchStep::GoHome | plan::WatchStep::GoLogin if now - last_nav < 10_000 => {}
            plan::WatchStep::GoHome => {
                last_nav = now;
                let _ = driver::navigate(app, &w, plan::HOME).await;
            }
            plan::WatchStep::GoLogin => {
                last_nav = now;
                seen_login = true;
                let _ = driver::navigate(app, &w, plan::LOGIN).await;
            }
            plan::WatchStep::SignedIn(user) => {
                let app_state = app.state::<AppState>();
                let last = store::account(&app_state.db.lock())
                    .ok()
                    .and_then(|a| a.username);
                let same = last.as_deref() == Some(user.as_str());
                // Signed in to another account than the connected one: keep waiting for the
                // user's own (or a disconnect).
                if want == Some(NeedReason::OtherAccount) && !same {
                    continue;
                }
                let saved = {
                    let conn = app_state.db.lock();
                    if want.is_none() || !same {
                        // A real change of account closes the last one's unconfirmed days.
                        store::connect(&conn, &user, now)
                    } else {
                        Ok(false)
                    }
                };
                let changed = match saved {
                    Ok(changed) => changed,
                    Err(e) => {
                        log::error!("Backloggd: could not save the connection: {e:#}");
                        end_sign_in(app, Some("The connection could not be saved."));
                        notify(app);
                        return;
                    }
                };
                log::info!("Backloggd: signed in (another account than before: {changed}).");
                // Shown as is: a switch of account must not go unnoticed.
                state.set_phase(
                    Phase::Connected,
                    changed.then(|| ACCOUNT_CHANGED.to_string()),
                );
                driver::close(app);
                if want.is_none() {
                    if let Err(e) = crate::windows::focus_main(app) {
                        log::warn!("Could not bring GameLobbies forward: {e}");
                    }
                }
                notify(app);
                wake(app);
                return;
            }
            plan::WatchStep::Resolved => {
                log::info!("Backloggd: the page is Backloggd's own again.");
                state.set_phase(Phase::Connected, None);
                driver::close(app);
                notify(app);
                wake(app);
                return;
            }
        }
    }
}

/// Shows the window for the user: while signing in, or when they are needed.
async fn show_window(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<BackloggdState>();
    let phase = state.phase();
    let reason = match phase {
        Phase::Connecting => None,
        Phase::NeedsYou(reason) => Some(reason),
        _ => return Ok(()),
    };
    let existed = driver::window(app).is_some();
    let w = driver::ensure(app, true)
        .await
        .map_err(|e| format!("The Backloggd window could not be opened: {e}."))?;
    if !existed {
        let start = if reason == Some(NeedReason::SignedOut) {
            plan::LOGIN
        } else {
            plan::HOME
        };
        let app2 = app.clone();
        let w2 = w.clone();
        tauri::async_runtime::spawn(async move {
            let _ = driver::navigate(&app2, &w2, start).await;
        });
    }
    driver::present(&w);
    spawn_watch(app, false);
    Ok(())
}

// ---------------------------------------------------------------------------
// Commands

#[tauri::command]
pub async fn backloggd_status(app: AppHandle) -> CmdResult<BackloggdStatus> {
    status_of(&app).map_err(err)
}

/// Opens the sign-in window (or brings it forward).
#[tauri::command]
pub async fn backloggd_connect(app: AppHandle) -> CmdResult<BackloggdStatus> {
    let state = app.state::<BackloggdState>();
    match state.phase() {
        Phase::Connected => {}
        Phase::Connecting | Phase::NeedsYou(_) => show_window(&app).await?,
        Phase::Disconnected => {
            // An old profile must be gone before a new sign-in starts in its folder.
            retry_profile_delete(&app);
            let pending =
                store::account(&app.state::<AppState>().db.lock()).is_ok_and(|a| a.delete_profile);
            if pending {
                return Err("GameLobbies is still clearing the old Backloggd sign-in. Try again in a minute.".into());
            }
            state.cancel();
            {
                let mut inner = lock(&state.inner);
                inner.phase = Phase::Connecting;
                inner.message = None;
                inner.sign_in_started = now_ms();
            }
            let w = match driver::ensure(&app, true).await {
                Ok(w) => w,
                Err(e) => {
                    end_sign_in(&app, None);
                    notify(&app);
                    return Err(format!("The Backloggd window could not be opened: {e}."));
                }
            };
            log::info!("Backloggd: sign-in window opened.");
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = driver::navigate(&app2, &w, plan::HOME).await;
            });
            spawn_watch(&app, false);
        }
    }
    notify(&app);
    status_of(&app).map_err(err)
}

/// Cancels the running job, or the sign-in.
#[tauri::command]
pub async fn backloggd_cancel(app: AppHandle) -> CmdResult<BackloggdStatus> {
    let state = app.state::<BackloggdState>();
    state.cancel();
    match state.phase() {
        Phase::Connecting => end_sign_in(&app, Some("Sign-in was cancelled.")),
        _ => driver::close(&app),
    }
    notify(&app);
    status_of(&app).map_err(err)
}

/// Disconnects: stops the job, closes the window, deletes its profile (signing it out) and
/// forgets the connection. What was sent is kept, so reconnecting never logs a day twice.
#[tauri::command]
pub async fn backloggd_disconnect(app: AppHandle) -> CmdResult<BackloggdStatus> {
    let state = app.state::<BackloggdState>();
    state.cancel();
    driver::close(&app);
    // The cancelled job ends within a step; wait for it so nothing is written afterwards.
    let _guard = tokio::time::timeout(Duration::from_secs(15), state.job.lock()).await;
    store::disconnect(&app.state::<AppState>().db.lock(), now_ms()).map_err(err)?;
    state.set_phase(Phase::Disconnected, None);
    log::info!("Backloggd: disconnected.");
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        for wait in [1, 3, 10, 30] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            retry_profile_delete(&handle);
            let pending = store::account(&handle.state::<AppState>().db.lock())
                .is_ok_and(|a| a.delete_profile);
            if !pending {
                return;
            }
        }
        log::info!("Backloggd: the window's profile is still in use; deleting it later.");
    });
    notify(&app);
    status_of(&app).map_err(err)
}

#[tauri::command]
pub async fn backloggd_set_auto(app: AppHandle, enabled: bool) -> CmdResult<BackloggdStatus> {
    store::set_value(
        &app.state::<AppState>().db.lock(),
        "auto",
        if enabled { "1" } else { "0" },
    )
    .map_err(err)?;
    wake(&app);
    notify(&app);
    status_of(&app).map_err(err)
}

/// Shows the window while signing in or when the user is needed.
#[tauri::command]
pub async fn backloggd_show(app: AppHandle) -> CmdResult<BackloggdStatus> {
    show_window(&app).await?;
    status_of(&app).map_err(err)
}

fn entry_id(id: &str) -> Result<i64, String> {
    id.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| "This entry no longer exists.".to_string())
}

/// Sends a failed day again, or looks for the page of a day that needs one. Harmless for days
/// waiting, on their way or sent; refused for days waiting for the user's check.
#[tauri::command]
pub async fn backloggd_retry(app: AppHandle, id: String) -> CmdResult<BackloggdStatus> {
    let id = entry_id(&id)?;
    {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        // An entry merged into another one (its game got the same page) is gone: nothing to do.
        if let Some(row) = store::entry(&conn, id).map_err(err)? {
            let now = now_ms();
            match plan::retry_action(row.state, row.in_flight()) {
                RetryAction::Requeue => store::requeue(&conn, id, now).map_err(err)?,
                RetryAction::FindGame => {
                    store::adopt_page(&conn, &row.game_id, now).map_err(err)?
                }
                RetryAction::Noop => {}
                RetryAction::Refuse => {
                    return Err("Say first whether this day was logged on Backloggd.".into())
                }
            }
        }
    }
    wake(&app);

    notify(&app);
    status_of(&app).map_err(err)
}

/// Settles a day waiting for the user's check: `logged` = it is on Backloggd; otherwise it is
/// sent again.
#[tauri::command]
pub async fn backloggd_resolve(
    app: AppHandle,
    id: String,
    logged: bool,
) -> CmdResult<BackloggdStatus> {
    let id = entry_id(&id)?;
    {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let row = store::entry(&conn, id)
            .map_err(err)?
            .ok_or("This entry no longer exists.")?;
        if row.state != EntryState::Check {
            return Err("Only a day waiting for your check can be settled.".into());
        }
        store::resolve_check(&conn, id, logged, now_ms()).map_err(err)?;
    }
    wake(&app);
    notify(&app);
    status_of(&app).map_err(err)
}

fn game_of(conn: &rusqlite::Connection, game_id: &str) -> anyhow::Result<BackloggdGame> {
    anyhow::ensure!(
        store::game_exists(conn, game_id)?,
        "This game is not in the library."
    );
    let prefs = store::game_prefs(conn, game_id)?;
    let found = store::resolve_slug(conn, game_id)?;
    Ok(BackloggdGame {
        page: found.as_ref().map(|(slug, _)| plan::page_url(slug)),
        source: match found {
            Some((_, store::PageSource::User)) => "user",
            Some((_, store::PageSource::Igdb)) => "igdb",
            None => "none",
        },
        excluded: prefs.excluded,
    })
}

#[tauri::command]
pub async fn backloggd_game(
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<BackloggdGame> {
    game_of(&state.db.lock(), &game_id).map_err(err)
}

/// Sets the game's Backloggd page (a `https://backloggd.com/games/<slug>/` address or a bare
/// slug; `null` for none) and whether it is excluded from Backloggd.
#[tauri::command]
pub async fn backloggd_set_game(
    app: AppHandle,
    game_id: String,
    page: Option<String>,
    excluded: bool,
) -> CmdResult<BackloggdGame> {
    let slug = match page.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(raw) => Some(plan::parse_user_page(raw).map_err(str::to_string)?),
        None => None,
    };
    let game = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        if !store::game_exists(&conn, &game_id).map_err(err)? {
            return Err("This game is not in the library.".into());
        }
        // Sessions are looked at first, so one that just ended gets its right to be logged
        // before the exclusion changes it.
        store::sight(&conn, localtime::local_day, now_ms()).map_err(err)?;
        store::set_game(&conn, &game_id, slug.as_deref(), excluded, now_ms()).map_err(err)?;
        game_of(&conn, &game_id).map_err(err)?
    };
    wake(&app);
    notify(&app);
    Ok(game)
}

// ---------------------------------------------------------------------------
// Past sessions chosen on a game's page

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PastSession {
    pub id: i64,
    pub started_at: i64,
    pub ended_at: i64,
    pub seconds: i64,
    pub day: String,
    pub state: &'static str,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PastSessions {
    pub sessions: Vec<PastSession>,
}

/// Why a game's sessions can't be chosen now (`None`: they can).
fn choose_refusal(
    conn: &rusqlite::Connection,
    game_id: &str,
) -> anyhow::Result<Option<&'static str>> {
    if store::account(conn)?.current().is_none() {
        return Ok(Some("Connect Backloggd first."));
    }
    if !store::game_exists(conn, game_id)? {
        return Ok(Some("This game is not in the library."));
    }
    let hidden: bool =
        conn.query_row("SELECT hidden<>0 FROM games WHERE id=?", [game_id], |r| {
            r.get(0)
        })?;
    if hidden {
        return Ok(Some("This game is hidden. Show it in the library first."));
    }
    if crate::db::get_settings(conn)?
        .tracking_excluded_game_ids
        .iter()
        .any(|id| id == game_id)
    {
        return Ok(Some("This game is excluded from play tracking."));
    }
    if store::game_prefs(conn, game_id)?.excluded {
        return Ok(Some("This game is excluded from Backloggd."));
    }
    Ok(None)
}

/// The game's finished sessions (newest first, at most 1000) and what each offers.
#[tauri::command]
pub async fn backloggd_past_sessions(app: AppHandle, game_id: String) -> CmdResult<PastSessions> {
    let app_state = app.state::<AppState>();
    let conn = app_state.db.lock();
    if !store::game_exists(&conn, &game_id).map_err(err)? {
        return Err("This game is not in the library.".into());
    }
    let now = now_ms();
    store::sight(&conn, localtime::local_day, now).map_err(err)?;
    let sessions = store::past_sessions(&conn, &game_id, localtime::local_day, now)
        .map_err(err)?
        .into_iter()
        .map(|s| PastSession {
            id: s.id,
            started_at: s.started_at,
            ended_at: s.ended_at,
            seconds: s.seconds,
            day: s.day,
            state: s.state.as_str(),
        })
        .collect();
    Ok(PastSessions { sessions })
}

/// Sends the chosen past sessions of a game (each on its day, with the day's other time).
/// They go through the same ledger and jobs as everything else; chosen ones are sent even
/// while automatic logging is paused.
#[tauri::command]
pub async fn backloggd_add_sessions(
    app: AppHandle,
    game_id: String,
    ids: Vec<i64>,
) -> CmdResult<BackloggdStatus> {
    if ids.is_empty() {
        return Err("Choose at least one session.".into());
    }
    if ids.len() > store::MAX_PAST {
        return Err("Choose at most 1000 sessions at once.".into());
    }
    {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        if let Some(why) = choose_refusal(&conn, &game_id).map_err(err)? {
            return Err(why.into());
        }
        let now = now_ms();
        store::sight(&conn, localtime::local_day, now).map_err(err)?;
        let listed: std::collections::HashMap<i64, store::PastSession> =
            store::past_sessions(&conn, &game_id, localtime::local_day, now)
                .map_err(err)?
                .into_iter()
                .map(|s| (s.id, s))
                .collect();
        if ids.iter().any(|id| !listed.contains_key(id)) {
            return Err("Some of these sessions are not finished sessions of this game.".into());
        }
        let taken = store::choose(&conn, &game_id, &ids, localtime::local_day, now).map_err(err)?;
        add_result(taken, &ids, &listed)?;
        log::info!("Backloggd: {taken} past session(s) chosen for game {game_id}.");
    }
    wake(&app);
    notify(&app);
    status_of(&app).map_err(err)
}

/// Whether an Add went through: something was taken, or everything asked for is already on its
/// way (the same Add again, right after the first, is a harmless success).
fn add_result(
    taken: usize,
    ids: &[i64],
    listed: &std::collections::HashMap<i64, store::PastSession>,
) -> Result<(), String> {
    let already = ids.iter().all(|id| {
        listed
            .get(id)
            .is_some_and(|s| s.state == plan::PastState::Waiting)
    });
    if taken == 0 && !already {
        return Err("None of these sessions can be sent any more.".into());
    }
    Ok(())
}
