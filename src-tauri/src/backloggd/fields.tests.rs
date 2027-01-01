use super::*;
use crate::backloggd::script;

fn day(raw: &str, learned: Option<DateFormat>) -> DateRead {
    read_date(raw, learned)
}

#[test]
fn a_date_counts_only_when_every_format_that_reads_it_agrees() {
    let dmy = DateFormat::Numeric(Order::Dmy, '/');
    let mdy = DateFormat::Numeric(Order::Mdy, '/');
    assert_eq!(day("", None), DateRead::Empty);
    assert_eq!(day("  ", None), DateRead::Empty);
    assert_eq!(
        day("2026-11-03", None),
        DateRead::Day("2026-11-03".into(), Some(ISO))
    );
    assert_eq!(
        day("25/12/2026", None),
        DateRead::Day("2026-12-25".into(), Some(dmy))
    );
    assert_eq!(
        day("12/25/2026", None),
        DateRead::Day("2026-12-25".into(), Some(mdy))
    );
    assert_eq!(day("03/04/2026", None), DateRead::Unclear);
    assert_eq!(
        day("12/12/2026", None),
        DateRead::Day("2026-12-12".into(), None)
    );
    assert_eq!(
        day("Nov 3, 2026", None),
        DateRead::Day("2026-11-03".into(), Some(DateFormat::MonthDayYear))
    );
    assert_eq!(
        day("3 November 2026", None),
        DateRead::Day("2026-11-03".into(), Some(DateFormat::DayMonthYear))
    );
    for bad in [
        "31/02/2026",
        "2026-13-01",
        "Nov 3",
        "03/04/26",
        "yesterday",
        "2026-11-03T10:00",
    ] {
        assert_eq!(day(bad, None), DateRead::Unclear, "{bad}");
    }
    assert_eq!(
        day("03/04/2026", Some(dmy)),
        DateRead::Day("2026-04-03".into(), Some(dmy))
    );
    assert_eq!(
        day("03/04/2026", Some(mdy)),
        DateRead::Day("2026-03-04".into(), Some(mdy))
    );
    assert_eq!(
        day("2026-04-03", Some(dmy)),
        DateRead::Day("2026-04-03".into(), Some(ISO)),
        "a learned format that no longer reads the page gives way"
    );
}

#[test]
fn dates_are_written_in_the_learned_format_and_read_back_the_same() {
    for format in DateFormat::all() {
        let text = format.write("2026-02-09").unwrap();
        assert_eq!(format.parse(&text).as_deref(), Some("2026-02-09"), "{text}");
        assert_eq!(DateFormat::from_code(&format.code()), Some(format));
    }
    assert_eq!(ISO.write("2026-02-09").unwrap(), "2026-02-09");
    assert_eq!(
        DateFormat::MonthDayYear.write("2026-02-09").unwrap(),
        "Feb 9, 2026"
    );
    assert!(real_day("2028-02-29") && !real_day("2026-02-29") && !real_day("2026-04-31"));
}

fn read(played: bool, kind: Option<Status>, playing: bool, backlog: bool) -> StatusRead {
    StatusRead {
        played,
        kind,
        playing,
        backlog,
        wishlist: false,
    }
}

#[test]
fn a_finished_status_replaces_playing_and_is_never_switched_off_by_us() {
    use StatusStep::*;
    let playing = read(false, None, true, false);
    assert_eq!(
        status_steps(playing, Status::Completed),
        Ok(vec![PlayType("completed"), Toggle("playing")])
    );
    assert_eq!(status_steps(playing, Status::Playing), Ok(vec![]));
    assert_eq!(
        status_steps(playing, Status::Backlog),
        Ok(vec![Toggle("playing"), Toggle("backlog")])
    );
    let done = read(true, Some(Status::Completed), false, false);
    assert_eq!(status_steps(done, Status::Completed), Ok(vec![]));
    assert_eq!(
        status_steps(done, Status::Shelved),
        Ok(vec![PlayType("shelved")])
    );
    assert!(status_steps(done, Status::Playing).is_err());
    assert!(status_steps(done, Status::Backlog).is_err());
    for never in [
        Status::Played,
        Status::Retired,
        Status::Wishlist,
        Status::None,
    ] {
        assert!(status_steps(playing, never).is_err());
    }
    assert!(status_reached(
        read(true, Some(Status::Abandoned), false, true),
        Status::Abandoned
    ));
    assert!(!status_reached(
        read(true, Some(Status::Abandoned), true, false),
        Status::Abandoned
    ));
    assert_eq!(
        read(true, Some(Status::Retired), true, false).status(),
        Some(Status::Retired)
    );
    assert_eq!(read(true, None, false, false).status(), None);
    assert_eq!(read(false, None, false, false).status(), Some(Status::None));
}

#[test]
fn requests_hold_only_what_gamelobbies_may_send() {
    let ok = Values {
        status: Some("completed".into()),
        rating: Some(9),
        started_on: Some("2026-11-03".into()),
        platform: Some(6),
        time_played: Some(3000),
        review: Some(ReviewValue {
            text: "Good".into(),
            spoilers: false,
        }),
        ..Default::default()
    };
    assert_eq!(check_request(&ok, &Values::default()), Ok(()));
    let bad = |edit: fn(&mut Values)| {
        let mut v = ok.clone();
        edit(&mut v);
        check_request(&v, &Values::default()).is_err()
    };
    assert!(check_request(&Values::default(), &Values::default()).is_err());
    assert!(bad(|v| v.status = Some("retired".into())));
    assert!(bad(|v| v.status = Some("wishlist".into())));
    assert!(bad(|v| v.rating = Some(0)));
    assert!(bad(|v| v.rating = Some(11)));
    assert!(bad(|v| v.started_on = Some("03/04/2026".into())));
    assert!(bad(|v| v.platform = Some(0)));
    assert!(bad(|v| v.time_played = Some(-1)));
    assert!(bad(|v| v.time_played = Some(MAX_MINUTES + 1)));
    assert!(bad(|v| v.review = Some(ReviewValue {
        text: " \n".into(),
        spoilers: true
    })));
    assert!(bad(|v| v.review = Some(ReviewValue {
        text: "a\0b".into(),
        spoilers: false
    })));
    let json = r#"{"status":"playing","extra":1}"#;
    assert!(serde_json::from_str::<Values>(json).is_err());
}

fn text(value: &str) -> Option<script::FieldRead<String>> {
    Some(script::FieldRead {
        value: value.into(),
        locked: false,
        cut: false,
    })
}

fn boxed(on: bool) -> Option<script::BoxRead> {
    Some(script::BoxRead { on, locked: false })
}

pub(crate) fn page() -> script::PageFields {
    script::PageFields {
        open: true,
        main: true,
        logs: Some(script::LogsRead {
            count: 1,
            ids: vec!["77".into()],
            current: "77".into(),
        }),
        status: Some(script::StatusParts {
            played: false,
            playing: true,
            backlog: false,
            wishlist: false,
            word: "played".into(),
            input: String::new(),
            selector: true,
        }),
        status_menu: false,
        date_hint: String::new(),
        rating: Some(script::FieldRead {
            value: 0,
            locked: false,
            cut: false,
        }),
        started_on: text("Nov 3, 2026"),
        finished_on: text(""),
        platform: Some(script::PlatformRead {
            options: vec![6, 48, 167],
            selected: vec![],
            other: false,
            multiple: true,
            locked: false,
            menu: false,
        }),
        mastered: boxed(false),
        tracking: Some(script::TrackingRead { open: false }),
        played_hours: text("12"),
        played_minutes: text("5"),
        finished_hours: text(""),
        finished_minutes: text(""),
        sync_sessions: boxed(false),
        review: text("Fine.\r\n"),
        spoilers: boxed(false),
    }
}

#[test]
fn the_page_is_read_field_by_field_and_a_bad_field_never_stops_the_others() {
    let r = interpret(&page(), None);
    assert_eq!(r.values.status.as_deref(), Some("playing"));
    assert_eq!(r.values.rating, Some(0));
    assert_eq!(r.values.started_on.as_deref(), Some("2026-11-03"));
    assert_eq!(r.values.finished_on.as_deref(), Some(""));
    assert_eq!(r.values.platform, Some(0));
    assert_eq!(r.values.time_played, Some(725));
    assert_eq!(r.values.time_to_finish, Some(0));
    assert_eq!(r.values.review.as_ref().unwrap().text, "Fine.");
    assert_eq!(r.learned, Some(DateFormat::MonthDayYear));
    assert_eq!(r.log_id.as_deref(), Some("77"));
    assert!(
        r.states.iter().all(|s| s.can_set && s.known),
        "{:?}",
        r.states
    );

    let mut p = page();
    p.started_on = text("03/04/2026");
    p.rating = None;
    p.sync_sessions = boxed(true);
    p.mastered = Some(script::BoxRead {
        on: true,
        locked: true,
    });
    let r = interpret(&p, None);
    let reason = |f: Field| r.state(f).unwrap().reason;
    assert_eq!(reason(Field::StartedOn), Some(UNCLEAR_DATE));
    assert!(!r.state(Field::StartedOn).unwrap().known);
    assert_eq!(reason(Field::Rating), Some(NO_CONTROL));
    assert_eq!(reason(Field::TimePlayed), Some(JOURNAL_TIME));
    assert_eq!(reason(Field::Mastered), Some(LOCKED));
    assert_eq!(r.values.mastered, Some(true));
    assert!(r.state(Field::Review).unwrap().can_set);
    assert!(r.state(Field::TimeToFinish).unwrap().can_set);
    // Before, a learned format was trusted on its own. Now a date that reads two ways stays unclear
    // unless this page confirms the format.
    let dmy = DateFormat::Numeric(Order::Dmy, '/');
    let r = interpret(&p, Some(dmy));
    assert_eq!(r.values.started_on, None);
    assert_eq!(r.learned, None);
    p.finished_on = text("19/07/2026");
    let r = interpret(&p, Some(dmy));
    assert_eq!(
        r.values.started_on.as_deref(),
        Some("2026-04-03"),
        "a date that reads one way agrees"
    );
    assert_eq!(r.learned, Some(dmy));
    let r = interpret(&p, Some(DateFormat::Numeric(Order::Mdy, '/')));
    assert!(
        r.forget_format,
        "a date the learned format can't read contradicts it"
    );
    assert_eq!(r.learned, Some(dmy));
    p.finished_on = text("");
    p.date_hint = "MM/DD/YYYY".into();
    let r = interpret(&p, Some(dmy));
    assert_eq!(
        r.values.started_on.as_deref(),
        Some("2026-03-04"),
        "the page's own description wins"
    );
    assert!(r.forget_format);

    let mut p = page();
    p.logs.as_mut().unwrap().count = 2;
    p.logs.as_mut().unwrap().ids.push("78".into());
    let r = interpret(&p, None);
    assert!(r.states.iter().all(|s| s.reason == Some(MANY_LOGS)));
    p.logs = None;
    assert!(interpret(&p, None)
        .states
        .iter()
        .all(|s| s.reason == Some(NO_LOGS)));
}

#[test]
fn a_changed_or_unseen_value_is_never_replaced() {
    let r = interpret(&page(), None);
    let word = |w: &str| Value::Word(w.into());
    let shown = word("playing");
    assert_eq!(
        decide(Field::Status, &word("completed"), Some(&shown), &r),
        Decision::Fill
    );
    assert_eq!(
        decide(Field::Status, &word("playing"), Some(&shown), &r),
        Decision::Same
    );
    // Before, a status was replaced only if the window showed it. Playing, Backlog or no status may
    // now be replaced whatever the window showed, since the read at sending decides.
    assert_eq!(
        decide(
            Field::Status,
            &word("completed"),
            Some(&word("backlog")),
            &r
        ),
        Decision::Fill
    );
    assert_eq!(
        decide(Field::Status, &word("completed"), None, &r),
        Decision::Fill
    );
    let mut p = page();
    p.status.as_mut().unwrap().played = true;
    p.status.as_mut().unwrap().playing = false;
    p.status.as_mut().unwrap().word = "shelved".into();
    p.status.as_mut().unwrap().input = "shelved".into();
    let finished = interpret(&p, None);
    assert_eq!(
        decide(Field::Status, &word("completed"), None, &finished),
        Decision::Skip(NOT_SHOWN),
        "a finished status the window didn't show is never replaced"
    );
    assert_eq!(
        decide(
            Field::Status,
            &word("completed"),
            Some(&word("playing")),
            &finished
        ),
        Decision::Skip(CHANGED_THERE)
    );
    assert_eq!(
        decide(
            Field::Status,
            &word("completed"),
            Some(&word("shelved")),
            &finished
        ),
        Decision::Fill
    );
    p.status.as_mut().unwrap().input = "completed".into();
    let unsure = interpret(&p, None);
    assert_eq!(unsure.values.status, None);
    assert_eq!(
        unsure.state(Field::Status).unwrap().reason,
        Some(STATUS_UNSURE)
    );
    assert_eq!(
        decide(Field::Rating, &Value::Number(9), None, &r),
        Decision::Fill,
        "an empty field may be filled even if the window could not show it"
    );
    assert_eq!(
        decide(
            Field::Platform,
            &Value::Number(130),
            Some(&Value::Number(0)),
            &r
        ),
        Decision::Skip(NOT_AMONG)
    );
    let mut p = page();
    p.status.as_mut().unwrap().played = true;
    p.status.as_mut().unwrap().word = "completed".into();
    p.status.as_mut().unwrap().input = "completed".into();
    let r = interpret(&p, None);
    assert!(matches!(
        decide(
            Field::Status,
            &word("playing"),
            Some(&word("completed")),
            &r
        ),
        Decision::Skip(_)
    ));
    let mut p = page();
    p.sync_sessions = boxed(true);
    let r = interpret(&p, None);
    assert_eq!(
        decide(
            Field::TimePlayed,
            &Value::Number(60),
            Some(&Value::Number(725)),
            &r
        ),
        Decision::Skip(JOURNAL_TIME)
    );
    assert_eq!(
        untouched_changed(
            &interpret(&page(), None).values,
            &r.values,
            &[Field::TimePlayed]
        ),
        Vec::<Field>::new()
    );
}

#[test]
fn a_review_longer_than_read_is_never_taken_as_complete() {
    let mut p = page();
    p.review = Some(script::FieldRead {
        value: "Start of a long review".into(),
        locked: false,
        cut: true,
    });
    let r = interpret(&p, None);
    assert_eq!(r.values.review, None);
    assert_eq!(r.state(Field::Review).unwrap().reason, Some(TOO_LONG));
    assert!(
        !r.state(Field::Review).unwrap().known,
        "so it is never replaced"
    );
    let wide = "\u{1F600}".repeat(MAX_REVIEW_CHARS);
    let json = serde_json::json!({ "value": wide, "locked": false });
    let read: script::FieldRead<String> = serde_json::from_value(json).unwrap();
    assert!(
        !read.cut,
        "a review of exactly the limit in wide characters is whole"
    );
}

#[test]
fn the_hidden_status_field_must_not_contradict_the_status_shown() {
    let status = |played: bool, playing: bool, backlog: bool, word: &str, input: &str| {
        let mut p = page();
        let s = p.status.as_mut().unwrap();
        (s.played, s.playing, s.backlog) = (played, playing, backlog);
        s.word = word.into();
        s.input = input.into();
        interpret(&p, None).values.status
    };
    let some = |w: &str| Some(w.to_string());
    assert_eq!(
        status(true, false, false, "completed", "completed"),
        some("completed")
    );
    assert_eq!(
        status(false, true, false, "played", "playing"),
        some("playing"),
        "Playing with its toggle"
    );
    assert_eq!(
        status(false, true, false, "played", ""),
        some("playing"),
        "empty is no contradiction"
    );
    assert_eq!(
        status(false, true, false, "played", "7"),
        some("playing"),
        "nor a number"
    );
    assert_eq!(status(false, false, true, "played", ""), some("backlog"));
    assert_eq!(
        status(false, false, true, "played", "backlog"),
        some("backlog")
    );
    for unsure in [
        status(true, false, false, "completed", "shelved"),
        status(true, false, false, "completed", ""),
        status(true, false, false, "completed", "3"),
        status(true, false, false, "completed", "playing"),
        status(false, true, false, "played", "completed"),
        status(false, false, true, "played", "playing"),
        status(false, false, false, "played", "abandoned"),
    ] {
        assert_eq!(unsure, None);
    }
}

#[test]
fn only_a_game_started_from_pc_stores_is_windows_pc() {
    let s = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter().map(|(a, b)| (a.to_string(), *b)).collect()
    };
    assert_eq!(platform_of(&s(&[("Steam", false)])), Some(WINDOWS_PC));
    assert_eq!(
        platform_of(&s(&[("Steam", false), ("GOG", false)])),
        Some(WINDOWS_PC)
    );
    for unsure in [
        &[("Emulator", false)][..],
        &[("Steam", true)],
        &[("PlayStation", false)],
        &[("Xbox", false)],
        &[("Custom", false)],
        &[("Google Play Games", false)],
        &[("Steam", false), ("PlayStation", false)],
        &[],
    ] {
        assert_eq!(platform_of(&s(unsure)), None, "{unsure:?}");
    }
}

#[test]
fn every_message_of_a_field_is_a_whole_sentence() {
    for text in [
        NO_CONTROL,
        LOCKED,
        UNCLEAR_DATE,
        JOURNAL_TIME,
        MANY_LOGS,
        NO_LOGS,
        TOO_LONG,
        CHANGED_THERE,
        NOT_SHOWN,
        NOT_TAKEN,
        STATUS_UNSURE,
        NO_FORMAT,
        NOT_AMONG,
    ] {
        assert!(text.ends_with('.') && text.chars().next().unwrap().is_uppercase());
    }
    assert_eq!(JOURNAL_TIME, "Backloggd counts your journal days.");
}
