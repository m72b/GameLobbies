// Reads a game's Backloggd log and fills in the fields the user ticked, through the site's own log
// editor, written against `Host` so it is tested against a simulated site.
// Backloggd saves some controls (rating, status) the moment they are clicked, even if the editor is
// closed without saving, so from the first change of any kind a send counts as possibly public.
// The order is load bearing:
// - Before any change: the session is proven, the log is the one the window showed, every ticked
//   control and Save exist (checked without clicking). Only a stop here means nothing was sent.
// - `committing` is stored before the first change; after it, a stop is never "not sent".
// - Typed fields first (dates, platform, hours, review text), all read back, then the controls that
//   save at once (mastered, spoilers, rating) and the status last. Each is re-read right before its
//   click and clicked at most once; a mismatch stops all clicking and nothing is undone.
// - Save only if everything reads back right. Then the page is reloaded up to three times, and only
//   a field Backloggd shows with its new value counts as sent.

use super::fields::{
    self, DateFormat, DateRead, Decision, Field, FieldOutcome, FieldResult, Reading, StatusStep,
    Value, Values,
};
use super::job::{self, polls, Ctx, Host, Outcome, Step, POLL_MS};
use super::plan::{self, NeedReason, Status, Verdict};
use super::script::{self, Op};
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FillInput {
    pub slug: String,
    pub user: String,
    pub values: Values,
    pub shown: Values,
    pub log_id: Option<String>,
    pub learned: Option<DateFormat>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub results: Vec<FieldResult>,
    /// A change of some kind was made on Backloggd's form.
    pub committed: bool,
    /// Save was clicked.
    pub saved: bool,
    /// Why the send stopped, if it did.
    pub stop: Option<Outcome>,
    /// What Backloggd showed before any change, or after a reload: never the filled-in editor.
    pub reading: Option<Reading>,
    pub learned: Option<DateFormat>,
    pub forget_format: bool,
}

pub const NOTHING_SENT: &str = "Nothing was sent.";
pub const NOT_REACHED: &str = "GameLobbies stopped before it got to this field.";
pub const MAY_HAVE: &str =
    "This may have reached Backloggd. Open Log to Backloggd to see what it shows.";
pub const NOT_YET: &str =
    "Backloggd still shows the old value. It can take a moment: open Log to Backloggd later.";
pub const NOT_KEPT: &str =
    "GameLobbies didn't save, so Backloggd probably didn't keep this. Open Log to Backloggd to see what it shows.";
pub const OTHER_VALUE: &str = "Backloggd shows another value.";
pub const UNREAD: &str = "Backloggd could not be read again after the send.";
pub const BY_ITSELF: &str = "Backloggd changed it by itself while the send ran.";
pub const SAVE_MISSING: &str = "Backloggd's save button could not be found, so nothing was sent.";
const STATUS_WINDOW: &str = "Backloggd's status window did not open.";
const UNCLEAR_BACK: &str =
    "Backloggd did not show the date in a way GameLobbies can read for certain.";
/// After the last change, Backloggd is read again after about 5, 15 and 30 seconds.
pub const CHECK_WAITS_MS: [u64; 3] = [5_000, 10_000, 15_000];

async fn open_editor<H: Host>(ctx: &mut Ctx<'_, H>, slug: &str, user: &str) -> Step<()> {
    if !plan::valid_slug(slug) {
        return Err(job::failed("Nothing to send.", "start", None));
    }
    let (path, seen) = ctx.open(plan::HOME, true, "home page").await?;
    if !plan::same_page("/", &path) {
        log::info!("Backloggd: the home page showed another page.");
        return Err(Outcome::Stopped(plan::Stop::Page));
    }
    if seen.as_deref() != Some(user) {
        log::info!("Backloggd: signed in to another account than the connected one.");
        return Err(Outcome::Needs(NeedReason::OtherAccount));
    }
    ctx.page = Some(plan::page_url(slug));
    open_game(ctx, "game page").await
}

/// Loads the game's page (a full page load) and opens its log. A moved page, or an edition's page
/// without a log button, is followed to the base game as automatic logging does (at most twice,
/// and only to pages on Backloggd's own game paths); `ctx.page` becomes the page the log is on.
async fn open_game<H: Host>(ctx: &mut Ctx<'_, H>, step: &'static str) -> Step<()> {
    let start = ctx.page.clone().unwrap_or_default();
    let mut slug = start
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let mut hops = 0;
    loop {
        let page = plan::page_url(&slug);
        ctx.page = Some(page.clone());
        let (loaded, _) = ctx.open(&page, false, step).await?;
        if !plan::same_page(&plan::page_path(&slug), &loaded) {
            match plan::slug_from_base_link(&loaded) {
                Some(moved) if hops < 2 && moved != slug => {
                    log::info!("Backloggd: the game page moved to {moved}.");
                    slug = moved;
                    hops += 1;
                    continue;
                }
                _ => {
                    return Err(job::failed(
                        "Backloggd showed another page than the game's.",
                        step,
                        Some(&page),
                    ))
                }
            }
        }
        let game = ctx.read(Op::Game, json!({}), script::game, step).await?;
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
                return Err(job::failed(
                    "Backloggd shows no log button on this game's page.",
                    step,
                    Some(&page),
                ))
            }
        }
    }
    open_log(ctx).await
}
async fn open_log<H: Host>(ctx: &Ctx<'_, H>) -> Step<()> {
    let at = ctx.page.clone();
    ctx.must_click(
        "logButton",
        None,
        "editor",
        "Backloggd's log button could not be clicked.",
    )
    .await?;
    let mut last: Option<script::Editor> = None;
    let mut frame = false;
    for _ in 0..polls(25_000) {
        let e = ctx.editor("editor").await?;
        frame |= e.open;
        if e.filled && last.as_ref() == Some(&e) {
            return Ok(());
        }
        last = e.filled.then_some(e);
        ctx.h.sleep(400).await;
    }
    if frame {
        ctx.log_structure("the editor's contents did not load")
            .await;
        return Err(job::failed(
            "Backloggd's log editor opened but stayed empty.",
            "editor",
            at.as_deref(),
        ));
    }
    Err(job::failed(
        "Backloggd's log editor did not open.",
        "editor",
        at.as_deref(),
    ))
}

async fn raw<H: Host>(ctx: &Ctx<'_, H>, step: &'static str) -> Step<script::PageFields> {
    ctx.read(Op::Fields, json!({}), script::fields, step).await
}

/// The date format the page confirmed before the first change holds for the whole visit, so a day
/// typed over the page's only unambiguous date still reads back. Only the first read checks it.
fn interpret(page: &script::PageFields, learned: Option<DateFormat>, step: &str) -> Reading {
    fields::interpret_with(page, learned, step != "read")
}

/// The editor read until two looks in a row agree.
async fn settled<H: Host>(
    ctx: &Ctx<'_, H>,
    learned: Option<DateFormat>,
    step: &'static str,
) -> Step<Reading> {
    let mut last = raw(ctx, step).await?;
    for _ in 0..12 {
        ctx.h.sleep(300).await;
        let now = raw(ctx, step).await?;
        if now == last {
            if !now.open || !now.main {
                return Err(lost_editor(ctx).await);
            }
            return Ok(interpret(&now, learned, step));
        }
        last = now;
    }
    Err(job::failed(
        "Backloggd's log editor kept changing.",
        step,
        ctx.page.as_deref(),
    ))
}

/// One look at the editor.
async fn look<H: Host>(ctx: &Ctx<'_, H>, learned: Option<DateFormat>) -> Step<Reading> {
    let page = raw(ctx, "fill").await?;
    if !page.open || !page.main {
        return Err(lost_editor(ctx).await);
    }
    Ok(interpret(&page, learned, "fill"))
}

/// The editor is gone: a sign-in page or a check, or only a closed editor.
async fn lost_editor<H: Host>(ctx: &Ctx<'_, H>) -> Outcome {
    let probe = match ctx.probe("editor").await {
        Ok(p) => p,
        Err(o) => return o,
    };
    match plan::verdict(ctx.h.on_allowed_host(), &probe.facts, false) {
        Verdict::Needs(reason) => Outcome::Needs(reason),
        Verdict::DeclineConsent => Outcome::Needs(NeedReason::Page),
        Verdict::Ready { .. } => job::failed(
            "Backloggd's log editor closed while it was filled in.",
            "editor",
            ctx.page.as_deref(),
        ),
    }
}

/// Opens the game's log and reads its fields, changing nothing.
pub async fn read<H: Host>(
    h: &H,
    slug: &str,
    user: &str,
    learned: Option<DateFormat>,
) -> Result<Reading, Outcome> {
    let mut ctx = Ctx { h, page: None };
    open_editor(&mut ctx, slug, user).await?;
    let reading = settled(&ctx, learned, "read").await?;
    log::info!(
        "Backloggd: log read ({} log(s); {} of {} fields can be filled in).",
        reading
            .logs
            .map_or_else(|| "unknown".to_string(), |n| n.to_string()),
        reading.states.iter().filter(|s| s.can_set).count(),
        reading.states.len()
    );
    Ok(reading)
}

fn result(field: Field, outcome: FieldOutcome, reason: Option<&str>) -> FieldResult {
    FieldResult {
        field,
        outcome,
        reason: reason.map(str::to_string),
        seen: None,
    }
}

fn matches(field: Field, target: &Value, now: &Reading) -> bool {
    match (now.values.get(field), target) {
        (Some(Value::Review(a)), Value::Review(b)) => {
            a.text == fields::review_text(&b.text) && a.spoilers == b.spoilers
        }
        (Some(v), t) => v == *t,
        (None, _) => false,
    }
}

fn review_text_matches(target: &Value, now: &Reading) -> bool {
    match (target, &now.values.review) {
        (Value::Review(goal), Some(seen)) => seen.text == fields::review_text(&goal.text),
        _ => false,
    }
}

/// Fields filled in by typing or the platform menu; the rest save when clicked.
const TYPED: [Field; 6] = [
    Field::StartedOn,
    Field::FinishedOn,
    Field::Platform,
    Field::TimePlayed,
    Field::TimeToFinish,
    Field::Review,
];

/// Whether the control a field needs first is there and clickable, checked without clicking.
async fn usable<H: Host>(
    ctx: &Ctx<'_, H>,
    field: Field,
    target: &Value,
    before: &Reading,
) -> Step<bool> {
    let rect = |arg: serde_json::Value| async move {
        Ok::<_, Outcome>(
            ctx.read(Op::Rect, arg, script::rect, "check")
                .await?
                .is_some(),
        )
    };
    match (field, target) {
        (Field::Status, Value::Word(word)) => {
            let (Some(read), Some(goal)) = (before.status, Status::of_word(word)) else {
                return Ok(false);
            };
            match fields::status_steps(read, goal)
                .ok()
                .and_then(|s| s.first().copied())
            {
                Some(StatusStep::PlayType(_)) => rect(json!({ "name": "statusSelector" })).await,
                Some(StatusStep::Toggle(word)) => {
                    rect(json!({ "name": "toggle", "word": word })).await
                }
                None => Ok(false),
            }
        }
        (Field::Rating, Value::Number(n)) => rect(json!({ "name": "rating", "n": n })).await,
        (Field::Platform, _) => rect(json!({ "name": "platformToggle" })).await,
        (Field::Mastered, _) => rect(json!({ "name": "mastered" })).await,
        (Field::TimePlayed | Field::TimeToFinish, _) if !before.tracking_open => {
            rect(json!({ "name": "tracking" })).await
        }
        (Field::Review, Value::Review(goal)) => {
            let spoilers = before.values.review.as_ref().map(|r| r.spoilers);
            if spoilers != Some(goal.spoilers) {
                rect(json!({ "name": "spoilers" })).await
            } else {
                Ok(true)
            }
        }
        _ => Ok(true),
    }
}

/// Fills in ticked fields and saves them once. `committing` stores, before the first change, that
/// the send may reach Backloggd from now on; if it fails, nothing is changed.
pub async fn send<H: Host>(
    h: &H,
    input: &FillInput,
    committing: &(dyn Fn() -> Result<(), String> + Sync),
) -> Sent {
    let ticked = input.values.fields();
    let early = |o: Outcome| Sent {
        results: ticked
            .iter()
            .map(|f| result(*f, FieldOutcome::NotSent, Some(NOTHING_SENT)))
            .collect(),
        committed: false,
        saved: false,
        stop: Some(o),
        reading: None,
        learned: input.learned,
        forget_format: false,
    };
    let mut ctx = Ctx { h, page: None };
    if let Err(o) = open_editor(&mut ctx, &input.slug, &input.user).await {
        return early(o);
    }
    let before = match settled(&ctx, input.learned, "read").await {
        Ok(r) => r,
        Err(o) => return early(o),
    };
    let learned = before.learned;
    let mut out = Sent {
        results: Vec::new(),
        committed: false,
        saved: false,
        stop: None,
        reading: Some(before.clone()),
        learned,
        forget_format: before.forget_format,
    };
    let whole = match before.logs {
        None => Some(fields::NO_LOGS),
        Some(n) if n > 1 => Some(fields::MANY_LOGS),
        _ if input.log_id.is_some() && before.log_id != input.log_id => {
            Some("The log on Backloggd changed after the window was opened.")
        }
        _ => None,
    };
    if let Some(reason) = whole {
        log::info!("Backloggd: nothing is filled in ({reason})");
        out.results = ticked
            .iter()
            .map(|f| result(*f, FieldOutcome::Skipped, Some(reason)))
            .collect();
        return out;
    }

    let mut plan: Vec<(Field, Value)> = Vec::new();
    for field in &ticked {
        let target = input
            .values
            .get(*field)
            .expect("a ticked field has a value");
        let shown = input.shown.get(*field);
        match fields::decide(*field, &target, shown.as_ref(), &before) {
            Decision::Same => out.results.push(result(*field, FieldOutcome::Same, None)),
            Decision::Skip(reason) => {
                log::info!("Backloggd: {} is left alone ({reason})", field.key());
                out.results
                    .push(result(*field, FieldOutcome::Skipped, Some(reason)));
            }
            Decision::Fill => plan.push((*field, target)),
        }
    }
    let mut ready = Vec::new();
    for (field, target) in plan {
        match usable(&ctx, field, &target, &before).await {
            Ok(true) => ready.push((field, target)),
            Ok(false) => {
                log::info!("Backloggd: {} has no usable control.", field.key());
                out.results.push(result(
                    field,
                    FieldOutcome::Skipped,
                    Some(fields::NO_CONTROL),
                ));
            }
            Err(o) => {
                let mut sent = early(o);
                let rest: Vec<FieldResult> = ticked
                    .iter()
                    .filter(|f| !out.results.iter().any(|r| r.field == **f))
                    .map(|f| result(*f, FieldOutcome::NotSent, Some(NOTHING_SENT)))
                    .collect();
                sent.results = out.results;
                sent.results.extend(rest);
                return sent;
            }
        }
    }
    let plan = ready;
    if plan.is_empty() {
        return out;
    }
    let not_sent = |out: &mut Sent, reason: &str| {
        for (field, _) in &plan {
            out.results
                .push(result(*field, FieldOutcome::NotSent, Some(reason)));
        }
    };
    match ctx
        .read(
            Op::Rect,
            json!({ "name": "save" }),
            script::rect_reason,
            "check",
        )
        .await
    {
        Ok(None) => {}
        Ok(Some(why)) => {
            log::info!("Backloggd: save is {why}; nothing is changed.");
            not_sent(&mut out, SAVE_MISSING);
            return out;
        }
        Err(o) => {
            not_sent(&mut out, NOTHING_SENT);
            out.stop = Some(o);
            return out;
        }
    }
    if let Err(e) = committing() {
        log::error!("Backloggd: could not store the send before changing anything: {e}");
        not_sent(&mut out, "GameLobbies could not store the send.");
        return out;
    }
    out.committed = true;

    let mut touched: Vec<Field> = Vec::new();
    let changed = apply(&ctx, &plan, &before, learned, &mut touched).await;
    let mismatch = match changed {
        Err(o) => {
            for (field, _) in &plan {
                out.results.push(if touched.contains(field) {
                    result(*field, FieldOutcome::NotConfirmed, Some(MAY_HAVE))
                } else {
                    result(*field, FieldOutcome::NotSent, Some(NOT_REACHED))
                });
            }
            out.stop = Some(o);
            return out;
        }
        Ok(m) => m,
    };
    if let Some((field, reason)) = mismatch {
        log::info!(
            "Backloggd: {} did not take ({reason}); nothing more is clicked and nothing is saved.",
            field.key()
        );
    } else {
        match press(&ctx, json!({ "name": "save" })).await {
            Ok(true) => out.saved = true,
            Ok(false) => log::info!("Backloggd: the save button could not be clicked."),
            Err(o) => {
                for (field, _) in &plan {
                    out.results
                        .push(result(*field, FieldOutcome::NotConfirmed, Some(MAY_HAVE)));
                }
                out.stop = Some(o);
                return out;
            }
        }
        if out.saved {
            for _ in 0..polls(20_000) {
                h.sleep(POLL_MS).await;
                match ctx.editor("save").await {
                    Ok(e) if !e.open => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }

    let (after, stop) = verify(&mut ctx, &plan, learned).await;
    out.stop = stop;
    for (field, target) in &plan {
        out.results.push(judge(
            *field,
            target,
            &before,
            after.as_ref(),
            touched.contains(field),
            out.saved,
        ));
    }
    if let Some(after) = &after {
        for r in out
            .results
            .iter_mut()
            .filter(|r| r.outcome == FieldOutcome::Same)
        {
            let target = input
                .values
                .get(r.field)
                .expect("a ticked field has a value");
            if let Some(now) = after
                .values
                .get(r.field)
                .filter(|_| !matches(r.field, &target, after))
            {
                log::info!("Backloggd: {} changed by itself.", r.field.key());
                r.outcome = FieldOutcome::Check;
                r.reason = Some(BY_ITSELF.into());
                r.seen = Some(Values::one(r.field, now));
            }
        }
        for field in Field::ALL {
            if ticked.contains(&field) {
                continue;
            }
            let (old, now) = (before.values.get(field), after.values.get(field));
            if let (Some(old), Some(now)) = (old, now) {
                if old != now {
                    log::info!("Backloggd: {} changed by itself.", field.key());
                    let mut r = result(field, FieldOutcome::ByItself, Some(BY_ITSELF));
                    r.seen = Some(Values::one(field, now));
                    out.results.push(r);
                }
            }
        }
        out.learned = after.learned.or(learned);
        out.forget_format |= after.forget_format;
        out.reading = Some(after.clone());
    }
    log::info!(
        "Backloggd: {} of {} field(s) seen with their new value.",
        out.results
            .iter()
            .filter(|r| r.outcome == FieldOutcome::Sent)
            .count(),
        plan.len()
    );
    out
}

fn judge(
    field: Field,
    target: &Value,
    before: &Reading,
    after: Option<&Reading>,
    touched: bool,
    saved: bool,
) -> FieldResult {
    let Some(after) = after else {
        return if touched {
            result(field, FieldOutcome::NotConfirmed, Some(UNREAD))
        } else {
            result(field, FieldOutcome::NotSent, Some(NOT_REACHED))
        };
    };
    if matches(field, target, after) {
        return result(field, FieldOutcome::Sent, None);
    }
    if !touched {
        return result(field, FieldOutcome::NotSent, Some(NOT_REACHED));
    }
    match after.values.get(field) {
        None => result(
            field,
            FieldOutcome::NotConfirmed,
            Some(after.state(field).and_then(|s| s.reason).unwrap_or(UNREAD)),
        ),
        Some(now) if Some(&now) == before.values.get(field).as_ref() => {
            let reason = if TYPED.contains(&field) && !saved {
                NOT_KEPT
            } else {
                NOT_YET
            };
            result(field, FieldOutcome::NotConfirmed, Some(reason))
        }
        Some(now) => {
            let mut r = result(field, FieldOutcome::Check, Some(OTHER_VALUE));
            r.seen = Some(Values::one(field, now));
            r
        }
    }
}

/// Reloads the game's page about 5, 15 and 30 seconds after the last change, until every field
/// shows its new value. Only the log button is clicked.
async fn verify<H: Host>(
    ctx: &mut Ctx<'_, H>,
    plan: &[(Field, Value)],
    learned: Option<DateFormat>,
) -> (Option<Reading>, Option<Outcome>) {
    let mut last = None;
    for wait in CHECK_WAITS_MS {
        ctx.h.sleep(wait).await;
        let reading = match open_game(ctx, "check").await {
            Ok(()) => settled(ctx, learned, "check").await,
            Err(o) => Err(o),
        };
        match reading {
            Ok(r) => {
                let all = plan.iter().all(|(f, t)| matches(*f, t, &r));
                last = Some(r);
                if all {
                    break;
                }
            }
            Err(o) => return (last, Some(o)),
        }
    }
    (last, None)
}

/// Makes the changes, in the order that keeps a wrong value out of what saves at once. Returns the
/// field that didn't take, if one didn't; after that nothing more is clicked.
async fn apply<H: Host>(
    ctx: &Ctx<'_, H>,
    plan: &[(Field, Value)],
    before: &Reading,
    learned: Option<DateFormat>,
    touched: &mut Vec<Field>,
) -> Step<Option<(Field, &'static str)>> {
    let goal = |field: Field| plan.iter().find(|(f, _)| *f == field).map(|(_, v)| v);
    let mut current = before.clone();
    for field in TYPED {
        let Some(target) = goal(field) else {
            continue;
        };
        if field == Field::Review {
            if review_text_matches(target, &current) {
                continue;
            }
            touched.push(field);
            let Value::Review(review) = target else {
                continue;
            };
            let text = fields::review_text(&review.text);
            if !type_into(ctx, "review", text).await? || !leave(ctx, "review").await? {
                return Ok(Some((field, fields::NO_CONTROL)));
            }
            match until(ctx, learned, 3_000, |r| review_text_matches(target, r)).await? {
                Some(now) => current = now,
                None => return Ok(Some((field, fields::NOT_TAKEN))),
            }
            continue;
        }
        touched.push(field);
        match fill(ctx, field, target, &current, learned).await? {
            Err(reason) => return Ok(Some((field, reason))),
            Ok(now) => current = now,
        }
    }
    let back = settled(ctx, learned, "fill").await?;
    for field in TYPED {
        let Some(target) = goal(field) else {
            continue;
        };
        let ok = if field == Field::Review {
            review_text_matches(target, &back)
        } else {
            matches(field, target, &back)
        };
        if !ok {
            return Ok(Some((field, fields::NOT_TAKEN)));
        }
    }
    if let Some(other) = changed_by_itself(before, &back, touched, false) {
        return Ok(Some((other, BY_ITSELF)));
    }

    for (field, name) in [
        (Field::Mastered, "mastered"),
        (Field::Review, "spoilers"),
        (Field::Rating, "rating"),
    ] {
        let Some(target) = goal(field) else {
            continue;
        };
        let now = look(ctx, learned).await?;
        let done = |r: &Reading| match (field, target) {
            (Field::Review, Value::Review(goal)) => r
                .values
                .review
                .as_ref()
                .is_some_and(|v| v.spoilers == goal.spoilers),
            _ => matches(field, target, r),
        };
        if done(&now) {
            continue;
        }
        if !touched.contains(&field) {
            touched.push(field);
        }
        let arg = match (field, target) {
            (Field::Rating, Value::Number(n)) => json!({ "name": name, "n": n }),
            _ => json!({ "name": name }),
        };
        if !press(ctx, arg).await? {
            return Ok(Some((field, fields::NO_CONTROL)));
        }
        if until(ctx, learned, 3_000, done).await?.is_none() {
            return Ok(Some((field, fields::NOT_TAKEN)));
        }
    }

    if let Some(Value::Word(word)) = goal(Field::Status) {
        if let Some(reason) = status(ctx, word, learned, touched).await? {
            return Ok(Some((Field::Status, reason)));
        }
    }
    let last = settled(ctx, learned, "save").await?;
    if let Some((field, _)) = plan.iter().find(|(f, t)| !matches(*f, t, &last)) {
        return Ok(Some((*field, fields::NOT_TAKEN)));
    }
    let status_done = touched.contains(&Field::Status);
    if let Some(other) = changed_by_itself(before, &last, touched, status_done) {
        return Ok(Some((other, BY_ITSELF)));
    }
    Ok(None)
}

/// A field the send didn't touch that changed anyway. Backloggd may fill in the finished date by
/// itself when a finished status is chosen; that is reported afterwards, not a reason to stop.
fn changed_by_itself(
    before: &Reading,
    now: &Reading,
    touched: &[Field],
    status_done: bool,
) -> Option<Field> {
    fields::untouched_changed(&before.values, &now.values, touched)
        .into_iter()
        .find(|f| !(status_done && *f == Field::FinishedOn))
}

/// Sets the status one step at a time, reading the page before each click, since choosing a
/// finished status may switch Playing off by itself. No step is clicked twice.
async fn status<H: Host>(
    ctx: &Ctx<'_, H>,
    word: &str,
    learned: Option<DateFormat>,
    touched: &mut Vec<Field>,
) -> Step<Option<&'static str>> {
    let Some(goal) = Status::of_word(word) else {
        return Ok(Some(fields::NO_CONTROL));
    };
    let mut done: Vec<StatusStep> = Vec::new();
    for _ in 0..4 {
        let now = look(ctx, learned).await?;
        let Some(read) = now.status else {
            return Ok(Some(fields::STATUS_UNSURE));
        };
        if fields::status_reached(read, goal) {
            return Ok(None);
        }
        let steps = match fields::status_steps(read, goal) {
            Ok(steps) => steps,
            Err(reason) => return Ok(Some(reason)),
        };
        let Some(step) = steps.first().copied() else {
            return Ok(Some(fields::NOT_TAKEN));
        };
        if done.contains(&step) {
            return Ok(Some(fields::NOT_TAKEN));
        }
        done.push(step);
        if !touched.contains(&Field::Status) {
            touched.push(Field::Status);
        }
        match step {
            StatusStep::PlayType(kind) => {
                if !press(ctx, json!({ "name": "statusSelector" })).await? {
                    return Ok(Some(fields::NO_CONTROL));
                }
                if !menu(ctx, true, 8_000).await? {
                    return Ok(Some(STATUS_WINDOW));
                }
                if !press(ctx, json!({ "name": "playType", "word": kind })).await? {
                    return Ok(Some(fields::NO_CONTROL));
                }
                let reached = until(ctx, learned, 8_000, |r| {
                    r.status
                        .is_some_and(|s| s.played && s.kind == Status::of_word(kind))
                })
                .await?;
                if reached.is_none() {
                    return Ok(Some(fields::NOT_TAKEN));
                }
                if !menu(ctx, false, 5_000).await? {
                    return Ok(Some("Backloggd's status window did not close."));
                }
            }
            StatusStep::Toggle(which) => {
                let flag = |s: fields::StatusRead| match which {
                    "playing" => s.playing,
                    "backlog" => s.backlog,
                    _ => s.wishlist,
                };
                let was = flag(read);
                if !press(ctx, json!({ "name": "toggle", "word": which })).await? {
                    return Ok(Some(fields::NO_CONTROL));
                }
                let flipped = until(ctx, learned, 3_000, |r| {
                    r.status.is_some_and(|s| flag(s) != was)
                })
                .await?;
                if flipped.is_none() {
                    return Ok(Some(fields::NOT_TAKEN));
                }
            }
        }
    }
    Ok(Some(fields::NOT_TAKEN))
}

/// Polls the editor until `done` holds for what it shows.
async fn until<H: Host>(
    ctx: &Ctx<'_, H>,
    learned: Option<DateFormat>,
    ms: u64,
    done: impl Fn(&Reading) -> bool,
) -> Step<Option<Reading>> {
    for n in 0..polls(ms) {
        if n > 0 {
            ctx.h.sleep(POLL_MS).await;
        }
        let now = look(ctx, learned).await?;
        if done(&now) {
            return Ok(Some(now));
        }
    }
    Ok(None)
}

/// Waits for Backloggd's status window to be open (`open`) or closed.
async fn menu<H: Host>(ctx: &Ctx<'_, H>, open: bool, ms: u64) -> Step<bool> {
    for n in 0..polls(ms) {
        if n > 0 {
            ctx.h.sleep(POLL_MS).await;
        }
        let page = raw(ctx, "fill").await?;
        if !page.open || !page.main {
            return Err(lost_editor(ctx).await);
        }
        if page.status_menu == open {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Clicks a target once, waiting up to 3 seconds for it to be clickable.
async fn press<H: Host>(ctx: &Ctx<'_, H>, arg: serde_json::Value) -> Step<bool> {
    for n in 0..polls(3_000) {
        if n > 0 {
            ctx.h.sleep(POLL_MS).await;
        }
        if ctx.click_at(arg.clone(), "fill").await? {
            return Ok(true);
        }
    }
    Ok(false)
}

async fn type_into<H: Host>(ctx: &Ctx<'_, H>, field: &str, text: String) -> Step<bool> {
    if !script::TYPED.contains(&field) {
        log::error!("Backloggd: fill: {field} is not a field GameLobbies types into.");
        return Ok(false);
    }
    let cleared = ctx
        .read(
            Op::Clear,
            json!({ "field": field }),
            script::cleared,
            "fill",
        )
        .await?;
    if !cleared.ok {
        return Ok(false);
    }
    ctx.h
        .type_text(text)
        .await
        .map_err(|e| job::stop(e, "fill", ctx.page.as_deref()))?;
    Ok(true)
}

async fn leave<H: Host>(ctx: &Ctx<'_, H>, field: &str) -> Step<bool> {
    Ok(ctx
        .read(
            Op::Leave,
            json!({ "field": field }),
            script::cleared,
            "fill",
        )
        .await?
        .ok)
}

type Filled = Result<Reading, &'static str>;

/// Fills in one typed field or the platform and reads it back.
async fn fill<H: Host>(
    ctx: &Ctx<'_, H>,
    field: Field,
    target: &Value,
    now: &Reading,
    learned: Option<DateFormat>,
) -> Step<Filled> {
    let done = |r: &Reading| matches(field, target, r);
    let settle = |found: Option<Reading>| found.ok_or(fields::NOT_TAKEN);
    match (field, target) {
        (Field::StartedOn | Field::FinishedOn, Value::Day(day)) => {
            let key = field.key();
            let format = learned.unwrap_or(fields::ISO);
            let Some(text) = format.write(day) else {
                return Ok(Err(fields::NOT_TAKEN));
            };
            if !type_into(ctx, key, text).await? || !leave(ctx, key).await? {
                return Ok(Err(fields::NO_CONTROL));
            }
            let mut last = None;
            for n in 0..polls(3_000) {
                if n > 0 {
                    ctx.h.sleep(POLL_MS).await;
                }
                let page = raw(ctx, "fill").await?;
                if !page.open || !page.main {
                    return Err(lost_editor(ctx).await);
                }
                let shown = match field {
                    Field::StartedOn => page.started_on.as_ref(),
                    _ => page.finished_on.as_ref(),
                }
                .map(|f| f.value.clone())
                .unwrap_or_default();
                let read = match learned {
                    Some(f) => f
                        .parse(&shown)
                        .map_or(DateRead::Unclear, |d| DateRead::Day(d, Some(f))),
                    None => fields::read_date(&shown, None),
                };
                if let DateRead::Day(seen, _) = &read {
                    if seen == day {
                        return Ok(Ok(interpret(&page, learned, "fill")));
                    }
                }
                last = Some(read);
            }
            Ok(Err(match last {
                Some(DateRead::Unclear) => UNCLEAR_BACK,
                _ => fields::NOT_TAKEN,
            }))
        }
        (Field::Platform, Value::Number(id)) => {
            let id = *id;
            if !press(ctx, json!({ "name": "platformToggle" })).await? {
                return Ok(Err(fields::NO_CONTROL));
            }
            for old in now
                .platform_selected
                .iter()
                .filter(|p| i64::from(**p) != id)
            {
                if !press(ctx, json!({ "name": "platformOption", "id": old })).await? {
                    return Ok(Err(fields::NO_CONTROL));
                }
                let old = *old;
                let off =
                    until(ctx, learned, 3_000, |r| !r.platform_selected.contains(&old)).await?;
                if off.is_none() {
                    return Ok(Err(fields::NOT_TAKEN));
                }
            }
            if !press(ctx, json!({ "name": "platformOption", "id": id })).await? {
                return Ok(Err(fields::NO_CONTROL));
            }
            let end = until(ctx, learned, 3_000, done).await?;
            if end.is_some() && raw(ctx, "fill").await?.platform.is_some_and(|p| p.menu) {
                let _ = press(ctx, json!({ "name": "platformToggle" })).await?;
            }
            Ok(settle(until(ctx, learned, 3_000, done).await?))
        }
        (Field::TimePlayed | Field::TimeToFinish, Value::Number(total)) => {
            if !now.tracking_open {
                if !press(ctx, json!({ "name": "tracking" })).await? {
                    return Ok(Err(fields::NO_CONTROL));
                }
                if until(ctx, learned, 3_000, |r| r.tracking_open)
                    .await?
                    .is_none()
                {
                    return Ok(Err(fields::NO_CONTROL));
                }
            }
            let (hours, minutes) = plan::fields_for(*total);
            let (h, m) = if field == Field::TimePlayed {
                ("playedHours", "playedMinutes")
            } else {
                ("finishedHours", "finishedMinutes")
            };
            if !type_into(ctx, h, hours).await?
                || !type_into(ctx, m, minutes).await?
                || !leave(ctx, m).await?
            {
                return Ok(Err(fields::NO_CONTROL));
            }
            Ok(settle(until(ctx, learned, 3_000, done).await?))
        }
        _ => Ok(Err(fields::NO_CONTROL)),
    }
}
