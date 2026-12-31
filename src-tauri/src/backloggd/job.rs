//! One job: adds one day's minutes of one game to the user's Backloggd journal through the
//! site's own log editor. Written against [`Host`] (the window, the clock and the database
//! write that must come before saving), so the whole flow is tested against a simulated site.
//!
//! Order matters:
//! 1. the home page proves the session (signed in, Backloggd's own page, consent declined);
//! 2. the game page (following at most two links from an edition to its base game);
//! 3. the editor: the status is read before anything is clicked, and set to Playing only
//!    from no status, Backlog or Wishlist, with a control identified with certainty;
//! 4. the calendar is read as the editor opened it (the month of the last play), then stepped
//!    to the day; earlier plays are known before the day is clicked, so the unsaved entry a
//!    click on an empty day creates is never taken for one;
//! 5. the day dialog is opened by exactly one click, and only once the request that fills it
//!    has finished are its fields read (a late reply would overwrite them);
//! 6. the day's time from before and the new total are stored, only then is anything typed,
//!    and the log is saved with the editor's Save button (nothing reaches Backloggd before
//!    that click).

use super::plan::{self, FirstEvidence, NeedReason, Resolution, Status, Verdict};
use super::script::{self, Op, Point};
use serde_json::{json, Value};
use std::future::Future;

/// Poll step while waiting for the page.
pub const POLL_MS: u64 = 250;
/// How long a control may take to become clickable.
const CLICK_WAIT_MS: u64 = 8_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveError {
    Cancelled,
    /// The window or its web view failed ("the page did not load", ...).
    Window(&'static str),
}

/// What a job needs from the outside world.
pub trait Host: Sync {
    /// Runs one operation of the page script; its JSON result, unparsed.
    fn script(&self, op: Op, arg: Value)
        -> impl Future<Output = Result<String, DriveError>> + Send;
    /// A left click at a point of the viewport (ordinary input, as from the mouse).
    fn click(&self, at: Point) -> impl Future<Output = Result<(), DriveError>> + Send;
    /// Types text into the focused field (ordinary input).
    fn type_text(&self, text: String) -> impl Future<Output = Result<(), DriveError>> + Send;
    /// Loads a page and waits until it finished loading.
    fn navigate(&self, url: String) -> impl Future<Output = Result<(), DriveError>> + Send;
    /// The window shows a page on an allowed Backloggd host.
    fn on_allowed_host(&self) -> bool;
    fn sleep(&self, ms: u64) -> impl Future<Output = ()> + Send;
    /// Stores the attempt (the day's time before, the new total) before it is saved. An error
    /// stops the job before anything is saved.
    fn persist(&self, day: &str, before: i64, target: i64) -> Result<(), String>;
    /// Whether a day of the batch still owes what was planned (checked before its dialog is
    /// opened; a day that changed is left out).
    fn still_owed(&self, day: &str) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobInput {
    pub slug: String,
    pub day: String,
    /// Today, in the same local calendar.
    pub today: String,
    /// Minutes to add.
    pub add: i64,
    /// An earlier attempt whose outcome is not known: (before, target).
    pub pending: Option<(i64, i64)>,
    /// GameLobbies sent a day of this page for this account before.
    pub already_logged: bool,
    /// That day's status could not be set to Playing; it is tried again now.
    pub status_owed: bool,
    /// The game was played in the last 30 days, so its status may become Playing.
    pub playing_allowed: bool,
    /// The connected Backloggd account; any other one stops the job before it writes.
    pub user: String,
    /// More fresh days of the same page sent with the same save: (day, minutes to add).
    pub more: Vec<(String, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Saved: the day went from `before` to `target` minutes.
    Saved {
        before: i64,
        target: i64,
        first: bool,
        status_not_set: bool,
        page: String,
    },
    /// The earlier attempt was saved after all.
    AlreadyLogged {
        before: i64,
        target: i64,
        page: String,
    },
    /// The earlier attempt was read back as not saved, and nothing is left to send.
    NotSaved {
        before: i64,
        target: i64,
    },
    /// The day shows neither the time from before nor the new total.
    Check {
        page: String,
        observed: i64,
    },
    Needs(NeedReason),
    /// Stopped before saving; nothing reached Backloggd.
    Failed {
        message: &'static str,
        step: &'static str,
        page: Option<String>,
    },
    /// Save was clicked but not confirmed.
    Unknown {
        page: String,
    },
    /// The page is an edition or a moved page: the game is logged on this base page instead.
    /// Nothing was changed on Backloggd.
    Redirect {
        slug: String,
    },
    /// Cancelled before saving.
    Cancelled,
}

type Step<T> = Result<T, Outcome>;

fn stop(e: DriveError, step: &'static str, page: Option<&str>) -> Outcome {
    match e {
        DriveError::Cancelled => Outcome::Cancelled,
        DriveError::Window(message) => {
            log::info!("Backloggd: {step}: the window failed ({message}).");
            Outcome::Failed {
                message: "The Backloggd window stopped working.",
                step,
                page: page.map(str::to_string),
            }
        }
    }
}

fn failed(message: &'static str, step: &'static str, page: Option<&str>) -> Outcome {
    log::info!("Backloggd: {step}: {message}");
    Outcome::Failed {
        message,
        step,
        page: page.map(str::to_string),
    }
}

/// Polls of `ms` milliseconds.
fn polls(ms: u64) -> u64 {
    (ms / POLL_MS).max(1)
}

struct Ctx<'a, H: Host> {
    h: &'a H,
    page: Option<String>,
}

impl<H: Host> Ctx<'_, H> {
    async fn read<T>(
        &self,
        op: Op,
        arg: Value,
        parse: fn(&str) -> Result<T, script::ScriptError>,
        step: &'static str,
    ) -> Step<T> {
        let raw = self
            .h
            .script(op, arg)
            .await
            .map_err(|e| stop(e, step, self.page.as_deref()))?;
        parse(&raw).map_err(|e| {
            log::info!(
                "Backloggd: {step}: unusable page answer to {} ({e:?}).",
                op.name()
            );
            Outcome::Failed {
                message: "Backloggd's page did not look as expected.",
                step,
                page: self.page.clone(),
            }
        })
    }

    /// Clicks a named element of the page script; `false` when it is not there. The element
    /// must be the one on top at its centre, twice in a row (the page may still be moving).
    async fn click(&self, name: &str, day: Option<&str>, step: &'static str) -> Step<bool> {
        let mut arg = json!({ "name": name });
        if let Some(day) = day {
            arg["day"] = json!(day);
        }
        let Some(first) = self.read(Op::Rect, arg.clone(), script::rect, step).await? else {
            return Ok(false);
        };
        self.h.sleep(150).await;
        let again = self.read(Op::Rect, arg, script::rect, step).await?;
        match again {
            Some(at) if (at.x - first.x).abs() < 2.0 && (at.y - first.y).abs() < 2.0 => {
                self.h
                    .click(at)
                    .await
                    .map_err(|e| stop(e, step, self.page.as_deref()))?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn must_click(
        &self,
        name: &str,
        day: Option<&str>,
        step: &'static str,
        missing: &'static str,
    ) -> Step<()> {
        // The page may still be drawing or animating: a click that found no usable target was
        // not made, so trying again is safe. Not for Update: its fields were checked right
        // before, and a late reply could overwrite them meanwhile.
        let tries = if name == "update" {
            1
        } else {
            polls(CLICK_WAIT_MS)
        };
        for n in 0..tries {
            if n > 0 {
                self.h.sleep(POLL_MS).await;
            }
            if self.click(name, day, step).await? {
                return Ok(());
            }
        }
        let mut arg = json!({ "name": name });
        if let Some(day) = day {
            arg["day"] = json!(day);
        }
        let why = self.read(Op::Rect, arg, script::rect_reason, step).await?;
        log::info!(
            "Backloggd: {step}: {name} is {}.",
            why.as_deref().unwrap_or("still moving")
        );
        Err(failed(missing, step, self.page.as_deref()))
    }

    async fn probe(&self, step: &'static str) -> Step<script::ProbeResult> {
        let mut last = None;
        for _ in 0..polls(10_000) {
            let p = self.read(Op::Probe, json!({}), script::probe, step).await?;
            if p.complete {
                return Ok(p);
            }
            last = Some(p);
            self.h.sleep(POLL_MS).await;
        }
        last.ok_or_else(|| failed("Backloggd's page did not finish loading.", step, None))
    }

    /// Loads a page and checks that it is Backloggd's own (declining a consent dialog once).
    /// On the home page it also checks that the user is signed in, and returns the user.
    /// Returns the path that was loaded.
    async fn open(
        &self,
        url: &str,
        home: bool,
        step: &'static str,
    ) -> Step<(String, Option<String>)> {
        self.h
            .navigate(url.to_string())
            .await
            .map_err(|e| stop(e, step, self.page.as_deref()))?;
        // A consent dialog may appear about a second after the page loaded.
        self.h.sleep(1500).await;
        let mut declined = false;
        loop {
            let p = self.probe(step).await?;
            let on_host = self.h.on_allowed_host();
            log::info!(
                "Backloggd: {step} loaded ({}{}; Backloggd page: {}; consent: {:?}; visibility: {}).",
                if on_host { "backloggd.com" } else { "another site" },
                if on_host { plan::redact(&p.facts.path) } else { String::new() },
                p.facts.genuine,
                p.facts.consent,
                p.visible
            );
            match plan::verdict(on_host, &p.facts, home) {
                Verdict::Ready { user } => return Ok((p.facts.path, user)),
                Verdict::DeclineConsent if !declined => {
                    declined = true;
                    if !self.click("consentDecline", None, step).await? {
                        return Err(Outcome::Needs(NeedReason::Page));
                    }
                    log::info!("Backloggd: declined the consent dialog.");
                    self.h.sleep(1500).await;
                }
                Verdict::DeclineConsent => return Err(Outcome::Needs(NeedReason::Page)),
                Verdict::Needs(reason) => return Err(Outcome::Needs(reason)),
            }
        }
    }

    async fn editor(&self, step: &'static str) -> Step<script::Editor> {
        self.read(Op::Editor, json!({}), script::editor, step).await
    }

    async fn calendar(&self, day: &str, step: &'static str) -> Step<script::Calendar> {
        self.read(Op::Calendar, json!({ "day": day }), script::calendar, step)
            .await
    }

    /// The calendar once it stopped changing: two identical reads about 300 ms apart (a read
    /// taken while it renders could, for one, set Started wrongly).
    async fn settled_calendar(&self, day: &str, step: &'static str) -> Step<script::Calendar> {
        let mut last = self.calendar(day, step).await?;
        for _ in 0..12 {
            self.h.sleep(300).await;
            let now = self.calendar(day, step).await?;
            if now == last {
                return Ok(now);
            }
            last = now;
        }
        Err(failed(
            "Backloggd's calendar kept changing.",
            step,
            self.page.as_deref(),
        ))
    }

    async fn dialog(&self, step: &'static str) -> Step<script::Dialog> {
        self.read(Op::Dialog, json!({}), script::dialog, step).await
    }

    async fn log_structure(&self, why: &str) {
        match self
            .read(Op::Structure, json!({}), script::structure, "status")
            .await
        {
            Ok(lines) => {
                log::info!("Backloggd: {why}; the editor has {} controls:", lines.len());
                for line in lines {
                    log::info!("Backloggd: editor control {line}");
                }
            }
            Err(_) => log::info!("Backloggd: the editor's structure could not be read."),
        }
    }

    /// Types `value` into a day dialog field.
    async fn fill(&self, field: &str, value: String, step: &'static str) -> Step<()> {
        let cleared = self
            .read(Op::Clear, json!({ "field": field }), script::cleared, step)
            .await?;
        if !cleared.ok {
            return Err(failed(
                "A field of Backloggd's day dialog could not be used.",
                step,
                self.page.as_deref(),
            ));
        }
        self.h
            .type_text(value)
            .await
            .map_err(|e| stop(e, step, self.page.as_deref()))
    }
}

/// Runs a job: one day, or a batch of fresh days of one page saved together. Every day gets
/// its own outcome. A failure before the game's editor was reached is the lead day's; the
/// other days are left as they were (`Cancelled`), except for a page move or a need for the
/// user, which concern all of them.
pub async fn run<H: Host>(h: &H, job: &JobInput) -> Vec<(String, Outcome)> {
    match run_steps(h, job).await {
        Ok(list) => list,
        Err(outcome) => {
            let all = matches!(outcome, Outcome::Needs(_) | Outcome::Redirect { .. });
            std::iter::once(job.day.clone())
                .chain(job.more.iter().map(|(d, _)| d.clone()))
                .map(|d| {
                    let o = if all || d == job.day {
                        outcome.clone()
                    } else {
                        Outcome::Cancelled
                    };
                    (d, o)
                })
                .collect()
        }
    }
}

/// A stop inside the batch, before Save: the day where it happened gets the reason, the days
/// whose attempt was stored stay in flight (each is read back later), the others are left.
fn stopped(
    reason: Outcome,
    at: &str,
    stored: &[(String, i64, i64)],
    days: &[(String, i64)],
    page: &str,
) -> Vec<(String, Outcome)> {
    days.iter()
        .map(|(d, _)| {
            let o = if d == at {
                reason.clone()
            } else if reason == Outcome::Cancelled {
                Outcome::Cancelled
            } else if stored.iter().any(|(s, _, _)| s == d) {
                Outcome::Failed {
                    message: "The batch stopped before it was saved.",
                    step: "batch",
                    page: Some(page.to_string()),
                }
            } else {
                Outcome::Cancelled
            };
            (d.clone(), o)
        })
        .collect()
}

enum DayDone {
    /// A read-back settled the day (no save).
    Resolved(Outcome),
    /// The day was filled in and applied.
    Filled { before: i64, target: i64 },
}
async fn run_steps<H: Host>(h: &H, job: &JobInput) -> Step<Vec<(String, Outcome)>> {
    if !plan::valid_slug(&job.slug) || (job.add <= 0 && job.pending.is_none()) {
        return Err(failed("Nothing to send.", "start", None));
    }
    let mut ctx = Ctx { h, page: None };
    let (path, user) = ctx.open(plan::HOME, true, "home page").await?;
    if !plan::same_page("/", &path) {
        return Err(failed("Backloggd showed another page.", "home page", None));
    }
    // Signed in to another account: stop before anything is written.
    if user.as_deref() != Some(job.user.as_str()) {
        log::info!("Backloggd: signed in to another account than the connected one.");
        return Err(Outcome::Needs(NeedReason::OtherAccount));
    }

    // The game page; editions and merged games link to their base game (at most twice). A
    // page that leads elsewhere is not written to: the entry moves to that page first, so one
    // page and day never has two attempts in flight.
    let mut slug = job.slug.clone();
    let mut hops = 0;
    loop {
        let page = plan::page_url(&slug);
        ctx.page = Some(page.clone());
        let (loaded, _) = ctx.open(&page, false, "game page").await?;
        if !plan::same_page(&plan::page_path(&slug), &loaded) {
            match plan::slug_from_base_link(&loaded) {
                Some(moved) if hops < 2 && moved != slug => {
                    log::info!("Backloggd: the game page moved to {moved}.");
                    slug = moved;
                    hops += 1;
                    continue;
                }
                _ => {
                    return Err(failed(
                        "Backloggd showed another page than the game's.",
                        "game page",
                        Some(&page),
                    ))
                }
            }
        }
        let game = ctx
            .read(Op::Game, json!({}), script::game, "game page")
            .await?;
        if game.log_button {
            break;
        }
        match game.base_slugs.first() {
            Some(base) if hops < 2 && *base != slug => {
                log::info!("Backloggd: following the link to the base game ({base}).");
                slug = base.clone();
                hops += 1;
            }
            _ => {
                return Err(failed(
                    "Backloggd shows no log button on this game's page.",
                    "game page",
                    Some(&page),
                ))
            }
        }
    }
    if slug != job.slug {
        if job.pending.is_some() {
            return Err(failed(
                "The game's Backloggd page changed while a send was unconfirmed.",
                "game page",
                None,
            ));
        }
        return Err(Outcome::Redirect { slug });
    }
    let page = plan::page_url(&slug);
    let at = Some(page.as_str());

    // The editor, and the status before anything is changed.
    ctx.must_click(
        "logButton",
        None,
        "editor",
        "Backloggd's log button could not be clicked.",
    )
    .await?;
    // The site shows the editor's empty frame first and loads its contents afterwards: wait for
    // the contents, then for two identical reads.
    let mut frame = false;
    let mut last: Option<script::Editor> = None;
    let mut settled = None;
    for _ in 0..polls(25_000) {
        let e = ctx.editor("editor").await?;
        frame |= e.open;
        if e.filled && last.as_ref() == Some(&e) {
            settled = Some(e);
            break;
        }
        last = e.filled.then_some(e);
        h.sleep(400).await;
    }
    let Some(editor) = settled else {
        if frame {
            ctx.log_structure("the editor's contents did not load")
                .await;
            return Err(failed(
                "Backloggd's log editor opened but stayed empty.",
                "editor",
                at,
            ));
        }
        return Err(failed("Backloggd's log editor did not open.", "editor", at));
    };
    let status = plan::read_status(&editor.status);
    let mut evidence = FirstEvidence {
        already_logged: job.already_logged,
        status_owed: job.status_owed,
        status,
        playing_allowed: job.playing_allowed,
        started_on_empty: editor.started_on_empty,
        earlier_play: true,
    };
    let wanted = plan::first_plan(evidence, &editor.status);
    log::info!(
        "Backloggd: editor open (status: {status:?}; start date empty: {}; Playing control identified: {}).",
        editor.started_on_empty,
        plan::playing_identified(&editor.status)
    );
    let mut playing_failed = false;
    if wanted.set_playing {
        if ctx.click("playing", None, "status").await? {
            h.sleep(600).await;
            let after = ctx.editor("status").await?;
            playing_failed = plan::read_status(&after.status) != Status::Playing;
        } else {
            playing_failed = true;
        }
        log::info!("Backloggd: status set to Playing: {}.", !playing_failed);
    }

    // The calendar as the editor opened it (the month of the last play), then the day.
    ctx.must_click(
        "journalTab",
        None,
        "calendar",
        "Backloggd's journal tab could not be clicked.",
    )
    .await?;
    let mut ready = None;
    for _ in 0..polls(10_000) {
        let c = ctx.calendar(&job.day, "calendar").await?;
        if c.ready {
            ready = Some(c);
            break;
        }
        h.sleep(POLL_MS).await;
    }
    if ready.is_none() {
        return Err(failed(
            "Backloggd's journal calendar did not appear.",
            "calendar",
            at,
        ));
    }
    let first_view = ctx.settled_calendar(&job.day, "calendar").await?;
    let earlier = plan::earlier_play(
        &job.today,
        first_view.month.as_deref(),
        first_view.any_entry,
    );
    // The days, newest first: the calendar is walked back from today in one direction.
    let mut days: Vec<(String, i64)> = std::iter::once((job.day.clone(), job.add))
        .chain(job.more.iter().cloned())
        .collect();
    days.sort_by(|a, b| b.0.cmp(&a.0));
    days.dedup_by(|a, b| a.0 == b.0);
    if job.pending.is_some() && days.len() > 1 {
        return Err(failed("A read-back goes alone.", "start", at));
    }
    let earliest = days.last().map(|d| d.0.clone()).unwrap_or_default();
    let Some(back) = plan::months_back(&job.today, &earliest) else {
        return Err(failed(
            "That day is too far back for Backloggd's calendar.",
            "calendar",
            at,
        ));
    };
    ctx.must_click(
        "jumpToday",
        None,
        "calendar",
        "Backloggd's calendar could not be moved.",
    )
    .await?;
    h.sleep(600).await;
    let mut steps_left = back + 1;
    let mut stored: Vec<(String, i64, i64)> = Vec::new();
    let mut results: Vec<(String, Outcome)> = Vec::new();
    // The month shown, its entries from before the batch, and the batch days filled in it.
    let mut month: Option<(String, Vec<String>)> = None;
    let mut filled_here: Vec<String> = Vec::new();
    let mut plan = plan::first_plan(evidence, &editor.status);
    for (day, add) in &days {
        let mut view = None;
        loop {
            let c = match ctx.settled_calendar(day, "calendar").await {
                Ok(c) => c,
                Err(o) => return Ok(stopped(o, day, &stored, &days, &page)),
            };
            if c.target {
                view = Some(c);
                break;
            }
            if steps_left == 0 {
                break;
            }
            steps_left -= 1;
            if let Err(o) = ctx
                .must_click(
                    "monthPrev",
                    None,
                    "calendar",
                    "Backloggd's calendar could not be moved.",
                )
                .await
            {
                return Ok(stopped(o, day, &stored, &days, &page));
            }
            h.sleep(600).await;
        }
        let Some(view) = view else {
            let o = failed(
                "That day could not be found in Backloggd's calendar.",
                "calendar",
                at,
            );
            return Ok(stopped(o, day, &stored, &days, &page));
        };
        let this_month = day[..7].to_string();
        if month.as_ref().is_none_or(|(m, _)| *m != this_month) {
            month = Some((this_month, view.entry_days.clone()));
            filled_here.clear();
        }
        if *day == earliest {
            // Started goes on the earliest day only, from what the calendar showed before any
            // day of the batch was touched (batch days are all later than this one).
            evidence.earlier_play = earlier || view.earlier_entry;
            plan = plan::first_plan(evidence, &editor.status);
            plan.status_not_set |= playing_failed;
            if plan.status_not_set {
                ctx.log_structure("the Playing status control was not identified")
                    .await;
            }
        }
        // A day that changed since the job started (excluded, moved, sent) is left out
        // before its dialog is opened.
        if job.pending.is_none() && !h.still_owed(day) {
            log::info!("Backloggd: {day} changed meanwhile and is left out of the batch.");
            results.push((day.clone(), Outcome::Cancelled));
            continue;
        }
        let mut before_entries = month.as_ref().map(|(_, b)| b.clone()).unwrap_or_default();
        before_entries.extend(filled_here.iter().cloned());
        let first = plan.first && *day == earliest;
        match fill_day(&ctx, h, job, day, *add, &view, &before_entries, first).await {
            Ok(DayDone::Resolved(o)) => return Ok(vec![(day.clone(), o)]),
            Ok(DayDone::Filled { before, target }) => {
                stored.push((day.clone(), before, target));
                filled_here.push(day.clone());
            }
            Err(o) => return Ok(stopped(o, day, &stored, &days, &page)),
        }
    }
    if stored.is_empty() {
        return Ok(results);
    }
    log::info!("Backloggd: {} day(s) filled in; saving.", stored.len());

    // Adding the days may have changed the status switches: say what is really saved.
    let now = match ctx.editor("save").await {
        Ok(e) => e,
        Err(o) => return Ok(stopped(o, &earliest, &stored, &days, &page)),
    };
    let final_status = plan::read_status(&now.status);
    log::info!("Backloggd: status before saving: {final_status:?}.");
    if wanted.set_playing && !now.status.active.iter().any(|w| w == "playing") {
        plan.status_not_set = true;
    }
    // The status is told on the earliest day that is saved.
    let told = stored
        .iter()
        .map(|(d, _, _)| d.clone())
        .min()
        .unwrap_or_default();
    let unknown = |results: &mut Vec<(String, Outcome)>| {
        for (d, _, _) in &stored {
            results.push((d.clone(), Outcome::Unknown { page: page.clone() }));
        }
        std::mem::take(results)
    };

    // Save. From the click on, the outcome is only known once the editor closed; each day is
    // read back on its own when it isn't.
    let mut clicked = false;
    for _ in 0..polls(CLICK_WAIT_MS) {
        match ctx.click("save", None, "save").await {
            Ok(true) => {
                clicked = true;
                break;
            }
            Ok(false) => h.sleep(POLL_MS).await,
            Err(_) => return Ok(unknown(&mut results)),
        }
    }
    if !clicked {
        if let Ok(why) = ctx
            .read(
                Op::Rect,
                json!({ "name": "save" }),
                script::rect_reason,
                "save",
            )
            .await
        {
            log::info!(
                "Backloggd: save: save is {}.",
                why.as_deref().unwrap_or("still moving")
            );
        }
        let o = failed("Backloggd's save button could not be clicked.", "save", at);
        // Nothing was saved: every stored day stays in flight and is read back later.
        for (d, _, _) in &stored {
            results.push((d.clone(), o.clone()));
        }
        return Ok(results);
    }
    for _ in 0..polls(20_000) {
        h.sleep(POLL_MS).await;
        match ctx.editor("save").await {
            Ok(e) if !e.open => {
                log::info!("Backloggd: saved.");
                for (d, before, target) in &stored {
                    let earliest_saved = *d == told;
                    results.push((
                        d.clone(),
                        Outcome::Saved {
                            before: *before,
                            target: *target,
                            first: plan.first && *d == earliest,
                            status_not_set: plan.status_not_set && earliest_saved,
                            page: page.clone(),
                        },
                    ));
                }
                return Ok(results);
            }
            Ok(_) => {}
            Err(_) => return Ok(unknown(&mut results)),
        }
    }
    log::info!(
        "Backloggd: the editor did not close after saving; the result is checked next time."
    );
    Ok(unknown(&mut results))
}

/// One day of a job, in the month shown: its dialog is opened by exactly one click, its time
/// read once the request that fills it has finished, an earlier attempt settled from it, the new
/// total stored before anything is typed, then filled in, applied, and checked against the
/// calendar of the month (the entries from before, the batch days so far and this day).
#[allow(clippy::too_many_arguments)]
async fn fill_day<H: Host>(
    ctx: &Ctx<'_, H>,
    h: &H,
    job: &JobInput,
    day: &str,
    add: i64,
    view: &script::Calendar,
    entries_before: &[String],
    first: bool,
) -> Step<DayDone> {
    let at = ctx.page.as_deref();
    if !ctx
        .read(Op::Watch, json!({}), script::watch, "day")
        .await?
        .ok
    {
        return Err(failed(
            "Backloggd's day dialog can't be followed in this window.",
            "day",
            at,
        ));
    }
    if !view.target_entry {
        // An empty day: the first click only creates an unsaved entry.
        ctx.must_click("day", Some(day), "day", "The day could not be clicked.")
            .await?;
        let mut created = false;
        for _ in 0..polls(5_000) {
            if ctx.calendar(day, "day").await?.target_entry {
                created = true;
                break;
            }
            h.sleep(POLL_MS).await;
        }
        if !created {
            return Err(failed(
                "Backloggd did not add the day to the calendar.",
                "day",
                at,
            ));
        }
        // The site ignores a second click within about 200 ms.
        h.sleep(450).await;
    }
    // The baseline is taken right before the opening click.
    let watch = ctx.read(Op::Watch, json!({}), script::watch, "day").await?;
    ctx.must_click("day", Some(day), "day", "The day could not be clicked.")
        .await?;
    let mut shown = None;
    for _ in 0..polls(20_000) {
        let d = ctx.dialog("day").await?;
        if d.open && d.loads > watch.loads {
            shown = Some(d);
            break;
        }
        h.sleep(POLL_MS).await;
    }
    if shown.is_none() {
        // Never a second click: a late reply would overwrite what is typed.
        return Err(failed("Backloggd's day dialog did not open.", "day", at));
    }
    h.sleep(500).await;
    let first_read = ctx.dialog("day").await?;
    h.sleep(300).await;
    let dialog = ctx.dialog("day").await?;
    let observed = match (first_read.total, dialog.total) {
        (Some(a), Some(b)) if a == b && dialog.open => a,
        _ => {
            return Err(failed(
                "Backloggd's day dialog did not show a usable time.",
                "day",
                at,
            ))
        }
    };
    let page = ctx.page.clone().unwrap_or_default();

    // An earlier attempt with an unknown outcome is settled first.
    if let Some((before, target)) = job.pending {
        match plan::resolve(before, target, observed) {
            Resolution::Done => {
                log::info!("Backloggd: the earlier attempt was saved after all.");
                return Ok(DayDone::Resolved(Outcome::AlreadyLogged {
                    before,
                    target,
                    page,
                }));
            }
            Resolution::Check => {
                log::info!("Backloggd: the day shows neither the time from before nor the new total; asking the user.");
                return Ok(DayDone::Resolved(Outcome::Check { page, observed }));
            }
            Resolution::Retry => {
                log::info!("Backloggd: the earlier attempt was not saved; sending again.")
            }
        }
    }
    if add <= 0 {
        return match job.pending {
            // Proven not saved, and nothing is owed any more: the attempt is let go.
            Some((before, target)) => Ok(DayDone::Resolved(Outcome::NotSaved { before, target })),
            None => Err(failed("Nothing to send.", "day", at)),
        };
    }
    let before = observed;
    let target = observed + add;
    if target > 9999 * 60 {
        return Err(failed(
            "The day's time would be too long for Backloggd.",
            "day",
            at,
        ));
    }
    h.persist(day, before, target).map_err(|e| {
        log::error!("Backloggd: could not store the attempt: {e}");
        Outcome::Failed {
            message: "GameLobbies could not store the attempt.",
            step: "day",
            page: Some(page.clone()),
        }
    })?;
    let (hours, minutes) = plan::fields_for(target);
    ctx.fill("hours", hours, "day").await?;
    ctx.fill("minutes", minutes, "day").await?;
    let filled = ctx.dialog("day").await?;
    if filled.total != Some(target) {
        return Err(failed(
            "Backloggd's day dialog did not take the new time.",
            "day",
            at,
        ));
    }
    if plan::mark_started(first, filled.start) {
        ctx.must_click(
            "startLabel",
            None,
            "day",
            "The Started switch could not be clicked.",
        )
        .await?;
        h.sleep(400).await;
        let checked = ctx.dialog("day").await?.start.checked;
        log::info!("Backloggd: day marked as started: {checked}.");
    }
    // No late reply may have arrived since the time was read: it would have overwritten it.
    let last = ctx.dialog("day").await?;
    if last.loads != dialog.loads || last.total != Some(target) || !last.open {
        return Err(failed(
            "Backloggd's day dialog changed while it was filled in.",
            "day",
            at,
        ));
    }
    ctx.must_click(
        "update",
        None,
        "day",
        "Backloggd's day dialog could not be applied.",
    )
    .await?;
    let mut closed = false;
    for _ in 0..polls(10_000) {
        if !ctx.dialog("day").await?.open {
            closed = true;
            break;
        }
        h.sleep(POLL_MS).await;
    }
    if !closed {
        return Err(failed("Backloggd's day dialog did not close.", "day", at));
    }
    // The dialog says nothing reliable about its day: the month must now show exactly the
    // entries from before, the batch days filled in so far, and this day.
    let expected = |c: &script::Calendar| {
        c.target_entry && plan::entries_as_expected(entries_before, &c.entry_days, day)
    };
    let mut after = ctx.calendar(day, "day").await?;
    for _ in 0..polls(3_000) {
        if expected(&after) {
            break;
        }
        h.sleep(POLL_MS).await;
        after = ctx.calendar(day, "day").await?;
    }
    if !expected(&after) {
        // Fail only once the calendar settled on something else.
        let settled = ctx.settled_calendar(day, "day").await?;
        if !expected(&settled) {
            let (missing, extra) =
                plan::entries_difference(entries_before, &settled.entry_days, day);
            log::info!(
                "Backloggd: after the day dialog the calendar lacks {missing:?} and has {extra:?} more than expected."
            );
            return Err(failed(
                "The time did not show up on the right day; nothing was saved.",
                "day",
                at,
            ));
        }
    }
    Ok(DayDone::Filled { before, target })
}
