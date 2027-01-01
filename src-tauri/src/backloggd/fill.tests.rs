// Filling in a log against the simulated full log editor (`Form` in mod.tests.rs). The simulated site
// keeps the status, rating and toggles the moment they are clicked, as Backloggd does, and can keep
// typed fields at once too, show an old log for a while after a change, and end the session anywhere.

use super::*;
use crate::backloggd::fields::{
    self as f, DateFormat, Field, FieldOutcome as O, Order, ReviewValue, Values,
};
use crate::backloggd::fill::{self, FillInput, Sent};
use crate::backloggd::store::SendState;

/// What Backloggd keeps at once on the real site.
const INSTANT: [&str; 4] = ["status", "rating", "mastered", "spoilers"];
const TYPED_KEYS: [&str; 6] = [
    "startedOn",
    "finishedOn",
    "platform",
    "timePlayed",
    "timeToFinish",
    "review",
];

fn with(form: Form) -> Site {
    let mut s = site();
    s.form = Some(form);
    s.instant = INSTANT.to_vec();
    s
}

async fn look(s: Site) -> (Result<f::Reading, Outcome>, Site) {
    let fake = sim(s);
    let read = fill::read(&fake, "hades", "player", None).await;
    (read, fake.site.into_inner().unwrap())
}

/// What the window showed: the log as read at the start.
async fn shown(form: &Form) -> Values {
    look(with(form.clone())).await.0.unwrap().values
}

fn ask(values: Values, shown: Values, learned: Option<DateFormat>) -> FillInput {
    FillInput {
        slug: "hades".into(),
        user: "player".into(),
        values,
        shown,
        log_id: Some("77".into()),
        learned,
    }
}

async fn go(s: Site, input: &FillInput) -> (Sent, Site) {
    let fake = sim(s);
    let committing = || {
        fake.site().committed = true;
        Ok(())
    };
    let sent = fill::send(&fake, input, &committing).await;
    (sent, fake.site.into_inner().unwrap())
}

async fn fill_in(form: Form, values: Values) -> (Sent, Site) {
    let shown = shown(&form).await;
    go(with(form), &ask(values, shown, None)).await
}

fn outcome(sent: &Sent, field: Field) -> (O, Option<String>) {
    let r = sent
        .results
        .iter()
        .find(|r| r.field == field)
        .unwrap_or_else(|| panic!("no result for {field:?}: {:?}", sent.results));
    (r.outcome, r.reason.clone())
}

fn kept(s: &Site) -> &Form {
    s.form.as_ref().unwrap()
}

/// The log as Backloggd really keeps it, read the way GameLobbies reads it.
fn truth(form: &Form) -> f::Reading {
    let mut form = form.clone();
    let page = script::fields(&form.answer().to_string()).unwrap();
    f::interpret_with(&page, form.shows, true)
}

fn holds(field: Field, goal: &Values, now: &f::Reading) -> bool {
    match (goal.get(field), now.values.get(field)) {
        (Some(f::Value::Review(g)), Some(f::Value::Review(n))) => {
            n.text == f::review_text(&g.text) && n.spoilers == g.spoilers
        }
        (Some(g), Some(n)) => g == n,
        _ => false,
    }
}

/// What the user is told against what the simulated site really holds: never "not sent" when it
/// holds the value, never "sent" when it doesn't, and nothing changed before the send was stored.
fn honest(sent: &Sent, before: &Form, s: &Site, goal: &Values) {
    let (was, now) = (truth(before), truth(kept(s)));
    for r in &sent.results {
        let changed = was.values.get(r.field) != now.values.get(r.field);
        match r.outcome {
            O::Sent | O::Same => assert!(
                holds(r.field, goal, &now),
                "{:?} reported {:?} but Backloggd holds {:?}",
                r.field,
                r.outcome,
                now.values.get(r.field)
            ),
            O::NotSent | O::Skipped => assert!(
                !changed,
                "{:?} reported {:?} but Backloggd changed it",
                r.field, r.outcome
            ),
            _ => {}
        }
    }
    let (state, message) = crate::backloggd::send_state(sent);
    if state == SendState::Sent {
        for field in goal.fields() {
            assert!(holds(field, goal, &now), "sent, but {field:?} is not there");
        }
    }
    if message.as_deref() == Some(fill::NOTHING_SENT)
        || sent
            .results
            .iter()
            .any(|r| r.reason.as_deref() == Some(fill::NOTHING_SENT))
        || matches!(
            state,
            SendState::Failed | SendState::Waiting | SendState::NeedsYou
        )
    {
        assert_eq!(
            was.values, now.values,
            "told nothing was sent, but Backloggd changed"
        );
        assert!(!sent.committed);
    }
    if sent.committed {
        assert!(
            matches!(state, SendState::Sent | SendState::Check),
            "after the first change a send is sent or needs a look, never {state:?}"
        );
    }
    for (what, committed) in &s.changes {
        assert!(committed, "{what} changed before the send was stored");
    }
    if let Some(reading) = &sent.reading {
        assert!(
            reading.values == was.values || reading.values == now.values || sent.stop.is_none(),
            "the reading kept is neither the log before nor a reload"
        );
    }
}

#[tokio::test]
async fn opening_the_window_reads_the_log_and_changes_nothing() {
    let (read, s) = look(with(form())).await;
    let read = read.unwrap();
    assert_eq!(read.values.status.as_deref(), Some("playing"));
    assert_eq!(read.values.started_on.as_deref(), Some("2026-07-03"));
    assert_eq!(read.values.finished_on.as_deref(), Some(""));
    assert_eq!(read.values.platform, Some(0));
    assert_eq!(read.learned, Some(DateFormat::MonthDayYear));
    assert_eq!(read.log_id.as_deref(), Some("77"));
    assert!(read.states.iter().all(|s| s.can_set), "{:?}", read.states);
    assert_eq!(s.clicks, vec!["logButton".to_string()]);
    assert!(!s.saved_clicked);
    assert!(s.changes.is_empty());
}

fn everything() -> Values {
    Values {
        status: Some("completed".into()),
        rating: Some(8),
        finished_on: Some("2026-07-19".into()),
        platform: Some(6),
        mastered: Some(true),
        time_played: Some(125),
        time_to_finish: Some(600),
        review: Some(ReviewValue {
            text: "Great.\r\nReally.  ".into(),
            spoilers: true,
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn typed_fields_go_first_and_the_status_last_then_a_reload_confirms_them() {
    let values = everything();
    let (sent, s) = fill_in(form(), values.clone()).await;
    assert!(sent.saved && sent.committed, "{sent:?}");
    assert!(sent.stop.is_none());
    for field in values.fields() {
        assert_eq!(outcome(&sent, field).0, O::Sent, "{field:?}");
    }
    let k = kept(&s);
    assert!(k.played && k.kind == "completed" && !k.playing);
    assert_eq!(k.rating, Some(8));
    assert_eq!(k.finished.as_deref(), Some("Jul 19, 2026"));
    assert_eq!(
        k.started.as_deref(),
        Some("Jul 3, 2026"),
        "an unticked field is left alone"
    );
    assert_eq!(k.selected, vec![6]);
    assert!(k.mastered);
    assert_eq!((k.played_h.as_str(), k.played_m.as_str()), ("2", "5"));
    assert_eq!((k.fin_h.as_str(), k.fin_m.as_str()), ("10", "0"));
    assert_eq!((k.review.as_str(), k.spoilers), ("Great.\nReally.", true));
    assert_eq!(s.clicks.iter().filter(|c| *c == "save").count(), 1);
    assert_eq!(
        s.clicks.iter().filter(|c| *c == "logButton").count(),
        2,
        "one reload was enough"
    );
    for click in &s.clicks {
        assert!(script::TARGETS.contains(&click.as_str()));
    }
    let order: Vec<&str> = s.changes.iter().map(|(w, _)| w.as_str()).collect();
    let first = |name: &str| order.iter().position(|w| *w == name).unwrap();
    let last = |name: &str| order.iter().rposition(|w| *w == name).unwrap();
    for typed in [
        "finishedOn",
        "platformOption",
        "playedMinutes",
        "finishedMinutes",
        "review",
    ] {
        assert!(
            last(typed) < first("mastered"),
            "{typed} before what saves at once: {order:?}"
        );
    }
    assert!(last("mastered") < first("spoilers") && last("spoilers") < first("rating"));
    assert!(
        last("rating") < first("playType"),
        "the status goes last: {order:?}"
    );
    assert_eq!(order.last(), Some(&"save"));
    honest(&sent, &form(), &s, &values);
}

#[tokio::test]
async fn a_value_already_there_is_not_touched() {
    let (sent, s) = fill_in(
        form(),
        Values {
            status: Some("playing".into()),
            started_on: Some("2026-07-03".into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(outcome(&sent, Field::Status).0, O::Same);
    assert_eq!(outcome(&sent, Field::StartedOn).0, O::Same);
    assert!(!sent.committed && !s.saved_clicked);
    assert_eq!(crate::backloggd::send_state(&sent).0, SendState::Sent);
}

#[tokio::test]
async fn a_date_is_typed_only_in_a_format_this_page_confirms() {
    let day = |d: &str| Values {
        started_on: Some(d.into()),
        ..Default::default()
    };
    let blank = |shows| Form {
        started: Some(String::new()),
        shows,
        ..form()
    };
    let dmy = DateFormat::Numeric(Order::Dmy, '/');

    let (sent, s) = fill_in(blank(Some(dmy)), day("2026-07-19")).await;
    assert_eq!(outcome(&sent, Field::StartedOn).0, O::Sent, "{sent:?}");
    assert_eq!(kept(&s).started.as_deref(), Some("19/07/2026"));
    assert_eq!(sent.learned, Some(dmy));

    // Before, a day that reads two ways was typed and then found unclear. Now it isn't typed at all.
    let (sent, s) = fill_in(blank(Some(dmy)), day("2026-07-04")).await;
    assert_eq!(
        outcome(&sent, Field::StartedOn),
        (O::Skipped, Some(f::NO_FORMAT.into()))
    );
    assert!(s.changes.is_empty());

    // Before, a format learned on another page was trusted. Now this page must agree with it.
    let form = blank(Some(dmy));
    let seen = shown(&form).await;
    let (sent, _) = go(with(form), &ask(day("2026-07-04"), seen, Some(dmy))).await;
    assert_eq!(outcome(&sent, Field::StartedOn).0, O::Skipped, "{sent:?}");

    let agrees = Form {
        finished: Some("19/07/2026".into()),
        ..blank(Some(dmy))
    };
    let shown = shown(&agrees).await;
    let (sent, s) = go(with(agrees), &ask(day("2026-07-04"), shown, Some(dmy))).await;
    assert_eq!(outcome(&sent, Field::StartedOn).0, O::Sent, "{sent:?}");
    assert_eq!(kept(&s).started.as_deref(), Some("04/07/2026"));

    let only_clear_date = Form {
        finished: Some("19/07/2026".into()),
        ..blank(Some(dmy))
    };
    let goal = Values {
        finished_on: Some("2026-07-04".into()),
        ..Default::default()
    };
    let (sent, s) = fill_in(only_clear_date.clone(), goal.clone()).await;
    assert_eq!(
        outcome(&sent, Field::FinishedOn).0,
        O::Sent,
        "the format confirmed before the change still reads the day typed over it: {sent:?}"
    );
    assert_eq!(kept(&s).finished.as_deref(), Some("04/07/2026"));
    honest(&sent, &only_clear_date, &s, &goal);

    let described = Form {
        hint: "DD/MM/YYYY",
        ..blank(Some(dmy))
    };
    let (sent, s) = fill_in(described, day("2026-07-04")).await;
    assert_eq!(outcome(&sent, Field::StartedOn).0, O::Sent, "{sent:?}");
    assert_eq!(kept(&s).started.as_deref(), Some("04/07/2026"));

    let mut ambiguous = blank(Some(dmy));
    ambiguous.started = Some("03/04/2026".into());
    let read = look(with(ambiguous)).await.0.unwrap();
    assert_eq!(
        read.state(Field::StartedOn).unwrap().reason,
        Some(f::UNCLEAR_DATE)
    );
    assert_eq!(read.values.started_on, None);
}

#[tokio::test]
async fn a_field_that_refuses_its_value_stops_all_clicking_and_nothing_is_undone() {
    let before = Form {
        refuse: vec!["finishedOn"],
        ..form()
    };
    let goal = Values {
        rating: Some(6),
        finished_on: Some("2026-07-19".into()),
        ..Default::default()
    };
    let (sent, s) = fill_in(before.clone(), goal.clone()).await;
    assert_eq!(
        outcome(&sent, Field::FinishedOn),
        (O::NotConfirmed, Some(fill::NOT_KEPT.into()))
    );
    assert_eq!(
        outcome(&sent, Field::Rating),
        (O::NotSent, Some(fill::NOT_REACHED.into())),
        "the rating saves at once, so it is never clicked after a mismatch"
    );
    assert!(!s.saved_clicked && !s.clicks.iter().any(|c| c == "rating"));
    assert_eq!(kept(&s).rating, Some(0));
    assert_eq!(crate::backloggd::send_state(&sent).0, SendState::Check);
    honest(&sent, &before, &s, &goal);
}

#[tokio::test]
async fn the_status_window_may_open_late_but_one_that_never_opens_saves_nothing() {
    let done = Values {
        status: Some("abandoned".into()),
        ..Default::default()
    };
    let late = Form {
        menu_delay: Some(6),
        ..form()
    };
    let (sent, s) = fill_in(late, done.clone()).await;
    assert_eq!(outcome(&sent, Field::Status).0, O::Sent, "{sent:?}");
    assert_eq!(kept(&s).kind, "abandoned");

    let never = Form {
        menu_delay: None,
        ..form()
    };
    let (sent, s) = fill_in(never.clone(), done.clone()).await;
    assert_eq!(outcome(&sent, Field::Status).0, O::NotConfirmed);
    assert!(!s.saved_clicked);
    assert!(!s.clicks.iter().any(|c| c == "playType"));
    honest(&sent, &never, &s, &done);
}

#[tokio::test]
async fn completed_may_switch_playing_off_and_fill_in_the_finish_day_by_itself() {
    let before = Form {
        finish_clears_playing: true,
        auto_finished: true,
        ..form()
    };
    let goal = Values {
        status: Some("completed".into()),
        ..Default::default()
    };
    let (sent, s) = fill_in(before.clone(), goal.clone()).await;
    assert_eq!(outcome(&sent, Field::Status).0, O::Sent, "{sent:?}");
    let k = kept(&s);
    assert!(k.played && !k.playing);
    assert_eq!(
        s.clicks.iter().filter(|c| *c == "toggle").count(),
        0,
        "Playing was already off, so it is not clicked again"
    );
    let by_itself = sent
        .results
        .iter()
        .find(|r| r.field == Field::FinishedOn)
        .unwrap();
    assert_eq!(by_itself.outcome, O::ByItself);
    assert_eq!(
        by_itself
            .seen
            .as_ref()
            .and_then(|v| v.finished_on.clone())
            .as_deref(),
        Some("2026-07-20")
    );
    assert!(
        s.saved_clicked,
        "a finish day Backloggd filled in is not a failure"
    );
    assert_eq!(crate::backloggd::send_state(&sent).0, SendState::Sent);
    honest(&sent, &before, &s, &goal);
}

#[tokio::test]
async fn a_finished_status_is_never_turned_back_by_gamelobbies() {
    let finished = Form {
        played: true,
        kind: "completed",
        playing: false,
        ..form()
    };
    let (sent, s) = fill_in(
        finished,
        Values {
            status: Some("playing".into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::Status),
        (
            O::Skipped,
            Some("Backloggd shows a finished status. Change it there.".into())
        )
    );
    assert!(!s.saved_clicked && s.changes.is_empty());
}

#[tokio::test]
async fn a_ticked_status_replaces_playing_even_when_the_window_could_not_read_it() {
    let goal = Values {
        status: Some("completed".into()),
        ..Default::default()
    };
    let (sent, s) = go(with(form()), &ask(goal.clone(), Values::default(), None)).await;
    assert_eq!(outcome(&sent, Field::Status).0, O::Sent, "{sent:?}");
    assert_eq!(kept(&s).kind, "completed");

    let shelved = Form {
        played: true,
        kind: "shelved",
        playing: false,
        ..form()
    };
    let (sent, s) = go(
        with(shelved.clone()),
        &ask(goal.clone(), Values::default(), None),
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::Status),
        (O::Skipped, Some(f::NOT_SHOWN.into()))
    );
    assert!(s.changes.is_empty());
    let shown = shown(&shelved).await;
    let (sent, s) = go(with(shelved), &ask(goal, shown, None)).await;
    assert_eq!(
        outcome(&sent, Field::Status).0,
        O::Sent,
        "shown to the user, so it may be replaced"
    );
    assert_eq!(kept(&s).kind, "completed");
}

#[tokio::test]
async fn backlog_switches_playing_off() {
    let (sent, s) = fill_in(
        form(),
        Values {
            status: Some("backlog".into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(outcome(&sent, Field::Status).0, O::Sent, "{sent:?}");
    assert!(kept(&s).backlog && !kept(&s).playing && !kept(&s).played);
}

#[tokio::test]
async fn a_status_field_that_does_not_follow_the_label_is_not_confirmed() {
    let odd = Form {
        played: true,
        kind: "completed",
        playing: false,
        status_input: Some("shelved"),
        ..form()
    };
    let read = look(with(odd)).await.0.unwrap();
    assert_eq!(read.values.status, None);
    assert_eq!(
        read.state(Field::Status).unwrap().reason,
        Some(f::STATUS_UNSURE)
    );
}

#[tokio::test]
async fn the_platform_menu_holds_one_platform_and_offers_only_its_own() {
    let on_ps4 = Form {
        selected: vec![48],
        ..form()
    };
    let (sent, s) = fill_in(
        on_ps4,
        Values {
            platform: Some(6),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(outcome(&sent, Field::Platform).0, O::Sent, "{sent:?}");
    assert_eq!(kept(&s).selected, vec![6]);
    assert!(!kept(&s).platform_menu);

    let (sent, s) = fill_in(
        form(),
        Values {
            platform: Some(130),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::Platform),
        (O::Skipped, Some(f::NOT_AMONG.into()))
    );
    assert!(!s.clicks.iter().any(|c| c == "platformToggle"));
}

#[tokio::test]
async fn a_moved_page_and_an_editions_page_are_followed_as_automatic_logging_does() {
    let goal = Values {
        rating: Some(7),
        ..Default::default()
    };
    let mut moved = with(form());
    moved.pages = ["hades-2".to_string()].into();
    moved.moved.insert("hades".into(), "/games/hades-2/".into());
    let (sent, s) = go(moved, &ask(goal.clone(), Values::default(), None)).await;
    assert_eq!(outcome(&sent, Field::Rating).0, O::Sent, "{sent:?}");
    assert_eq!(s.path, "/games/hades-2/");

    let mut edition = with(form());
    edition.bases.insert("hades-deluxe".into(), "hades".into());
    let mut input = ask(goal.clone(), Values::default(), None);
    input.slug = "hades-deluxe".into();
    let (sent, s) = go(edition, &input).await;
    assert_eq!(outcome(&sent, Field::Rating).0, O::Sent, "{sent:?}");
    assert_eq!(s.path, "/games/hades/");

    let mut elsewhere = with(form());
    elsewhere.moved.insert("hades".into(), "/".into());
    let (sent, s) = go(elsewhere, &ask(goal, Values::default(), None)).await;
    assert!(!sent.committed && s.changes.is_empty(), "{sent:?}");
}

#[tokio::test]
async fn several_logs_mean_nothing_is_filled_in() {
    let many = Form {
        logs: vec!["77".into(), "78".into()],
        ..form()
    };
    let (read, _) = look(with(many.clone())).await;
    assert!(read
        .unwrap()
        .states
        .iter()
        .all(|s| s.reason == Some(f::MANY_LOGS)));
    let (sent, s) = go(
        with(many),
        &ask(
            Values {
                rating: Some(4),
                ..Default::default()
            },
            Values::default(),
            None,
        ),
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::Rating),
        (O::Skipped, Some(f::MANY_LOGS.into()))
    );
    assert_eq!(s.clicks, vec!["logButton".to_string()]);
}

#[tokio::test]
async fn a_value_that_changed_on_backloggd_since_the_window_opened_is_skipped() {
    let shown = shown(&form()).await;
    let now = Form {
        rating: Some(6),
        review: "Written there.".into(),
        ..form()
    };
    let (sent, s) = go(
        with(now),
        &ask(
            Values {
                rating: Some(9),
                review: Some(ReviewValue {
                    text: "Mine.".into(),
                    spoilers: false,
                }),
                mastered: Some(true),
                ..Default::default()
            },
            shown,
            None,
        ),
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::Rating),
        (O::Skipped, Some(f::CHANGED_THERE.into()))
    );
    assert_eq!(
        outcome(&sent, Field::Review),
        (O::Skipped, Some(f::CHANGED_THERE.into()))
    );
    assert_eq!(outcome(&sent, Field::Mastered).0, O::Sent);
    assert_eq!(kept(&s).rating, Some(6));
    assert_eq!(kept(&s).review, "Written there.");

    let (sent, _) = go(
        with(Form {
            rating: Some(6),
            ..form()
        }),
        &ask(
            Values {
                rating: Some(9),
                ..Default::default()
            },
            Values::default(),
            None,
        ),
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::Rating),
        (O::Skipped, Some(f::NOT_SHOWN.into()))
    );
}

#[tokio::test]
async fn with_journal_time_on_the_hours_played_are_left_to_backloggd() {
    let synced = Form {
        sync: true,
        played_h: "3".into(),
        ..form()
    };
    let (sent, s) = fill_in(
        synced,
        Values {
            time_played: Some(600),
            time_to_finish: Some(600),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        outcome(&sent, Field::TimePlayed),
        (
            O::Skipped,
            Some("Backloggd counts your journal days.".into())
        )
    );
    assert_eq!(outcome(&sent, Field::TimeToFinish).0, O::Sent);
    assert_eq!(kept(&s).played_h, "3");
}

#[tokio::test]
async fn a_rating_clicked_before_something_changed_by_itself_is_still_reported_as_sent() {
    let mut drifting = with(form());
    drifting.drift = Some((5, |f: &mut Form| f.mastered = true));
    let shown = shown(&form()).await;
    let goal = Values {
        rating: Some(3),
        ..Default::default()
    };
    let (sent, s) = go(drifting, &ask(goal.clone(), shown, None)).await;
    // Before, this was "not sent" because Save was never clicked. Backloggd keeps a rating at once.
    assert!(!s.saved_clicked);
    assert_eq!(kept(&s).rating, Some(3));
    assert_eq!(outcome(&sent, Field::Rating).0, O::Sent, "{sent:?}");
    honest(&sent, &form(), &s, &goal);
}

fn rating(n: u8) -> Values {
    Values {
        rating: Some(n),
        review: Some(ReviewValue {
            text: "Fine.".into(),
            spoilers: false,
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_save_that_hangs_or_partly_takes_reports_each_field_as_backloggd_shows_it() {
    let shown = shown(&form()).await;
    let mut hangs = with(form());
    hangs.save_mode = SaveMode::Lost;
    let (sent, s) = go(hangs, &ask(rating(7), shown.clone(), None)).await;
    // Before, every field was "not confirmed" here: the rating was already kept when clicked.
    assert_eq!(kept(&s).rating, Some(7));
    assert_eq!(outcome(&sent, Field::Rating).0, O::Sent);
    assert_eq!(
        outcome(&sent, Field::Review),
        (O::NotConfirmed, Some(fill::NOT_YET.into()))
    );
    assert_eq!(
        s.clicks.iter().filter(|c| *c == "logButton").count(),
        4,
        "at most three reloads"
    );
    honest(&sent, &form(), &s, &rating(7));

    let mut silent = with(form());
    silent.save_mode = SaveMode::Silent;
    let (sent, s) = go(silent, &ask(rating(7), shown.clone(), None)).await;
    assert!(
        sent.results.iter().all(|r| r.outcome == O::Sent),
        "{sent:?}"
    );
    honest(&sent, &form(), &s, &rating(7));

    let partly = Form {
        partial: Some("review"),
        ..form()
    };
    let (sent, s) = go(with(partly.clone()), &ask(rating(7), shown.clone(), None)).await;
    assert_eq!(outcome(&sent, Field::Rating).0, O::Sent);
    assert_eq!(outcome(&sent, Field::Review).0, O::NotConfirmed);
    assert_eq!(crate::backloggd::send_state(&sent).0, SendState::Check);
    honest(&sent, &partly, &s, &rating(7));

    let fake = sim(with(form()));
    let sent = fill::send(&fake, &ask(rating(7), shown, None), &|| {
        Err("disk full".into())
    })
    .await;
    let s = fake.site.into_inner().unwrap();
    assert!(!sent.committed && s.changes.is_empty());
    assert_eq!(
        outcome(&sent, Field::Rating),
        (
            O::NotSent,
            Some("GameLobbies could not store the send.".into())
        )
    );
}

#[tokio::test]
async fn a_slow_backloggd_is_read_again_until_it_shows_the_change() {
    let shown = shown(&form()).await;
    let mut slow = with(form());
    slow.stale_ms = 12_000;
    let (sent, s) = go(slow, &ask(rating(7), shown.clone(), None)).await;
    assert!(
        sent.results.iter().all(|r| r.outcome == O::Sent),
        "{sent:?}"
    );
    assert_eq!(
        s.clicks.iter().filter(|c| *c == "logButton").count(),
        3,
        "the 15 s reload saw it"
    );

    let mut slower = with(form());
    slower.stale_ms = 60_000;
    let (sent, s) = go(slower, &ask(rating(7), shown, None)).await;
    assert_eq!(
        outcome(&sent, Field::Rating),
        (O::NotConfirmed, Some(fill::NOT_YET.into()))
    );
    assert_eq!(crate::backloggd::send_state(&sent).0, SendState::Check);
    assert!(
        sent.reading.as_ref().unwrap().values.rating == Some(0),
        "the old log, not the editor"
    );
    honest(&sent, &form(), &s, &rating(7));
}

#[tokio::test]
async fn a_dangerous_control_where_save_should_be_means_nothing_is_changed() {
    let shown = shown(&form()).await;
    let mut swapped = with(form());
    swapped.swap_save = true;
    let (sent, s) = go(swapped, &ask(rating(7), shown, None)).await;
    assert!(!sent.committed && !s.saved_clicked && s.changes.is_empty());
    assert_eq!(
        outcome(&sent, Field::Rating),
        (O::NotSent, Some(fill::SAVE_MISSING.into()))
    );
}

/// A stop, a crash and a sign-out after every single step of a full send, with the site keeping
/// only what saves at once, with it keeping everything at once, and with slow reloads.
#[tokio::test]
async fn whatever_step_a_send_stops_at_the_user_is_told_the_truth() {
    let goal = everything();
    let shown = shown(&form()).await;
    type Setup = fn(&mut Site);
    let setups: [(&str, Setup); 3] = [
        ("instant controls", |_| {}),
        ("everything instant", |s| {
            s.instant = INSTANT.iter().chain(TYPED_KEYS.iter()).copied().collect()
        }),
        ("slow reloads", |s| s.stale_ms = 20_000),
    ];
    for (name, setup) in setups {
        let mut full = with(form());
        setup(&mut full);
        let (_, done) = go(full, &ask(goal.clone(), shown.clone(), None)).await;
        let steps = done.calls;
        assert!(steps > 40, "{name}: {steps} steps");
        for n in 0..=steps {
            type Break = fn(&mut Site, u32);
            let breaks: [(&str, Break); 4] = [
                ("failure", |s, n| s.fail_after = Some(n)),
                ("crash", |s, n| {
                    s.fail_after = Some(n);
                    s.fail_cancel = true
                }),
                ("sign-out", |s, n| s.sign_out_at = Some(n)),
                ("check", |s, n| s.refuse = Some((n, Stop::Check))),
            ];
            for (how, broken) in breaks {
                let mut s = with(form());
                setup(&mut s);
                broken(&mut s, n);
                let (sent, s) = go(s, &ask(goal.clone(), shown.clone(), None)).await;
                let context = format!("{name}, {how} after step {n}: {sent:?}");
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    honest(&sent, &form(), &s, &goal)
                }));
                assert!(result.is_ok(), "{context}");
            }
        }
    }
}

#[tokio::test]
async fn only_the_allowed_targets_can_ever_be_clicked() {
    let js = include_str!("page.js");
    let forbidden = [
        "delete-playthrough-btn",
        "btn-destroy-all-logs-v2",
        "new-log-btn",
        "library-entry-editor-remove",
        "overflow-dropdown",
        "switch-editor-to-quick",
    ];
    let list = &js[js.find("forbidden: [").unwrap()..];
    let list = &list[..list.find(']').unwrap()];
    for id in forbidden {
        assert!(list.contains(&format!("'{id}'")), "{id}");
        assert!(!script::TARGETS.iter().any(|t| t.contains(id)));
    }
    assert!(js.contains("why: 'forbidden'"));
    let fake = sim(with(form()));
    let ctx = job::Ctx {
        h: &fake,
        page: None,
    };
    for hostile in [
        "delete",
        "deletePlaythrough",
        "newLog",
        "#delete-playthrough-btn",
        "",
    ] {
        assert_eq!(
            ctx.click_at(json!({ "name": hostile }), "test").await,
            Ok(false)
        );
    }
    assert!(fake.site().clicks.is_empty());
}
