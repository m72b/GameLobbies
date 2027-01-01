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
// Filling in a game's log (`fill`) goes only for a game whose window the user opened: opening it
// reads the log once, and each press of Add is one send of the ticked fields, in a visit of its
// own under the same limits, after the game's waiting days. A send whose result is unknown is
// never repeated by itself.

mod driver;
mod fields;
mod fill;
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
    pub sends: Vec<BackloggdSend>,
}

/// A send of a game's fields in the activity list. Its id starts with `f`.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackloggdSend {
    pub id: String,
    pub game_id: String,
    pub title: String,
    pub state: &'static str,
    pub fields: Vec<fields::Field>,
    pub results: Vec<fields::FieldResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub page: String,
    pub created_at: i64,
    pub updated_at: i64,
}

fn send_entry(row: store::SendRow) -> BackloggdSend {
    BackloggdSend {
        id: format!("f{}", row.id),
        page: plan::page_url(&row.slug),
        game_id: row.game_id,
        title: row.title,
        state: row.state.as_str(),
        fields: row.values.fields(),
        results: row.results,
        message: row.message,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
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
    let sends = match account.username.as_deref() {
        Some(user) => store::recent_sends(&conn, user, store::MAX_SENDS)?
            .into_iter()
            .filter(|s| plan::valid_slug(&s.slug))
            .map(send_entry)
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
        sends,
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
    let connected = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        if let Err(e) = store::recover_sends(&conn, now_ms()) {
            log::error!("Backloggd: could not settle the sends that were running: {e:#}");
        }
        store::account(&conn)
            .map(|a| a.connected_at.is_some())
            .unwrap_or(false)
    };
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
    let (changed, next, auto, allowed, send) = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let mut changed = match store::refresh(&conn, localtime::local_day, now) {
            Ok(changed) => changed,
            Err(e) => {
                log::error!("Backloggd: could not plan: {e:#}");
                false
            }
        };
        let connected = state.phase() == Phase::Connected;
        if connected {
            changed |= store::requeue_needs(&conn, now).unwrap_or(0) > 0;
        }
        let _ = store::forget_removed(&conn);
        let send = if connected {
            store::next_send(&conn).ok().flatten().map(|s| {
                let at = store::next_send_visit(&conn, now, &s.game_id, &s.slug)
                    .unwrap_or((now + plan::MAX_GAP_MS, plan::Wait::Gap));
                (s, at)
            })
        } else {
            None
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
        (changed, next, auto, allowed, send)
    };
    if let Some((row, (at, _))) = &send {
        if *at <= now {
            let row = row.clone();
            run_send(app, row).await;
            return;
        }
    }
    let waiting = next
        .as_ref()
        .map(|_| allowed)
        .or(send.as_ref().map(|(_, at)| *at))
        .filter(|(at, _)| *at > now);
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
    let _ = store::end_visit(&app.state::<AppState>().db.lock(), now_ms());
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

/// Why a game's fields can't be read or sent now, or its page and the connected account.
fn fields_target(
    conn: &rusqlite::Connection,
    game_id: &str,
) -> anyhow::Result<Result<(String, String), &'static str>> {
    if let Some(why) = choose_refusal(conn, game_id)? {
        return Ok(Err(why));
    }
    let Some((slug, _)) = store::resolve_slug(conn, game_id)? else {
        return Ok(Err("Choose this game's Backloggd page."));
    };
    let user = store::account(conn)?
        .current()
        .map(|(u, _)| u.to_string())
        .unwrap_or_default();
    Ok(Ok((slug, user)))
}

/// What a visit that filled in fields means for all Backloggd work.
fn send_verdict(sent: &fill::Sent, refusal: Option<plan::Stop>) -> VisitResult {
    let need = match &sent.stop {
        Some(job::Outcome::Needs(reason)) => Some(*reason),
        _ => None,
    };
    let stopped = match &sent.stop {
        Some(job::Outcome::Stopped(stop)) => Some(*stop),
        _ => None,
    };
    let stop = refusal
        .or(stopped)
        .or((need == Some(NeedReason::Page)).then_some(plan::Stop::Check));
    VisitResult {
        stop,
        failed: stop.is_some() || matches!(sent.stop, Some(job::Outcome::Failed { .. })),
        saved: sent.saved,
        need,
    }
}

pub const SEND_CHECK: &str =
    "Backloggd did not confirm the save. Open Log to Backloggd to see what it shows.";
pub const SEND_PARTLY: &str =
    "Some fields did not show their new value on Backloggd yet. It can take a moment: open Log to Backloggd later to see what it shows.";
pub const SEND_OTHER: &str =
    "Backloggd shows other values for some fields. Open Log to Backloggd to see what it shows.";
pub const SEND_STOPPED: &str =
    "The send stopped after it began to change Backloggd. Open Log to Backloggd to see what it shows.";
pub const SEND_NOTHING: &str = "Nothing was sent.";
pub const SEND_LATER: &str = "Backloggd asked GameLobbies to wait. This goes later.";
pub const SEND_CANCELLED: &str = "This was not sent.";

/// The state a finished send is stored with, and its message. Once the form was changed, the send
/// is `sent` only if every ticked field is seen with its value; anything else needs a look and is
/// never sent again by itself.
pub(crate) fn send_state(sent: &fill::Sent) -> (store::SendState, Option<String>) {
    use fields::FieldOutcome as F;
    use store::SendState as S;
    let ticked = || sent.results.iter().filter(|r| r.outcome != F::ByItself);
    let all_done = ticked().all(|r| matches!(r.outcome, F::Sent | F::Same));
    if sent.committed {
        if sent.stop.is_some() {
            return (S::Check, Some(SEND_STOPPED.into()));
        }
        if all_done {
            return (S::Sent, None);
        }
        if ticked().any(|r| r.outcome == F::Check) {
            return (S::Check, Some(SEND_OTHER.into()));
        }
        let message = if sent.saved { SEND_PARTLY } else { SEND_CHECK };
        return (S::Check, Some(message.into()));
    }
    match &sent.stop {
        Some(job::Outcome::Needs(reason)) => (S::NeedsYou, Some(reason.message().into())),
        Some(job::Outcome::Stopped(_)) => (S::Waiting, Some(SEND_LATER.into())),
        Some(job::Outcome::Failed { message, .. }) => (S::Failed, Some((*message).into())),
        Some(_) => (S::Failed, Some(SEND_CANCELLED.into())),
        None if all_done => (S::Sent, None),
        None => (S::Failed, Some(SEND_NOTHING.into())),
    }
}

/// Keeps what Backloggd showed (before any change, or after a reload): the date format it uses,
/// and the review text as Backloggd has it.
fn keep_reading(
    conn: &rusqlite::Connection,
    user: &str,
    game_id: &str,
    reading: &fields::Reading,
    sent_review: bool,
    now: i64,
) {
    let kept = if reading.forget_format {
        store::forget_date_format(conn)
    } else {
        store::set_date_format(conn, reading.learned)
    };
    if let Err(e) = kept {
        log::error!("Backloggd: could not keep the date format: {e:#}");
    }
    if let Some(review) = &reading.values.review {
        if let Err(e) = store::set_seen_review(
            conn,
            user,
            game_id,
            &review.text,
            review.spoilers,
            sent_review,
            now,
        ) {
            log::error!("Backloggd: could not keep the review as Backloggd has it: {e:#}");
        }
    }
}

fn stopped_send(row: &store::SendRow, outcome: job::Outcome, committed: bool) -> fill::Sent {
    fill::Sent {
        results: row
            .values
            .fields()
            .into_iter()
            .map(|f| fields::FieldResult {
                field: f,
                outcome: if committed {
                    fields::FieldOutcome::NotConfirmed
                } else {
                    fields::FieldOutcome::NotSent
                },
                reason: Some(
                    if committed {
                        fill::MAY_HAVE
                    } else {
                        fill::NOTHING_SENT
                    }
                    .into(),
                ),
                seen: None,
            })
            .collect(),
        committed,
        saved: false,
        stop: Some(outcome),
        reading: None,
        learned: None,
        forget_format: false,
    }
}

async fn run_send(app: &AppHandle, row: store::SendRow) {
    let state = app.state::<BackloggdState>();
    let Ok(_guard) = state.job.try_lock() else {
        return;
    };
    let now = now_ms();
    let learned = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        if state.phase() != Phase::Connected {
            return;
        }
        let target = fields_target(&conn, &row.game_id);
        let refusal = match target {
            Ok(Ok((slug, user))) if slug == row.slug && user == row.account => None,
            Ok(Ok(_)) => Some("The game's Backloggd page changed. Open Log to Backloggd again."),
            Ok(Err(why)) => Some(why),
            Err(e) => {
                log::error!("Backloggd: could not prepare the send: {e:#}");
                return;
            }
        };
        if let Some(why) = refusal {
            let _ = store::begin_send(&conn, row.id, now);
            let _ =
                store::finish_send(&conn, row.id, store::SendState::Failed, &[], Some(why), now);
            drop(conn);
            notify(app);
            return;
        }
        match store::next_send_visit(&conn, now, &row.game_id, &row.slug) {
            Ok((at, _)) if at <= now => {}
            Ok(_) => return,
            Err(e) => {
                log::error!("Backloggd: could not read the limits: {e:#}");
                return;
            }
        }
        if !store::begin_send(&conn, row.id, now).unwrap_or(false) {
            return;
        }
        if let Err(e) = store::record_visit(&conn, now) {
            log::error!("Backloggd: could not count the visit: {e:#}");
            let _ = store::finish_send(&conn, row.id, store::SendState::Waiting, &[], None, now);
            return;
        }
        store::date_format(&conn).unwrap_or(None)
    };
    let generation = state.generation();
    {
        let mut inner = lock(&state.inner);
        inner.busy = true;
        inner.waiting = None;
        inner.refusal = None;
    }
    notify(app);
    log::info!(
        "Backloggd: filling in {} field(s) of page {} (attempt {}).",
        row.values.fields().len(),
        row.slug,
        row.attempts + 1
    );
    let id = row.id;
    let sent = match driver::ensure(app, false).await {
        Err(e) => stopped_send(
            &row,
            job::Outcome::Failed {
                message: "The Backloggd window could not be opened.",
                step: e,
                page: None,
            },
            false,
        ),
        Ok(_) => {
            let host = driver::WindowHost {
                app: app.clone(),
                generation,
                plans: Vec::new(),
            };
            let input = fill::FillInput {
                slug: row.slug.clone(),
                user: row.account.clone(),
                values: row.values.clone(),
                shown: row.shown.clone(),
                log_id: row.log_id.clone(),
                learned,
            };
            let saver = app.clone();
            let committing = move || -> Result<(), String> {
                if saver.state::<BackloggdState>().generation() != generation {
                    return Err("cancelled".into());
                }
                store::mark_committing(&saver.state::<AppState>().db.lock(), id, now_ms())
                    .map_err(|e| format!("{e:#}"))
            };
            match tokio::time::timeout(JOB_TIMEOUT, fill::send(&host, &input, &committing)).await {
                Ok(sent) => sent,
                Err(_) => {
                    log::info!("Backloggd: the send took too long.");
                    let committed = store::send_row(&app.state::<AppState>().db.lock(), id)
                        .ok()
                        .flatten()
                        .is_some_and(|r| r.committing);
                    stopped_send(
                        &row,
                        job::Outcome::Failed {
                            message: "Backloggd took too long to answer.",
                            step: "timeout",
                            page: None,
                        },
                        committed,
                    )
                }
            }
        }
    };
    let refusal = lock(&state.inner).refusal.take();
    let (send_state, message) = send_state(&sent);
    let verdict = send_verdict(&sent, refusal);
    {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let end = now_ms();
        if let Err(e) = store::finish_send(
            &conn,
            row.id,
            send_state,
            &sent.results,
            message.as_deref(),
            end,
        ) {
            log::error!("Backloggd: could not store the send: {e:#}");
        }
        if let Some(reading) = &sent.reading {
            let review_sent = sent.results.iter().any(|r| {
                r.field == fields::Field::Review && r.outcome == fields::FieldOutcome::Sent
            });
            keep_reading(&conn, &row.account, &row.game_id, reading, review_sent, end);
        }
        if sent.committed {
            let _ = store::set_last_change(&conn, &row.slug, end);
        }
        let _ = store::end_visit(&conn, end);
        if let Err(e) = record_verdict(&conn, &verdict, end) {
            log::error!("Backloggd: could not store the pause: {e:#}");
        }
    }
    log::info!(
        "Backloggd: the send is {} ({} of {} field(s) confirmed).",
        send_state.as_str(),
        sent.results
            .iter()
            .filter(|r| matches!(
                r.outcome,
                fields::FieldOutcome::Sent | fields::FieldOutcome::Same
            ))
            .count(),
        row.values.fields().len()
    );
    if let Some(reason) = verdict.need {
        state.set_phase(Phase::NeedsYou(reason), None);
    }
    {
        let mut inner = lock(&state.inner);
        inner.busy = false;
        inner.batch.clear();
    }
    driver::close(app);
    notify(app);
    wake(app);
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

/// Games were linked into `keep`: their waiting sends of fields move along or fail with a reason,
/// never silently.
pub(crate) fn games_linked(
    conn: &rusqlite::Connection,
    keep: &str,
    gone: &[String],
    now: i64,
) -> anyhow::Result<()> {
    store::link_sends(conn, keep, gone, now)
}

/// What a read of a game's log means for all work. Only a real stop (Backloggd asked to wait,
/// refused, or showed a check) counts, for automatic logging too. A read that failed otherwise
/// doesn't lengthen the gap between visits, and one that worked doesn't reset the failures.
pub(crate) fn read_verdict(failed: Option<&job::Outcome>) -> VisitResult {
    let outcome: Vec<(String, job::Outcome)> = failed
        .map(|o| (String::new(), o.clone()))
        .into_iter()
        .collect();
    let mut verdict = visit_result(&outcome, None);
    verdict.failed = verdict.stop.is_some();
    verdict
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

fn send_id(id: &str) -> Result<i64, String> {
    id.strip_prefix('f')
        .map(entry_id)
        .unwrap_or_else(|| Err("This entry no longer exists.".to_string()))
}

#[tauri::command]
pub async fn backloggd_retry(app: AppHandle, id: String) -> CmdResult<BackloggdStatus> {
    if id.starts_with('f') {
        let id = send_id(&id)?;
        let change =
            store::retry_send(&app.state::<AppState>().db.lock(), id, now_ms()).map_err(err)?;
        if let store::SendChange::Refused(why) = change {
            return Err(why.into());
        }
        wake(&app);
        notify(&app);
        return status_of(&app).map_err(err);
    }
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

/// What the window Log to Backloggd shows of Backloggd: the log's values, or why they are unknown.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackloggdFields {
    /// `read` when the log was read now; `unknown` when it wasn't, with the reason in `message`.
    pub read: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logs: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_id: Option<String>,
    pub current: fields::Values,
    pub fields: Vec<fields::FieldState>,
    pub platforms: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ours_platform: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_sessions: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<i64>,
    pub page: String,
}

pub const READ_BUSY: &str = "Backloggd is busy with another send. Try again in a moment.";
pub const READ_WAIT: &str = "GameLobbies waits before it visits Backloggd again.";
pub const READ_FAILED: &str = "Backloggd's log could not be read.";

fn unknown_fields(
    page: &str,
    ours_platform: Option<u32>,
    message: &str,
    wait_until: Option<i64>,
) -> BackloggdFields {
    BackloggdFields {
        read: "unknown",
        message: Some(message.to_string()),
        wait_until,
        logs: None,
        log_id: None,
        current: fields::Values::default(),
        fields: fields::Field::ALL
            .into_iter()
            .map(|field| fields::FieldState {
                field,
                known: false,
                can_set: true,
                reason: None,
            })
            .collect(),
        platforms: Vec::new(),
        ours_platform,
        sync_sessions: None,
        read_at: None,
        page: page.to_string(),
    }
}

fn ours_platform(conn: &rusqlite::Connection, game_id: &str) -> anyhow::Result<Option<u32>> {
    let Some(game) = crate::db::get_game(conn, game_id)? else {
        return Ok(None);
    };
    let stores: Vec<(String, bool)> = if game.routes.is_empty() {
        vec![(game.store.clone(), false)]
    } else {
        game.routes
            .iter()
            .map(|r| (r.store.clone(), r.emulator_id.is_some()))
            .collect()
    };
    Ok(fields::platform_of(&stores))
}

#[tauri::command]
pub async fn backloggd_fields(app: AppHandle, game_id: String) -> CmdResult<BackloggdFields> {
    let state = app.state::<BackloggdState>();
    if matches!(state.phase(), Phase::Disconnected | Phase::Connecting) {
        return Err("Connect Backloggd first.".into());
    }
    let target = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        fields_target(&conn, &game_id).map_err(err)??
    };
    let Ok(_guard) = tokio::time::timeout(Duration::from_secs(60), state.job.lock()).await else {
        let ours = ours_platform(&app.state::<AppState>().db.lock(), &game_id).map_err(err)?;
        return Ok(unknown_fields(
            &plan::page_url(&target.0),
            ours,
            READ_BUSY,
            None,
        ));
    };
    // Anything may have changed while another visit held the lock: check it all again.
    if matches!(state.phase(), Phase::Disconnected | Phase::Connecting) {
        return Err("Connect Backloggd first.".into());
    }
    let now = now_ms();
    let (slug, user, ours, learned) = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let (slug, user) = fields_target(&conn, &game_id).map_err(err)??;
        if (slug.as_str(), user.as_str()) != (target.0.as_str(), target.1.as_str()) {
            log::info!("Backloggd: the page or account changed while the read waited.");
        }
        let ours = ours_platform(&conn, &game_id).map_err(err)?;
        let page = plan::page_url(&slug);
        if let Phase::NeedsYou(reason) = state.phase() {
            return Ok(unknown_fields(&page, ours, reason.message(), None));
        }
        let (at, _) = store::next_visit(&conn, now).map_err(err)?;
        let at = match store::change_wait(&conn, &slug, now).map_err(err)? {
            Some(until) => at.max(until),
            None => at,
        };
        if at > now {
            return Ok(unknown_fields(&page, ours, READ_WAIT, Some(at)));
        }
        store::record_visit(&conn, now).map_err(err)?;
        (slug, user, ours, store::date_format(&conn).map_err(err)?)
    };
    let page = plan::page_url(&slug);
    let generation = state.generation();
    {
        let mut inner = lock(&state.inner);
        inner.busy = true;
        inner.waiting = None;
        inner.refusal = None;
    }
    notify(&app);
    log::info!("Backloggd: reading the log of page {slug}.");
    let read = match driver::ensure(&app, false).await {
        Err(e) => Err(job::Outcome::Failed {
            message: "The Backloggd window could not be opened.",
            step: e,
            page: None,
        }),
        Ok(_) => {
            let host = driver::WindowHost {
                app: app.clone(),
                generation,
                plans: Vec::new(),
            };
            tokio::time::timeout(JOB_TIMEOUT, fill::read(&host, &slug, &user, learned))
                .await
                .unwrap_or(Err(job::Outcome::Failed {
                    message: "Backloggd took too long to answer.",
                    step: "timeout",
                    page: None,
                }))
        }
    };
    let refusal = lock(&state.inner).refusal.take();
    let read = match (read, refusal) {
        (_, Some(stop)) => Err(job::Outcome::Stopped(stop)),
        (read, None) => read,
    };
    let answer = {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let verdict = read_verdict(read.as_ref().err());
        if verdict.stop.is_some() {
            if let Err(e) = record_verdict(&conn, &verdict, now_ms()) {
                log::error!("Backloggd: could not store the pause: {e:#}");
            }
        }
        if let Some(reason) = verdict.need {
            state.set_phase(Phase::NeedsYou(reason), None);
        }
        match read {
            Ok(reading) => {
                keep_reading(&conn, &user, &game_id, &reading, false, now_ms());
                if let Err(e) = store::set_last_read(&conn, &game_id, now) {
                    log::error!("Backloggd: could not keep the time of the read: {e:#}");
                }
                BackloggdFields {
                    read: "read",
                    message: None,
                    wait_until: None,
                    logs: reading.logs,
                    log_id: reading.log_id.clone(),
                    current: reading.values.clone(),
                    fields: reading.states.clone(),
                    platforms: reading.platforms.clone(),
                    ours_platform: ours,
                    sync_sessions: reading.sync_sessions,
                    read_at: Some(now),
                    page: page.clone(),
                }
            }
            Err(job::Outcome::Needs(reason)) => unknown_fields(&page, ours, reason.message(), None),
            Err(job::Outcome::Stopped(_)) => {
                let until = store::pause(&conn, now_ms()).map(|p| p.until).ok();
                unknown_fields(&page, ours, READ_WAIT, until)
            }
            Err(job::Outcome::Failed { message, .. }) => unknown_fields(&page, ours, message, None),
            Err(_) => unknown_fields(&page, ours, READ_FAILED, None),
        }
    };
    let _ = store::end_visit(&app.state::<AppState>().db.lock(), now_ms());
    {
        let mut inner = lock(&state.inner);
        inner.busy = false;
    }
    driver::close(&app);
    notify(&app);
    wake(&app);
    Ok(answer)
}

#[tauri::command]
pub async fn backloggd_send_fields(
    app: AppHandle,
    game_id: String,
    values: fields::Values,
    shown: fields::Values,
    log_id: Option<String>,
) -> CmdResult<BackloggdStatus> {
    if matches!(
        app.state::<BackloggdState>().phase(),
        Phase::Disconnected | Phase::Connecting
    ) {
        return Err("Connect Backloggd first.".into());
    }
    fields::check_request(&values, &shown).map_err(str::to_string)?;
    if log_id
        .as_deref()
        .is_some_and(|id| id.is_empty() || id.len() > 12 || !id.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err("This log is not one of Backloggd's.".into());
    }
    {
        let app_state = app.state::<AppState>();
        let conn = app_state.db.lock();
        let (slug, user) = fields_target(&conn, &game_id).map_err(err)??;
        let id = store::queue_send(
            &conn,
            &user,
            &game_id,
            &slug,
            log_id.as_deref(),
            &values,
            &shown,
            now_ms(),
        )
        .map_err(err)?;
        log::info!(
            "Backloggd: send f{id} of {} field(s) queued for page {slug}.",
            values.fields().len()
        );
    }
    wake(&app);
    notify(&app);
    status_of(&app).map_err(err)
}

#[tauri::command]
pub async fn backloggd_cancel_fields(app: AppHandle, id: String) -> CmdResult<BackloggdStatus> {
    let id = send_id(&id)?;
    let change = store::cancel_send(&app.state::<AppState>().db.lock(), id).map_err(err)?;
    if let store::SendChange::Refused(why) = change {
        return Err(why.into());
    }
    notify(&app);
    status_of(&app).map_err(err)
}

/// The review as Backloggd had it when GameLobbies last read or sent it, kept on this PC.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackloggdReview {
    pub text: String,
    pub spoilers: bool,
    /// `read` when it was read from Backloggd, `sent` when GameLobbies sent it.
    pub source: &'static str,
    pub seen_at: i64,
    pub page: Option<String>,
}

#[tauri::command]
pub async fn backloggd_review(
    state: State<'_, AppState>,
    game_id: String,
) -> CmdResult<Option<BackloggdReview>> {
    let conn = state.db.lock();
    let Some((user, _)) = store::account(&conn)
        .map_err(err)?
        .current()
        .map(|(u, c)| (u.to_string(), c))
    else {
        return Ok(None);
    };
    let page = store::resolve_slug(&conn, &game_id)
        .map_err(err)?
        .map(|(slug, _)| plan::page_url(&slug));
    Ok(store::seen_review(&conn, &user, &game_id)
        .map_err(err)?
        .map(|r| BackloggdReview {
            text: r.text,
            spoilers: r.spoilers,
            source: r.source,
            seen_at: r.seen_at,
            page,
        }))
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
