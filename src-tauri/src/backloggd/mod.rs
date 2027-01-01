// Backloggd logging: finished play sessions are added to the user's own Backloggd journal, at their
// request, by driving the site's own log editor in a window they signed in to (`driver`).
// A minute is never sent twice: the session ledger fixes each session's day and credited seconds
// (rows are never deleted); before Save is clicked the day's time from before and the new total are
// stored as the attempt in flight; an attempt with an unknown outcome is settled by reading the day
// back (new total: done, old total: send again, anything else: ask the user). Nothing is written
// before Save. Whole minutes only, never taken back, never for hidden or excluded games.
// One job (one visit: the home page, the game's page and at most one Save) at a time, within the
// limits of `plan::next_visit`, counted in the database so a restart doesn't reset them, with
// growing pauses after failures. A 429 or 403 from the site, a check or an unexpected page stops
// all work for hours (`plan::pause_ms`); a check also shows `needsYou`, and nothing is ever solved
// or clicked on it. The window is closed after every visit; no page is loaded without work to send. The password is typed by
// the user into Backloggd's page only; login fields, page text, cookies and the user name are
// never read or logged. Automation is not disguised. Every selector the page script relies on is
// in `SEL` (page.js).

mod driver;
mod job;
mod localtime;
pub mod plan;
mod script;
mod store;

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

const MAX_ENTRIES: i64 = 50;
const TICK: Duration = Duration::from_secs(30);
const SIGN_IN_TIMEOUT_MS: i64 = 15 * 60_000;
const ACCOUNT_CHANGED: &str = "You are now connected to another Backloggd account. Days of the previous account that were not confirmed were not sent.";
const NEEDS_YOU_HIDDEN_MS: i64 = 10 * 60_000;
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
    waiting: Option<(i64, plan::Wait)>,
    refusal: Option<plan::Stop>,
    loads: u64,
    window_seq: u64,
    blank_ok: bool,
    watching: Option<u64>,
    sign_in_started: i64,
    batch: HashSet<i64>,
}

pub struct BackloggdState {
    inner: Mutex<Inner>,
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
                waiting: None,
                refusal: None,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<&'static str>,
    pub entries: Vec<BackloggdEntry>,
}

/// What the card says about work that waits: a stop of all work, or a limit while days are due.
fn wait_of(
    pause: store::Pause,
    waiting: Option<(i64, plan::Wait)>,
    now: i64,
) -> Option<(i64, &'static str)> {
    if let Some(reason) = pause.reason.filter(|_| pause.until > now) {
        return Some((pause.until, reason.as_str()));
    }
    match waiting {
        Some((until, plan::Wait::Hour)) if until > now => Some((until, "hour")),
        Some((until, plan::Wait::Day)) if until > now => Some((until, "day")),
        _ => None,
    }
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
    let (phase, message, busy, batch, waiting) = {
        let inner = lock(&state.inner);
        (
            inner.phase,
            inner.message.clone(),
            inner.busy,
            inner.batch.clone(),
            inner.waiting,
        )
    };
    let app_state = app.state::<AppState>();
    let conn = app_state.db.lock();
    let account = store::account(&conn)?;
    let now = now_ms();
    let wait = wait_of(store::pause(&conn, now)?, waiting, now)
        .filter(|_| !busy && account.connected_at.is_some());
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
        wait_until: wait.map(|(until, _)| until),
        wait_reason: wait.map(|(_, reason)| reason),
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

async fn tick(app: &AppHandle) {
    retry_profile_delete(app);
    let state = app.state::<BackloggdState>();
    let running = running_games(app);
    let now = now_ms();
    let (changed, next, auto, allowed) = {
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
        let allowed = match store::next_visit(&conn, now) {
            Ok(allowed) => allowed,
            Err(e) => {
                log::error!("Backloggd: could not read the limits: {e:#}");
                (now + plan::MAX_GAP_MS, plan::Wait::Gap)
            }
        };
        (changed, next, auto, allowed)
    };
    let waiting = next.as_ref().map(|_| allowed).filter(|(at, _)| *at > now);
    let wait_changed = {
        let mut inner = lock(&state.inner);
        let changed = inner.waiting != waiting;
        inner.waiting = waiting;
        changed
    };
    if changed || wait_changed {
        notify(app);
    }
    let Some(row) = next else {
        return;
    };
    if let Some((at, why)) = waiting {
        log::debug!(
            "Backloggd: next visit in {} s ({why:?}; automatic: {auto}).",
            (at - now) / 1000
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
    let allowed = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        match store::next_visit(&conn, now) {
            Ok((at, _)) if at <= now => store::record_visit(&conn, now).map(|_| true),
            Ok(_) => Ok(false),
            Err(e) => Err(e),
        }
    };
    match allowed {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            log::error!("Backloggd: could not count the visit: {e:#}");
            return;
        }
    }
    let generation = state.generation();
    {
        let mut inner = lock(&state.inner);
        inner.busy = true;
        inner.waiting = None;
        inner.refusal = None;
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
    let refusal = lock(&state.inner).refusal.take();
    apply(app, &plans, results, refusal);
    {
        let mut inner = lock(&state.inner);
        inner.busy = false;
        inner.batch.clear();
    }
    driver::close(app);
    notify(app);
    wake(app);
}

fn job_timeout(days: usize) -> Duration {
    JOB_TIMEOUT + Duration::from_secs(30 * days.saturating_sub(1) as u64)
}

/// What a finished visit means for all Backloggd work: stop for a while, how many failures in a
/// row there were, and whether the sign-in is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisitResult {
    pub stop: Option<plan::Stop>,
    pub failed: bool,
    pub saved: bool,
    pub need: Option<NeedReason>,
}

pub(crate) fn visit_result(
    results: &[(String, job::Outcome)],
    refusal: Option<plan::Stop>,
) -> VisitResult {
    let need = results.iter().find_map(|(_, o)| match o {
        job::Outcome::Needs(reason) => Some(*reason),
        _ => None,
    });
    let stopped = results.iter().find_map(|(_, o)| match o {
        job::Outcome::Stopped(stop) => Some(*stop),
        _ => None,
    });
    let stop = refusal
        .or(stopped)
        .or((need == Some(NeedReason::Page)).then_some(plan::Stop::Check));
    VisitResult {
        stop,
        failed: stop.is_some()
            || results.is_empty()
            || results.iter().any(|(_, o)| {
                matches!(
                    o,
                    job::Outcome::Failed { .. } | job::Outcome::Unknown { .. }
                )
            }),
        saved: results.iter().any(|(_, o)| {
            matches!(
                o,
                job::Outcome::Saved { .. } | job::Outcome::AlreadyLogged { .. }
            )
        }),
        need,
    }
}

fn apply(
    app: &AppHandle,
    plans: &[store::JobPlan],
    results: Vec<(String, job::Outcome)>,
    refusal: Option<plan::Stop>,
) {
    let state = app.state::<BackloggdState>();
    let verdict = visit_result(&results, refusal);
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
    let now = now_ms();
    let playing: Vec<i64> = plans
        .iter()
        .filter(|p| {
            results.iter().any(|(d, o)| {
                *d == p.day
                    && matches!(
                        o,
                        job::Outcome::Saved {
                            playing_set: true,
                            ..
                        }
                    )
            })
        })
        .map(|p| p.entry_id)
        .collect();
    let changed_games = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let before: HashSet<String> = playing
            .iter()
            .filter_map(|id| store::entry_games(&conn, *id).ok())
            .flatten()
            .filter(|g| {
                crate::backlog::status_of(&conn, g).is_ok_and(|s| s.as_deref() != Some("playing"))
            })
            .collect();
        if let Err(e) = store::apply_batch(&conn, plans, &results, now) {
            log::error!("Backloggd: could not store the outcome: {e:#}");
        }
        if let Err(e) = record_verdict(&conn, &verdict, now) {
            log::error!("Backloggd: could not store the pause: {e:#}");
        }
        before
            .into_iter()
            .filter(|g| {
                crate::backlog::status_of(&conn, g).is_ok_and(|s| s.as_deref() == Some("playing"))
            })
            .collect::<Vec<_>>()
    };
    for game in changed_games {
        log::info!("Backloggd: the game now shows Playing here too.");
        let _ = app.emit("backlog:changed", serde_json::json!({ "gameId": game }));
    }
    if let Some(reason) = verdict.need {
        log::info!("Backloggd: the user is needed ({reason:?}).");
        state.set_phase(Phase::NeedsYou(reason), None);
    }
}

fn record_verdict(
    conn: &rusqlite::Connection,
    verdict: &VisitResult,
    now: i64,
) -> anyhow::Result<()> {
    if let Some(stop) = verdict.stop {
        let until = store::stop(conn, stop, now)?;
        log::info!(
            "Backloggd: all work stops for {} min ({}).",
            (until - now) / 60_000,
            stop.as_str()
        );
    } else if verdict.saved {
        store::clear_strikes(conn)?;
    }
    let failures = store::failures(conn)?;
    store::set_failures(
        conn,
        if verdict.failed {
            failures.saturating_add(1)
        } else {
            0
        },
    )
}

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
                if want == Some(NeedReason::OtherAccount) && !same {
                    continue;
                }
                let saved = {
                    let conn = app_state.db.lock();
                    if want.is_none() || !same {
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

#[tauri::command]
pub async fn backloggd_status(app: AppHandle) -> CmdResult<BackloggdStatus> {
    status_of(&app).map_err(err)
}

#[tauri::command]
pub async fn backloggd_connect(app: AppHandle) -> CmdResult<BackloggdStatus> {
    let state = app.state::<BackloggdState>();
    match state.phase() {
        Phase::Connected => {}
        Phase::Connecting | Phase::NeedsYou(_) => show_window(&app).await?,
        Phase::Disconnected => {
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

#[tauri::command]
pub async fn backloggd_disconnect(app: AppHandle) -> CmdResult<BackloggdStatus> {
    let state = app.state::<BackloggdState>();
    state.cancel();
    driver::close(&app);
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

#[tauri::command]
pub async fn backloggd_retry(app: AppHandle, id: String) -> CmdResult<BackloggdStatus> {
    let id = entry_id(&id)?;
    {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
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
        store::sight(&conn, localtime::local_day, now_ms()).map_err(err)?;
        store::set_game(&conn, &game_id, slug.as_deref(), excluded, now_ms()).map_err(err)?;
        game_of(&conn, &game_id).map_err(err)?
    };
    wake(&app);
    notify(&app);
    Ok(game)
}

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
    pub batch: usize,
    pub ends: Vec<i64>,
}

/// When `n + 1` more visits would be done, for each n, after the work that already waits.
fn visit_ends(conn: &rusqlite::Connection, now: i64) -> anyhow::Result<Vec<i64>> {
    let auto = store::account(conn)?.auto;
    Ok(plan::visit_ends(
        &store::visits(conn, now)?,
        now,
        store::failures(conn)?,
        store::pause(conn, now)?.until,
        store::queued_visits(conn, now, auto)?,
        store::MAX_PAST.div_ceil(store::MAX_BATCH),
    ))
}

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
    Ok(PastSessions {
        sessions,
        batch: store::MAX_BATCH,
        ends: visit_ends(&conn, now).map_err(err)?,
    })
}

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

#[cfg(test)]
#[path = "mod.tests.rs"]
mod tests;
