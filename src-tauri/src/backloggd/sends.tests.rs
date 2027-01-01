// The stored sends of a game's fields: queueing, the states, a restart, disconnecting and another
// account.

use super::*;
use crate::backloggd::fields::{FieldOutcome, FieldResult, Values};
use crate::backloggd::fill;
use crate::backloggd::store::SendState as S;

fn rating(n: u8) -> Values {
    Values {
        rating: Some(n),
        ..Default::default()
    }
}

fn setup() -> crate::db::Db {
    let db = db();
    {
        let conn = db.lock();
        add_game(&conn, "g1");
        add_game(&conn, "g2");
        store::connect(&conn, "player", JULY_1).unwrap();
    }
    db
}

fn queue(conn: &Connection, game: &str, n: u8) -> i64 {
    store::queue_send(
        conn,
        "player",
        game,
        "hades",
        Some("77"),
        &rating(n),
        &Values::default(),
        JULY_1,
    )
    .unwrap()
}

fn state(conn: &Connection, id: i64) -> S {
    store::send_row(conn, id).unwrap().unwrap().state
}

#[test]
fn one_press_is_one_send_and_a_running_send_cannot_be_cancelled() {
    let db = setup();
    let conn = db.lock();
    let first = queue(&conn, "g1", 3);
    let second = queue(&conn, "g1", 4);
    assert!(
        store::send_row(&conn, first).unwrap().is_none(),
        "a waiting send is replaced"
    );
    let other = queue(&conn, "g2", 5);
    let next = store::next_send(&conn).unwrap().unwrap();
    assert_eq!(
        (next.id, next.values.rating, next.title.as_str()),
        (second, Some(4), "Game g1")
    );
    assert!(store::begin_send(&conn, second, JULY_1).unwrap());
    assert!(!store::begin_send(&conn, second, JULY_1).unwrap());
    assert_eq!(
        store::cancel_send(&conn, second).unwrap(),
        store::SendChange::Refused("This is being sent now and can't be cancelled.")
    );
    assert_eq!(
        store::cancel_send(&conn, other).unwrap(),
        store::SendChange::Done
    );
    assert!(store::send_row(&conn, other).unwrap().is_none());
    let third = queue(&conn, "g1", 5);
    assert_eq!(
        state(&conn, second),
        S::Sending,
        "a running send is never replaced"
    );
    assert_eq!(state(&conn, third), S::Waiting);
}

#[test]
fn a_restart_while_saving_asks_for_a_look_and_never_sends_again() {
    let db = setup();
    let conn = db.lock();
    let saving = queue(&conn, "g1", 3);
    store::begin_send(&conn, saving, JULY_1).unwrap();
    store::mark_committing(&conn, saving, JULY_1).unwrap();
    let early = queue(&conn, "g2", 3);
    store::begin_send(&conn, early, JULY_1).unwrap();
    assert_eq!(store::recover_sends(&conn, JULY_1 + H).unwrap(), 2);
    assert_eq!(state(&conn, saving), S::Check);
    assert_eq!(state(&conn, early), S::Failed);
    assert_eq!(
        store::retry_send(&conn, saving, JULY_1 + H).unwrap(),
        store::SendChange::Refused(
            "Open Log to Backloggd to see what Backloggd shows, then send again."
        )
    );
    assert_eq!(
        store::retry_send(&conn, early, JULY_1 + H).unwrap(),
        store::SendChange::Done
    );
    assert_eq!(state(&conn, early), S::Waiting);
    assert!(!store::send_row(&conn, early).unwrap().unwrap().committing);
    assert!(
        store::mark_committing(&conn, early, JULY_1).is_err(),
        "only a running send is committing"
    );
}

#[test]
fn disconnecting_or_another_account_drops_what_waits() {
    let db = setup();
    let conn = db.lock();
    let waits = queue(&conn, "g1", 3);
    store::set_date_format(&conn, Some(fields::ISO)).unwrap();
    store::disconnect(&conn, JULY_1 + H).unwrap();
    let row = store::send_row(&conn, waits).unwrap().unwrap();
    assert_eq!(
        (row.state, row.message.as_deref()),
        (S::Failed, Some(store::DISCONNECTED_SEND))
    );
    assert!(store::next_send(&conn).unwrap().is_none());

    store::connect(&conn, "player", JULY_1 + 2 * H).unwrap();
    let waits = queue(&conn, "g2", 3);
    store::connect(&conn, "someone", JULY_1 + 3 * H).unwrap();
    let row = store::send_row(&conn, waits).unwrap().unwrap();
    assert_eq!(
        (row.state, row.message.as_deref()),
        (S::Failed, Some(store::OTHER_ACCOUNT_SEND))
    );
    assert_eq!(store::date_format(&conn).unwrap(), None);
    assert!(store::recent_sends(&conn, "someone", 50)
        .unwrap()
        .is_empty());
}

#[test]
fn needs_you_goes_back_to_waiting_and_removed_games_forget_their_review() {
    let db = setup();
    let conn = db.lock();
    let id = queue(&conn, "g1", 3);
    store::begin_send(&conn, id, JULY_1).unwrap();
    store::finish_send(&conn, id, S::NeedsYou, &[], Some("x"), JULY_1).unwrap();
    assert_eq!(store::requeue_needs(&conn, JULY_1).unwrap(), 1);
    assert_eq!(state(&conn, id), S::Waiting);

    store::set_seen_review(&conn, "player", "g2", "Fine.", true, false, JULY_1).unwrap();
    store::set_seen_review(&conn, "player", "g2", "Better.", false, true, JULY_1 + 1).unwrap();
    let seen = store::seen_review(&conn, "player", "g2").unwrap().unwrap();
    assert_eq!(
        (seen.text.as_str(), seen.spoilers, seen.source),
        ("Better.", false, "sent")
    );
    assert!(store::seen_review(&conn, "other", "g2").unwrap().is_none());
    conn.execute("DELETE FROM games WHERE id='g2'", []).unwrap();
    store::forget_removed(&conn).unwrap();
    assert!(store::seen_review(&conn, "player", "g2").unwrap().is_none());
}

#[test]
fn a_send_may_follow_the_read_of_its_own_window_without_the_gap() {
    let visits = [JULY_1];
    let (at, _) = plan::next_send_visit(&visits, JULY_1 + 1000, 0, 0, Some(JULY_1));
    assert_eq!(at, JULY_1 + 1000);
    let (at, _) = plan::next_send_visit(&visits, JULY_1 + 1000, 0, 0, None);
    assert!(at > JULY_1 + 1000);
    let (at, _) =
        plan::next_send_visit(&[JULY_1 - 1, JULY_1], JULY_1 + 1000, 0, 0, Some(JULY_1 - 1));
    assert!(at > JULY_1 + 1000, "only right after that read");
    let hour: Vec<i64> = (0..6).map(|n| JULY_1 - n * 60_000).collect();
    let (at, _) = plan::next_send_visit(&hour, JULY_1 + 1000, 0, 0, Some(JULY_1));
    assert!(at > JULY_1 + 1000, "the limit per hour still holds");
    let (at, _) = plan::next_send_visit(&visits, JULY_1 + 1000, 0, JULY_1 + H, Some(JULY_1));
    assert!(at >= JULY_1 + H, "a pause still holds");
}

fn review(text: &str) -> Option<fields::ReviewValue> {
    Some(fields::ReviewValue {
        text: text.into(),
        spoilers: false,
    })
}

#[test]
fn a_new_send_is_merged_into_one_that_waits_and_never_into_one_that_started() {
    let db = setup();
    let conn = db.lock();
    let put = |values: Values, shown: Values| {
        store::queue_send(
            &conn,
            "player",
            "g1",
            "hades",
            Some("77"),
            &values,
            &shown,
            JULY_1,
        )
        .unwrap()
    };
    let first = put(
        Values {
            rating: Some(6),
            review: review("Mine."),
            ..Default::default()
        },
        Values {
            rating: Some(0),
            review: review(""),
            ..Default::default()
        },
    );
    let second = put(
        Values {
            rating: Some(8),
            status: Some("completed".into()),
            ..Default::default()
        },
        Values {
            rating: Some(2),
            status: Some("playing".into()),
            ..Default::default()
        },
    );
    assert!(store::send_row(&conn, first).unwrap().is_none());
    let row = store::send_row(&conn, second).unwrap().unwrap();
    assert_eq!(row.values.rating, Some(8), "the newest value wins");
    assert_eq!(
        row.shown.rating,
        Some(2),
        "with what the user was shown with it"
    );
    assert_eq!(row.values.status.as_deref(), Some("completed"));
    assert_eq!(
        row.values.review.as_ref().map(|r| r.text.as_str()),
        Some("Mine."),
        "a review ticked in the earlier send stays in"
    );
    assert_eq!(row.shown.review.as_ref().map(|r| r.text.as_str()), Some(""));
    assert!(store::begin_send(&conn, second, JULY_1).unwrap());
    let third = put(rating(9), Values::default());
    let started = store::send_row(&conn, second).unwrap().unwrap();
    assert_eq!(
        (started.state, started.values.rating),
        (S::Sending, Some(8))
    );
    let third = store::send_row(&conn, third).unwrap().unwrap();
    assert_eq!(
        third.values.fields(),
        vec![Field::Rating],
        "nothing of a started send moves over"
    );
}

#[test]
fn a_send_whose_window_could_not_read_the_log_still_merges_into_the_one_waiting() {
    let db = setup();
    let conn = db.lock();
    let known = store::queue_send(
        &conn,
        "player",
        "g1",
        "hades",
        Some("77"),
        &rating(6),
        &rating(2),
        JULY_1,
    )
    .unwrap();
    let unread = store::queue_send(
        &conn,
        "player",
        "g1",
        "hades",
        None,
        &rating(9),
        &Values::default(),
        JULY_1,
    )
    .unwrap();
    assert!(
        store::send_row(&conn, known).unwrap().is_none(),
        "only one send of the game is left, so the older value can't go out after the newer"
    );
    let row = store::send_row(&conn, unread).unwrap().unwrap();
    assert_eq!(row.values.rating, Some(9));
    assert_eq!(
        row.shown.rating,
        Some(2),
        "what the user was shown before is kept"
    );
    assert_eq!(row.log_id.as_deref(), Some("77"), "the known log is kept");
    let other = store::queue_send(
        &conn,
        "player",
        "g1",
        "hades",
        Some("78"),
        &rating(3),
        &Values::default(),
        JULY_1,
    )
    .unwrap();
    assert!(
        store::send_row(&conn, unread).unwrap().is_some(),
        "another log is not merged"
    );
    assert!(store::send_row(&conn, other).unwrap().is_some());
}

#[test]
fn linking_games_moves_a_waiting_send_or_fails_it_but_never_drops_it() {
    let db = setup();
    let conn = db.lock();
    add_game(&conn, "g3");
    store::set_game(&conn, "g1", Some("hades"), false, 0).unwrap();
    store::set_game(&conn, "g2", Some("hades"), false, 0).unwrap();
    store::set_game(&conn, "g3", Some("other"), false, 0).unwrap();
    let kept_own = queue(&conn, "g1", 4);
    let same_page = store::queue_send(
        &conn,
        "player",
        "g2",
        "hades",
        Some("77"),
        &Values {
            rating: Some(9),
            mastered: Some(true),
            ..Default::default()
        },
        &Values::default(),
        JULY_1,
    )
    .unwrap();
    let other_page = store::queue_send(
        &conn,
        "player",
        "g3",
        "other",
        None,
        &rating(2),
        &Values::default(),
        JULY_1,
    )
    .unwrap();
    let started = queue(&conn, "g2", 5);
    assert!(started == same_page || store::send_row(&conn, same_page).unwrap().is_none());
    let started = store::send_row(&conn, started).unwrap().unwrap();
    store::begin_send(&conn, started.id, JULY_1).unwrap();
    let waits = store::queue_send(
        &conn,
        "player",
        "g2",
        "hades",
        Some("77"),
        &Values {
            status: Some("completed".into()),
            ..Default::default()
        },
        &Values::default(),
        JULY_1,
    )
    .unwrap();

    store::link_sends(&conn, "g1", &["g2".into(), "g3".into()], JULY_1 + 1).unwrap();
    conn.execute("DELETE FROM games WHERE id IN ('g2','g3')", [])
        .unwrap();
    store::forget_removed(&conn).unwrap();

    assert!(
        store::send_row(&conn, kept_own).unwrap().is_none(),
        "merged into the newer one"
    );
    let moved = store::send_row(&conn, waits).unwrap().unwrap();
    assert_eq!((moved.game_id.as_str(), moved.state), ("g1", S::Waiting));
    assert_eq!(moved.values.status.as_deref(), Some("completed"));
    assert_eq!(
        moved.values.rating,
        Some(4),
        "the kept game's own field stays in"
    );
    let failed = store::send_row(&conn, other_page).unwrap().unwrap();
    assert_eq!(
        (
            failed.game_id.as_str(),
            failed.state,
            failed.message.as_deref()
        ),
        ("g1", S::Failed, Some(store::LINKED_SEND))
    );
    let running = store::send_row(&conn, started.id).unwrap().unwrap();
    assert_eq!(
        (running.game_id.as_str(), running.state),
        ("g2", S::Sending),
        "a started send stays"
    );
}

#[test]
fn a_failed_read_of_the_window_never_slows_automatic_logging_but_a_stop_does() {
    let failed = Outcome::Failed {
        message: "Backloggd's log editor did not open.",
        step: "editor",
        page: None,
    };
    let v = read_verdict(Some(&failed));
    assert!(!v.failed && v.stop.is_none(), "{v:?}");
    assert!(!read_verdict(None).failed);
    for stop in [Stop::Refused, Stop::Check] {
        let v = read_verdict(Some(&Outcome::Stopped(stop)));
        assert!(v.failed && v.stop == Some(stop), "{v:?}");
    }
    let v = read_verdict(Some(&Outcome::Needs(NeedReason::Page)));
    assert_eq!(v.stop, Some(Stop::Check), "a check page counts for both");
}

#[test]
fn visits_wait_from_their_end_and_a_changed_log_waits_a_minute() {
    let db = setup();
    let conn = db.lock();
    let gap = plan::job_gap_ms(0);
    store::record_visit(&conn, JULY_1).unwrap();
    store::end_visit(&conn, JULY_1 + 50_000).unwrap();
    let (at, _) = store::next_visit(&conn, JULY_1 + 60_000).unwrap();
    assert_eq!(at, JULY_1 + 50_000 + gap, "the gap counts from the end");
    assert_eq!(
        store::visits(&conn, JULY_1 + 60_000).unwrap(),
        vec![JULY_1],
        "the start still counts"
    );

    store::set_last_read(&conn, "g1", JULY_1).unwrap();
    let (at, _) = store::next_send_visit(&conn, JULY_1 + 60_000, "g1", "hades").unwrap();
    assert_eq!(at, JULY_1 + 60_000, "right after its own read");
    store::set_last_change(&conn, "hades", JULY_1 + 30_000).unwrap();
    let (at, _) = store::next_send_visit(&conn, JULY_1 + 60_000, "g1", "hades").unwrap();
    assert_eq!(at, JULY_1 + 30_000 + store::AFTER_CHANGE_MS);
    assert_eq!(
        store::change_wait(&conn, "other", JULY_1 + 60_000).unwrap(),
        None,
        "only that page waits"
    );
    store::set_failures(&conn, 1).unwrap();
    let (at, _) = store::next_send_visit(&conn, JULY_1 + 100_000, "g1", "hades").unwrap();
    assert!(
        at > JULY_1 + 100_000,
        "after a failure the own read earns no exception"
    );
}

#[test]
fn a_removed_game_forgets_its_sends_and_a_finished_send_forgets_its_review() {
    let db = setup();
    let conn = db.lock();
    let with_review = Values {
        rating: Some(4),
        review: review("Private until sent."),
        ..Default::default()
    };
    let done = store::queue_send(
        &conn,
        "player",
        "g1",
        "hades",
        Some("77"),
        &with_review,
        &with_review,
        JULY_1,
    )
    .unwrap();
    store::begin_send(&conn, done, JULY_1).unwrap();
    store::finish_send(&conn, done, S::Check, &[], None, JULY_1).unwrap();
    let row = store::send_row(&conn, done).unwrap().unwrap();
    assert_eq!(
        row.values.review.as_ref().map(|r| r.text.as_str()),
        Some("")
    );
    assert_eq!(row.shown.review.as_ref().map(|r| r.text.as_str()), Some(""));
    assert_eq!(row.values.rating, Some(4));

    let waits = store::queue_send(
        &conn,
        "player",
        "g2",
        "hades",
        Some("77"),
        &with_review,
        &Values::default(),
        JULY_1,
    )
    .unwrap();
    conn.execute("DELETE FROM games WHERE id='g2'", []).unwrap();
    store::forget_removed(&conn).unwrap();
    assert!(store::send_row(&conn, waits).unwrap().is_none());
    assert!(store::send_row(&conn, done).unwrap().is_some());
}

fn sent(results: Vec<(Field, FieldOutcome)>, committed: bool) -> fill::Sent {
    fill::Sent {
        results: results
            .into_iter()
            .map(|(field, outcome)| FieldResult {
                field,
                outcome,
                reason: None,
                seen: None,
            })
            .collect(),
        committed,
        saved: committed,
        stop: None,
        reading: None,
        learned: None,
        forget_format: false,
    }
}

use crate::backloggd::fields::Field;

#[test]
fn the_state_of_a_send_follows_what_backloggd_confirmed() {
    use FieldOutcome::*;
    let st = |s: fill::Sent| send_state(&s).0;
    assert_eq!(st(sent(vec![(Field::Rating, Sent)], true)), S::Sent);
    assert_eq!(
        st(sent(
            vec![(Field::Rating, Sent), (Field::Review, NotConfirmed)],
            true
        )),
        S::Check
    );
    assert_eq!(
        st(sent(vec![(Field::Rating, NotConfirmed)], true)),
        S::Check
    );
    assert_eq!(st(sent(vec![(Field::Rating, Check)], true)), S::Check);
    assert_eq!(
        send_state(&sent(vec![(Field::Rating, Check)], true))
            .1
            .as_deref(),
        Some(SEND_OTHER)
    );
    assert_eq!(
        st(sent(
            vec![(Field::Rating, Sent), (Field::FinishedOn, ByItself)],
            true
        )),
        S::Sent,
        "a change Backloggd made by itself is reported, not a failure"
    );
    assert_eq!(st(sent(vec![(Field::Rating, Skipped)], false)), S::Failed);
    // Before, a Same field with a Skipped one counted as sent: the skipped field was never sent.
    assert_eq!(
        st(sent(
            vec![(Field::Rating, Same), (Field::Review, Skipped)],
            false
        )),
        S::Failed
    );
    assert_eq!(st(sent(vec![(Field::Rating, Same)], false)), S::Sent);
    let mut needs = sent(vec![], false);
    needs.stop = Some(Outcome::Needs(NeedReason::SignedOut));
    assert_eq!(st(needs), S::NeedsYou);
    let mut later = sent(vec![], false);
    later.stop = Some(Outcome::Stopped(Stop::Check));
    assert_eq!(st(later), S::Waiting);
    for stop in [
        Outcome::Needs(NeedReason::SignedOut),
        Outcome::Stopped(Stop::Check),
        Outcome::Cancelled,
    ] {
        let mut after = sent(vec![(Field::Rating, Sent)], true);
        after.stop = Some(stop.clone());
        assert_eq!(
            send_state(&after),
            (S::Check, Some(SEND_STOPPED.into())),
            "a stop after the first change is never sent, failed or waiting: {stop:?}"
        );
    }
}
