use super::job::{self, DriveError, Host, JobInput, Outcome};
use super::plan::*;
use super::plan::{verdict, visit_ends, Verdict};
use super::script::{self, Op, Point};
use super::store;
use super::*;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use url::Url;

const H: i64 = 3_600_000;
const JULY_1: i64 = 1_782_864_000_000;

#[test]
fn sessions_are_matched_by_id_and_start_never_by_id_alone() {
    let known = |key, session_id, started_at, game: &str| Known {
        key,
        session_id,
        started_at,
        first_started_at: started_at,
        game_id: game.into(),
        present: true,
    };
    let live = |id, game: &str, started_at, edited| Live {
        id,
        game_id: game.into(),
        started_at,
        edited,
    };
    let ledger = [
        known(1, 10, 1000, "a"),
        known(2, 11, 2000, "a"),
        known(3, 12, 3000, "b"),
    ];
    assert_eq!(
        match_sessions(&[live(10, "z", 1000, false)], &ledger),
        vec![Some(1)]
    );
    assert_eq!(
        match_sessions(&[live(11, "a", 9000, false)], &ledger),
        vec![None]
    );
    assert_eq!(
        match_sessions(&[live(11, "a", 2500, true)], &ledger),
        vec![Some(2)]
    );
    assert_eq!(
        match_sessions(&[live(99, "b", 3000, false)], &ledger),
        vec![Some(3)]
    );
    assert_eq!(
        match_sessions(&[live(99, "q", 3000, false)], &ledger),
        vec![Some(3)]
    );
    let both = match_sessions(
        &[live(11, "a", 9000, false), live(50, "a", 2000, false)],
        &ledger,
    );
    assert_eq!(both, vec![None, Some(2)]);
    let twins = [known(1, 10, 1000, "a"), known(2, 11, 1000, "b")];
    assert_eq!(
        match_sessions(&[live(77, "c", 1000, false)], &twins),
        vec![None]
    );
    assert_eq!(
        match_sessions(
            &[live(10, "a", 1000, false), live(10, "a", 1000, false)],
            &ledger
        ),
        vec![Some(1), None]
    );
}

#[test]
fn owed_minutes_carry_remainders_exactly() {
    assert_eq!(owed(0, 59, 0), 0);
    assert_eq!(owed(0, 60, 0), 1);
    assert_eq!(owed(90, 0, 1), 0);
    assert_eq!(owed(90, 30, 1), 1);
    assert_eq!(owed(60, 0, 5), 0);
    assert_eq!(uncredited(100, 40), 60);
    assert_eq!(uncredited(30, 40), 0);
    assert!(eligible_now(Some(&GameInfo::default()), 10, 10));
    assert!(!eligible_now(Some(&GameInfo::default()), 9, 10));
    assert!(!eligible_now(
        Some(&GameInfo {
            hidden: true,
            ..Default::default()
        }),
        10,
        0
    ));
    assert!(!eligible_now(
        Some(&GameInfo {
            excluded: true,
            ..Default::default()
        }),
        10,
        0
    ));
    assert!(!eligible_now(None, 10, 0));
}

#[test]
fn pauses_and_states_are_bounded() {
    assert_eq!(job_gap_ms(0), 3 * 60_000);
    assert_eq!(job_gap_ms(1), 6 * 60_000);
    assert_eq!(job_gap_ms(50), 6 * H);
    assert_eq!(entry_backoff_ms(1), 5 * 60_000);
    assert!(entry_backoff_ms(100) <= 24 * H);
    assert!(settled(false, Some(JULY_1 - SETTLE_MS), JULY_1));
    assert!(!settled(false, Some(JULY_1 - SETTLE_MS + 1), JULY_1));
    assert!(!settled(true, None, JULY_1));
    for s in EntryState::ALL {
        assert_eq!(EntryState::parse(s.as_str()), Some(s));
    }
    assert_eq!(
        retry_action(EntryState::Failed, false),
        RetryAction::Requeue
    );
    assert_eq!(
        retry_action(EntryState::NeedsGame, false),
        RetryAction::FindGame
    );
    assert_eq!(retry_action(EntryState::Failed, true), RetryAction::Noop);
    for s in [EntryState::Waiting, EntryState::Sending, EntryState::Sent] {
        assert_eq!(retry_action(s, false), RetryAction::Noop);
    }
    assert_eq!(retry_action(EntryState::Check, true), RetryAction::Refuse);
    assert_eq!(
        Unit::decode(&Unit::Page("hades".into()).encode()),
        Some(Unit::Page("hades".into()))
    );
    assert_eq!(Unit::decode("page:../x"), None);
}

#[test]
fn days_and_months_are_strict() {
    assert_eq!(day_at_offset(JULY_1, 0), "2026-07-01");
    assert_eq!(day_at_offset(JULY_1 - 1, 60), "2026-07-01");
    for bad in ["2026-7-01", "2026-13-01", "20260701", ""] {
        assert_eq!(parse_day(bad), None, "{bad}");
    }
    assert_eq!(months_back("2027-01-02", "2026-12-31"), Some(1));
    assert_eq!(months_back("2026-07-15", "2026-08-01"), None);
}

#[test]
fn user_pages_are_normalised_but_slugs_stay_plain() {
    for (raw, want) in [
        ("hades", "hades"),
        (" Hades ", "hades"),
        ("https://backloggd.com/games/hades/", "hades"),
        ("http://backloggd.com/games/hades/", "hades"),
        ("backloggd.com/games/hades", "hades"),
        ("www.backloggd.com/games/Hades/", "hades"),
        ("https://backloggd.com/games/hades/?ref=x", "hades"),
        ("https://backloggd.com/games/hades/#reviews", "hades"),
    ] {
        assert_eq!(parse_user_page(raw), Ok(want.to_string()), "{raw}");
    }
    for bad in [
        "https://evil.com/games/hades/",
        "https://backloggd.com.evil.com/games/hades/",
        "ftp://backloggd.com/games/hades/",
        "https://backloggd.com/u/someone/",
        "https://backloggd.com:8443/games/hades/",
        "https://a@backloggd.com/games/hades/",
        "https://backloggd.com/games/ha_des/",
        "https://backloggd.com/games/hades/extra/",
        "javascript:alert(1)",
        "hades game",
        "",
    ] {
        assert!(parse_user_page(bad).is_err(), "{bad}");
    }
    assert_eq!(
        slug_from_igdb_url("https://www.igdb.com/games/hades"),
        Some("hades".into())
    );
    assert_eq!(slug_from_igdb_url("https://evil.com/games/hades"), None);
    assert!(valid_username("Player_1.x") && !valid_username("a/b"));
}

#[test]
fn user_names_never_reach_the_log() {
    assert_eq!(
        redact("backloggd.com/u/alice/games/"),
        "backloggd.com/u/(user)/games/"
    );
    assert_eq!(
        redact("HTTP 404 for Document (backloggd.com/u/bob)"),
        "HTTP 404 for Document (backloggd.com/u/(user))"
    );
    assert_eq!(redact("/u/x /u/y"), "/u/(user) /u/(user)");
    assert_eq!(
        redact("backloggd.com/games/hades/"),
        "backloggd.com/games/hades/"
    );
    let driver = include_str!("driver.rs");
    assert!(driver.contains("plan::redact(&devtools::place(url.as_str()))"));
    assert!(driver.contains("plan::redact(&line)"));
    assert!(include_str!("job.rs").contains("plan::redact(&p.facts.path)"));
}

#[test]
fn the_window_shows_backloggd_only_and_checks_where_it_landed() {
    let ok = |u: &str| navigation_allowed(&Url::parse(u).unwrap());
    assert!(ok("https://backloggd.com/") && ok("https://www.backloggd.com/games/hades/"));
    for bad in [
        "http://backloggd.com/",
        "https://backloggd.com:8443/",
        "https://user@backloggd.com/",
        "https://api.backloggd.com/",
        "https://backloggd.com.evil.com/",
        "https://challenges.cloudflare.com/",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "steam://run/1",
    ] {
        assert!(!ok(bad), "{bad}");
    }
    assert!(native_nav_ok("about:blank", true) && !native_nav_ok("about:blank", false));
    assert!(!native_nav_ok("https://exa mple.com", true));
    assert!(same_page("/games/hades/", "/games/hades"));
    assert!(!same_page("/games/hades/", "/"));
    assert_eq!(title("www.backloggd.com"), "Backloggd – www.backloggd.com");
}

fn facts(genuine: bool, consent: Consent, signed_in: bool, login: bool, path: &str) -> PageFacts {
    PageFacts {
        genuine,
        consent,
        signed_in,
        user: signed_in.then(|| "player".to_string()),
        login,
        path: path.into(),
    }
}

#[test]
fn page_snapshots_decide_conservatively() {
    let home = facts(true, Consent::None, true, false, "/");
    assert_eq!(
        verdict(true, &home, true),
        Verdict::Ready {
            user: Some("player".into())
        }
    );
    assert_eq!(
        verdict(true, &facts(false, Consent::None, true, false, "/"), true),
        Verdict::Needs(NeedReason::Page)
    );
    assert_eq!(
        verdict(false, &home, true),
        Verdict::Needs(NeedReason::Page)
    );
    assert_eq!(
        verdict(true, &facts(true, Consent::Decline, true, false, "/"), true),
        Verdict::DeclineConsent
    );
    assert_eq!(
        verdict(
            true,
            &facts(true, Consent::Blocked, true, false, "/"),
            false
        ),
        Verdict::Needs(NeedReason::Page)
    );
    assert_eq!(
        verdict(true, &facts(true, Consent::None, false, false, "/"), true),
        Verdict::Needs(NeedReason::SignedOut)
    );
    let profile = facts(true, Consent::None, false, false, "/u/player/");
    assert_eq!(
        watch_step(None, true, Some(&home), false),
        WatchStep::SignedIn("player".into())
    );
    assert_eq!(
        watch_step(None, true, Some(&profile), true),
        WatchStep::GoHome
    );
    assert_eq!(
        watch_step(Some(NeedReason::Page), true, Some(&profile), false),
        WatchStep::Resolved
    );
    assert_eq!(
        watch_step(Some(NeedReason::SignedOut), true, Some(&profile), false),
        WatchStep::Wait
    );
    assert_eq!(
        watch_step(Some(NeedReason::OtherAccount), true, Some(&home), true),
        WatchStep::SignedIn("player".into())
    );
}

fn controls(counts: &[(&str, u32)], active: &[&str]) -> StatusControls {
    StatusControls {
        known: false,
        counts: counts.iter().map(|(w, n)| (w.to_string(), *n)).collect(),
        active: active.iter().map(|w| w.to_string()).collect(),
    }
}

const ALL_WORDS: [(&str, u32); 5] = [
    ("playing", 1),
    ("played", 1),
    ("completed", 1),
    ("backlog", 1),
    ("wishlist", 1),
];

#[test]
fn no_status_needs_positive_evidence() {
    assert_eq!(read_status(&controls(&ALL_WORDS, &[])), Status::Unknown);
    assert_eq!(
        read_status(&controls(&ALL_WORDS, &["backlog", "wishlist"])),
        Status::Backlog
    );
    assert_eq!(
        read_status(&controls(&ALL_WORDS, &["wishlist"])),
        Status::Wishlist
    );
    assert_eq!(
        read_status(&controls(&ALL_WORDS, &["playing", "backlog"])),
        Status::Playing
    );
    assert_eq!(
        read_status(&controls(&ALL_WORDS, &["playing", "completed"])),
        Status::Completed
    );
    assert_eq!(
        read_status(&controls(&ALL_WORDS, &["completed", "played"])),
        Status::Played
    );
    let unknown = first_plan(
        FirstEvidence {
            already_logged: false,
            status_owed: false,
            status: Status::Unknown,
            started_on_empty: true,
            earlier_play: false,
            playing_allowed: true,
        },
        &controls(&ALL_WORDS, &[]),
    );
    assert_eq!(
        unknown,
        FirstPlan {
            first: true,
            set_playing: false,
            status_not_set: true
        }
    );
    let backlog = first_plan(
        FirstEvidence {
            already_logged: false,
            status_owed: false,
            status: Status::Backlog,
            started_on_empty: true,
            earlier_play: false,
            playing_allowed: true,
        },
        &controls(&ALL_WORDS, &["backlog"]),
    );
    assert_eq!(
        backlog,
        FirstPlan {
            first: true,
            set_playing: true,
            status_not_set: false
        }
    );
    let playing = first_plan(
        FirstEvidence {
            already_logged: false,
            status_owed: false,
            status: Status::Playing,
            started_on_empty: true,
            earlier_play: false,
            playing_allowed: true,
        },
        &controls(&ALL_WORDS, &["playing"]),
    );
    assert!(playing.first && !playing.set_playing);
    for s in [Status::Completed, Status::Played] {
        let p = first_plan(
            FirstEvidence {
                already_logged: false,
                status_owed: false,
                status: s,
                started_on_empty: true,
                earlier_play: false,
                playing_allowed: true,
            },
            &controls(&ALL_WORDS, &["completed"]),
        );
        assert_eq!(p, FirstPlan::default());
    }
    assert!(earlier_play("2026-07-15", Some("2026-06"), false));
    assert!(earlier_play("2026-07-15", None, false));
    assert!(!earlier_play("2026-07-15", Some("2026-07"), false));
    assert!(entries_as_expected(
        &["2026-07-01".into()],
        &["2026-07-03".into(), "2026-07-01".into()],
        "2026-07-03"
    ));
    assert!(!entries_as_expected(
        &[],
        &["2026-07-04".into()],
        "2026-07-03"
    ));
    assert!(!entries_as_expected(
        &[],
        &["2026-07-03".into(), "2026-07-04".into()],
        "2026-07-03"
    ));
    assert!(script::PAGE_JS.contains("startedOnEmpty: !!started && value.trim() === ''"));
}

#[test]
fn an_attempt_with_an_unknown_outcome_is_settled_by_reading_the_day() {
    assert_eq!(resolve(30, 75, 75), Resolution::Done);
    assert_eq!(resolve(30, 75, 30), Resolution::Retry);
    assert_eq!(resolve(30, 75, 90), Resolution::Check);
}

#[test]
fn malicious_or_broken_script_results_are_refused() {
    let good = r#"{"genuine":true,"consent":"none","signedIn":true,"user":"player","login":false,"path":"/","visible":"visible","ready":"complete"}"#;
    assert!(script::probe(good).unwrap().facts.signed_in);
    for bad in [
        "null".to_string(),
        "[]".into(),
        "{".into(),
        r#"{"error":"script"}"#.into(),
        good.replace("\"none\"", "\"maybe\""),
        good.replace("\"player\"", "\"../admin\""),
        good.replace("\"/\"", "\"https://evil.com/\""),
        good.replace("\"genuine\":true", "\"genuine\":1"),
        good.replace('}', ",\"extra\":1}"),
        format!("{{\"pad\":\"{}\"}}", "x".repeat(70_000)),
    ] {
        assert!(script::probe(&bad).is_err(), "{bad:.80}");
    }
    let rect = |x: &str| {
        script::rect(&format!(
            r#"{{"found":true,"x":{x},"y":10,"w":20,"h":20,"vw":1280,"vh":900}}"#
        ))
    };
    assert_eq!(rect("640").unwrap(), Some(Point { x: 640.0, y: 10.0 }));
    for bad in ["-1", "1280", "null", "1e309"] {
        assert!(rect(bad).is_err(), "{bad}");
    }
    assert!(script::game(r#"{"logButton":false,"baseLinks":["/games/x/?a=1"]}"#).is_err());
    let editor = |counts: &str, active: &str| {
        script::editor(&format!(
            r#"{{"open":true,"filled":true,"startedOnEmpty":true,"status":{{"known":false,"counts":{counts},"active":{active}}}}}"#
        ))
    };
    assert!(editor(r#"{"playing":1}"#, "[]").is_ok());
    assert!(editor(r#"{"hacked":1}"#, "[]").is_err());
    assert!(editor(r#"{"playing":1}"#, r#"["completed"]"#).is_err());
    let cal = |days: &str, any: bool, target_entry: bool| {
        script::calendar(&format!(
            r#"{{"entryDays":{days},"ready":true,"month":"2026-07","anyEntry":{any},"target":true,"targetEntry":{target_entry},"earlierEntry":false}}"#
        ))
    };
    assert!(cal(r#"["2026-07-03"]"#, true, true).is_ok());
    assert!(cal("[]", true, false).is_err());
    assert!(cal(r#"["2026-07-03"]"#, false, false).is_err());
    assert!(cal(r#"["July"]"#, true, false).is_err());
    assert!(cal("[]", false, true).is_err());
    let lines = script::structure(
        r#"{"items":[{"tag":"button","id":"s","classes":["btn"],"attrs":["data-status"]}],"form":{"method":true,"actionId":false,"remove":true}}"#,
    )
    .unwrap();
    assert_eq!(
        lines,
        vec![
            "form: hidden _method input yes, action ends in an id no, delete control yes"
                .to_string(),
            "button#s.btn [data-status]".to_string()
        ]
    );
    assert!(script::structure(
        r#"{"items":[{"tag":"button","id":"a@b.com","classes":[],"attrs":[]}],"form":{"method":false,"actionId":false,"remove":false}}"#
    )
    .is_err());
}

#[test]
fn scripts_get_json_arguments_and_clicks_hit_their_target() {
    let built = script::build(
        Op::Calendar,
        &json!({ "day": "2026-07-01'); alert(1); ('" }),
    );
    assert!(built.ends_with(r#")("calendar",{"day":"2026-07-01'); alert(1); ('"})"#));
    let js = script::PAGE_JS;
    assert!(js.contains("DAY.test(day)"));
    assert!(js.contains("behavior: 'instant'"));
    assert!(js.contains("document.elementFromPoint(x, y)"));
    assert!(js.contains("if (!hit) return { found: false"));
    assert!(js.contains("if (hit !== el && !el.contains(hit)) return { found: false"));
    let table = &js[js.find("var SEL = {").unwrap()..js.find("var STATUS_WORDS").unwrap()];
    for selector in [
        "#welcome-banner a[href^=\"/u/\"]",
        "#user_login",
        "nav-bar-search",
        "csrf-token",
        ".fc-consent-root",
        ".fc-cta-do-not-consent",
        ".side-section .d-none.d-md-flex .log-editor-btn",
        ".side-section p a[href^='/games/']",
        "#journal-game-modal",
        "#journal-nav",
        "#jump-to-today",
        "#month-prev",
        "#playthrough-modal-content",
        "#play_date_hours",
        "#play_date_minutes",
        "#is_start_session",
        "label[for='is_start_session']",
        "#play-date-update",
        "#started-on-datepicker",
        "#btn-save-log",
        "/open-date-modal/",
    ] {
        assert!(table.contains(selector), "{selector}");
    }
    for source in [
        include_str!("job.rs"),
        include_str!("driver.rs"),
        include_str!("mod.rs"),
        include_str!("store.rs"),
    ] {
        for selector in [
            "#btn-save-log",
            "#play_date_hours",
            ".log-editor-btn",
            "#user_login",
        ] {
            assert!(!source.contains(selector), "{selector}");
        }
    }
    assert!(!js.contains("innerText") && !js.contains("password") && !js.contains("cookie"));
}

#[test]
fn the_window_is_built_locked_down() {
    let source = include_str!("driver.rs").replace("\r\n", "\n");
    let build = &source[source.find("WebviewWindowBuilder::new(app, LABEL").unwrap()..];
    let build = &build[..build.find(".build()").unwrap()];
    for needed in [
        "WebviewUrl::External(blank)",
        ".data_directory(profile)",
        ".devtools(false)",
        ".disable_drag_drop_handler()",
        ".on_new_window(|_, _| NewWindowResponse::Deny)",
        ".on_download(|_, _| false)",
        ".on_navigation(",
        ".visible(show)",
        ".focused(show)",
        ".min_inner_size(1200.0",
    ] {
        assert!(build.contains(needed), "{needed}");
    }
    for refused in [
        "initialization_script",
        "user_agent",
        "additional_browser_args",
        "incognito",
        ".parent(",
    ] {
        assert!(!build.contains(refused), "{refused}");
    }
    let harden = &source[source.find("fn harden_webview2").unwrap()..];
    let harden = &harden[..harden.find("#[cfg(not(windows))]").unwrap()];
    for needed in [
        "plan::native_nav_ok(&uri, blank_ok)",
        "COREWEBVIEW2_PERMISSION_STATE_DENY",
        "add_LaunchingExternalUriScheme(",
        "SetAreDefaultContextMenusEnabled(false)",
        "SetAreBrowserAcceleratorKeysEnabled(false)",
    ] {
        assert!(harden.contains(needed), "{needed}");
    }
    assert!(!harden.contains("SetCancel(false)") && !harden.contains("UserAgent"));
    let code = &source[..source
        .find("#[cfg(not(windows))]\npub async fn execute")
        .unwrap()];
    assert!(!code.contains("\"Runtime."));
    assert!(source.contains("Tauri injects its core scripts (the IPC bridge) into every webview"));
    assert!(!crate::windows::is_main_label(driver::LABEL));
    assert!(include_str!("../idle.rs").contains("app.get_webview_window(MAIN)"));
    assert!(include_str!("../tray.rs").contains("if window.label() != MAIN"));
    assert!(include_str!("mod.rs").contains("now - watch_started > NEEDS_YOU_HIDDEN_MS"));
}

const NAMES: [&str; 19] = script::TARGETS;

/// A log on the simulated site, as Backloggd's full log editor shows it. `None` is a control the
/// page doesn't have.
#[derive(Clone, Debug, Default)]
struct Form {
    logs: Vec<String>,
    played: bool,
    kind: &'static str,
    playing: bool,
    backlog: bool,
    wishlist: bool,
    no_selector: bool,
    rating: Option<u8>,
    started: Option<String>,
    finished: Option<String>,
    /// How the datepickers show a day after the field is left; `None` keeps what was typed.
    shows: Option<fields::DateFormat>,
    options: Vec<u32>,
    selected: Vec<u32>,
    mastered: bool,
    tracking_open: bool,
    played_h: String,
    played_m: String,
    fin_h: String,
    fin_m: String,
    sync: bool,
    review: String,
    spoilers: bool,
    /// Fields (by key) shown as locked, and fields that ignore what is typed or clicked.
    locked: Vec<&'static str>,
    refuse: Vec<&'static str>,
    menu: bool,
    /// Looks before the status window opens after its button is clicked; `None` never opens it.
    menu_delay: Option<u32>,
    menu_pending: Option<u32>,
    platform_menu: bool,
    /// Backloggd fills in the finished day by itself when a finished status is chosen.
    auto_finished: bool,
    /// A field (by key) that Save drops.
    partial: Option<&'static str>,
    focused: Option<&'static str>,
    /// Choosing a finished status switches Playing off by itself.
    finish_clears_playing: bool,
    /// What the start date picker says about its format.
    hint: &'static str,
    /// The hidden status field shows another word than the label.
    status_input: Option<&'static str>,
}

/// The field (by key) a control or typed field belongs to.
fn control_key(name: &str) -> &'static str {
    match name {
        "statusSelector" | "playType" | "toggle" => "status",
        "platformToggle" | "platformOption" => "platform",
        "rating" => "rating",
        "mastered" => "mastered",
        "spoilers" => "spoilers",
        "tracking" => "",
        other => typed_key(other),
    }
}

impl Form {
    /// Copies one field (by key) from the editor to the log Backloggd keeps.
    fn keep(&mut self, from: &Form, key: &str) {
        match key {
            "status" => {
                (
                    self.played,
                    self.kind,
                    self.playing,
                    self.backlog,
                    self.wishlist,
                ) = (
                    from.played,
                    from.kind,
                    from.playing,
                    from.backlog,
                    from.wishlist,
                )
            }
            "rating" => self.rating = from.rating,
            "mastered" => self.mastered = from.mastered,
            "spoilers" => self.spoilers = from.spoilers,
            "platform" => self.selected = from.selected.clone(),
            "startedOn" => self.started = from.started.clone(),
            "finishedOn" => self.finished = from.finished.clone(),
            "timePlayed" => {
                (self.played_h, self.played_m) = (from.played_h.clone(), from.played_m.clone())
            }
            "timeToFinish" => (self.fin_h, self.fin_m) = (from.fin_h.clone(), from.fin_m.clone()),
            "review" => self.review = from.review.clone(),
            _ => {}
        }
    }
}

fn form() -> Form {
    Form {
        logs: vec!["77".into()],
        playing: true,
        rating: Some(0),
        started: Some("Jul 3, 2026".into()),
        finished: Some(String::new()),
        shows: Some(fields::DateFormat::MonthDayYear),
        options: vec![6, 48, 167],
        menu_delay: Some(1),
        ..Default::default()
    }
}

fn typed_key(field: &str) -> &'static str {
    match field {
        "startedOn" => "startedOn",
        "finishedOn" => "finishedOn",
        "playedHours" | "playedMinutes" => "timePlayed",
        "finishedHours" | "finishedMinutes" => "timeToFinish",
        "review" => "review",
        _ => "",
    }
}

impl Form {
    fn text(&mut self, field: &str) -> Option<&mut String> {
        match field {
            "startedOn" => self.started.as_mut(),
            "finishedOn" => self.finished.as_mut(),
            "playedHours" => Some(&mut self.played_h),
            "playedMinutes" => Some(&mut self.played_m),
            "finishedHours" => Some(&mut self.fin_h),
            "finishedMinutes" => Some(&mut self.fin_m),
            "review" => Some(&mut self.review),
            _ => None,
        }
    }

    fn locks(&self, key: &str) -> bool {
        self.locked.contains(&key)
    }

    fn refuses(&self, key: &str) -> bool {
        self.refuse.contains(&key)
    }

    fn answer(&mut self) -> Value {
        if let Some(n) = self.menu_pending {
            if n == 0 {
                self.menu = true;
                self.menu_pending = None;
            } else {
                self.menu_pending = Some(n - 1);
            }
        }
        let text = |v: &Option<String>, key: &str| {
            v.as_ref()
                .map(|v| json!({ "value": v, "locked": self.locks(key) }))
        };
        let plain = |v: &str, key: &str| json!({ "value": v, "locked": self.locks(key) });
        json!({
            "open": true, "main": true,
            "logs": { "count": self.logs.len(), "ids": self.logs, "current": self.logs.first().cloned().unwrap_or_default() },
            "status": {
                "played": self.played, "playing": self.playing, "backlog": self.backlog,
                "wishlist": self.wishlist, "word": if self.played { self.kind } else { "played" },
                "input": self.status_input.unwrap_or(if self.played { self.kind } else if self.playing { "playing" } else { "" }),
                "selector": !self.no_selector
            },
            "dateHint": self.hint,
            "statusMenu": self.menu,
            "rating": self.rating.map(|v| json!({ "value": v, "locked": self.locks("rating") })),
            "startedOn": text(&self.started, "startedOn"),
            "finishedOn": text(&self.finished, "finishedOn"),
            "platform": {
                "options": self.options, "selected": self.selected, "other": false,
                "multiple": true, "locked": self.locks("platform"), "menu": self.platform_menu
            },
            "mastered": { "on": self.mastered, "locked": self.locks("mastered") },
            "tracking": { "open": self.tracking_open },
            "playedHours": plain(&self.played_h, "timePlayed"),
            "playedMinutes": plain(&self.played_m, "timePlayed"),
            "finishedHours": plain(&self.fin_h, "timeToFinish"),
            "finishedMinutes": plain(&self.fin_m, "timeToFinish"),
            "syncSessions": { "on": self.sync, "locked": false },
            "review": plain(&self.review, "review"),
            "spoilers": { "on": self.spoilers, "locked": self.locks("review") }
        })
    }

    fn present(&self, name: &str, arg: &Value) -> bool {
        match name {
            "statusSelector" => !self.no_selector,
            "playType" => self.menu,
            "toggle" => true,
            "rating" => self.rating.is_some() && arg["n"].as_u64().is_some_and(|n| n <= 10),
            "platformToggle" => true,
            "platformOption" => {
                self.platform_menu
                    && arg["id"]
                        .as_u64()
                        .is_some_and(|id| self.options.contains(&(id as u32)))
            }
            "mastered" | "tracking" | "spoilers" => true,
            _ => false,
        }
    }

    fn click(&mut self, name: &str, arg: &Value, today: &str) {
        let key = match name {
            "statusSelector" | "playType" | "toggle" => "status",
            "platformToggle" | "platformOption" => "platform",
            "spoilers" => "review",
            other => other,
        };
        if self.refuses(key) && name != "platformToggle" && name != "statusSelector" {
            return;
        }
        match name {
            "statusSelector" => self.menu_pending = self.menu_delay,
            "playType" => {
                let word = arg["word"].as_str().unwrap();
                self.kind = Status::WORDS.iter().find(|(w, _)| *w == word).unwrap().0;
                self.played = true;
                self.menu = false;
                if self.finish_clears_playing && word != "played" {
                    self.playing = false;
                }
                if self.auto_finished && self.finished.as_deref() == Some("") {
                    self.finished = self.shows.and_then(|f| f.write(today));
                }
            }
            "toggle" => match arg["word"].as_str().unwrap() {
                "playing" => self.playing = !self.playing,
                "backlog" => self.backlog = !self.backlog,
                _ => self.wishlist = !self.wishlist,
            },
            "rating" => self.rating = Some(arg["n"].as_u64().unwrap() as u8),
            "platformToggle" => self.platform_menu = !self.platform_menu,
            "platformOption" => {
                let id = arg["id"].as_u64().unwrap() as u32;
                if self.selected.contains(&id) {
                    self.selected.retain(|p| *p != id);
                } else if self.selected.is_empty() {
                    self.selected.push(id);
                }
            }
            "mastered" => self.mastered = !self.mastered,
            "tracking" => self.tracking_open = true,
            "spoilers" => self.spoilers = !self.spoilers,
            _ => unreachable!(),
        }
    }

    fn leave(&mut self, field: &str) {
        self.focused = None;
        let shows = self.shows;
        if let (Some(format), Some(text)) = (shows, self.text(field)) {
            if field == "startedOn" || field == "finishedOn" {
                *text = match format.parse(text).or_else(|| fields::ISO.parse(text)) {
                    Some(day) => format.write(&day).unwrap(),
                    None => String::new(),
                };
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum SaveMode {
    #[default]
    Works,
    Lost,
    Silent,
}

type Profile = BTreeMap<(String, String, String), i64>;
type Change = fn(&mut Form);

#[derive(Default)]
struct Site {
    genuine: bool,
    user: String,
    consent: &'static str,
    decline_button: bool,
    pages: HashSet<String>,
    moved: HashMap<String, String>,
    path: String,
    on_host: bool,
    editor_open: bool,
    fill_after: u32,
    known: bool,
    counts: BTreeMap<String, u32>,
    active: Vec<String>,
    playing_works: bool,
    started_on_empty: bool,
    journal: bool,
    month: String,
    today: String,
    profile: Profile,
    draft: BTreeMap<String, i64>,
    unsaved: HashSet<String>,
    dialog_day: Option<String>,
    dialog_open: bool,
    dialog_wait: u32,
    dialog_never: bool,
    stray_load_after: Option<u32>,
    wrong_day: bool,
    bad_day: Option<String>,
    covered: HashSet<&'static str>,
    covered_for: HashMap<&'static str, u32>,
    loads: u32,
    hours: String,
    minutes: String,
    focused: Option<&'static str>,
    start_checked: bool,
    started_days: Vec<String>,
    save_mode: SaveMode,
    saved_clicked: bool,
    last_rect: Option<(String, Option<String>)>,
    clicks: Vec<String>,
    day_clicks_while_loading: u32,
    fail_after: Option<u32>,
    fail_cancel: bool,
    calls: u32,
    lag: bool,
    stale: Option<CalSnap>,
    refuse: Option<(u32, Stop)>,
    navigations: u32,
    /// The log as Backloggd keeps it, and the editor's copy while it is open.
    form: Option<Form>,
    editing: Option<Form>,
    last_arg: Value,
    form_reads: u32,
    /// After this many looks at the editor, something changes in it.
    drift: Option<(u32, Change)>,
    /// After this many looks at the editor, the session ends and the sign-in page shows.
    sign_out_after: Option<u32>,
    /// The page puts a control GameLobbies never clicks where Save should be.
    swap_save: bool,
    /// Fields (by key) Backloggd keeps the moment they change, without Save.
    instant: Vec<&'static str>,
    /// The simulated clock, moved by sleeps.
    clock: u64,
    /// For this long after a change, a reload still shows the log from before it.
    stale_ms: u64,
    stale_log: Option<(Form, u64)>,
    /// After this many calls, the session ends and the sign-in page shows.
    sign_out_at: Option<u32>,
    /// Every change made to the editor, as (control, whether the send was stored as committing).
    changes: Vec<(String, bool)>,
    committed: bool,
    /// How often the job said Playing was set, and the games that then changed here.
    playing_remembered: u32,
    playing_changed: Vec<String>,
    /// An edition's page (by slug) that links to its base game's page.
    bases: HashMap<String, String>,
}

impl Site {
    /// The log Backloggd keeps changes: a reload shows the old one for a while.
    fn kept_changes(&mut self, key: &str) {
        let (Some(edited), Some(kept)) = (self.editing.clone(), self.form.as_mut()) else {
            return;
        };
        if self.stale_log.is_none() {
            self.stale_log = Some((kept.clone(), 0));
        }
        kept.keep(&edited, key);
        if let Some((_, at)) = self.stale_log.as_mut() {
            *at = self.clock;
        }
    }

    fn changed(&mut self, what: &str) {
        let committed = self.committed;
        self.changes.push((what.to_string(), committed));
        let key = control_key(what);
        if self.instant.contains(&key) {
            self.kept_changes(key);
        }
        if what == "playType" && self.instant.contains(&"finishedOn") {
            self.kept_changes("finishedOn");
        }
    }
}

#[derive(Clone, Debug)]
struct CalSnap {
    ready: bool,
    month: String,
    entries: std::collections::BTreeSet<String>,
}

impl CalSnap {
    fn answer(&self, day: &str) -> Value {
        let days: Vec<&String> = self
            .entries
            .iter()
            .filter(|d| d.starts_with(&self.month))
            .collect();
        json!({
            "entryDays": days, "ready": self.ready, "month": self.month,
            "anyEntry": !days.is_empty(),
            "target": day.starts_with(&self.month),
            "targetEntry": day.starts_with(&self.month) && self.entries.contains(day),
            "earlierEntry": days.iter().any(|d| d.as_str() < day),
        })
    }
}

fn slug_of_path(path: &str) -> String {
    path.trim_start_matches("/games/")
        .trim_end_matches('/')
        .to_string()
}

fn prev_month(m: &str) -> String {
    let (y, mo, _) = parse_day(&format!("{m}-01")).unwrap();
    if mo == 1 {
        format!("{:04}-12", y - 1)
    } else {
        format!("{y:04}-{:02}", mo - 1)
    }
}

impl Site {
    fn key(&self, day: &str) -> (String, String, String) {
        (self.user.clone(), slug_of_path(&self.path), day.to_string())
    }

    fn saved(&self, day: &str) -> Option<i64> {
        self.profile.get(&self.key(day)).copied()
    }

    fn has_entry(&self, day: &str) -> bool {
        self.saved(day).is_some() || self.draft.contains_key(day) || self.unsaved.contains(day)
    }

    fn answer(&mut self, op: Op, arg: &Value) -> Value {
        match op {
            Op::Probe => {
                let home = self.path == "/";
                let signed = home && !self.user.is_empty();
                let consent = if self.consent == "none" {
                    "none"
                } else if self.decline_button {
                    "decline"
                } else {
                    "blocked"
                };
                json!({
                    "genuine": self.genuine, "consent": consent, "signedIn": signed,
                    "user": signed.then(|| self.user.clone()), "login": self.path == "/login/",
                    "path": self.path, "visible": "visible", "ready": "complete"
                })
            }
            Op::Game => {
                let slug = slug_of_path(&self.path);
                let bases: Vec<String> = self
                    .bases
                    .get(&slug)
                    .map(|b| format!("/games/{b}/"))
                    .into_iter()
                    .collect();
                json!({ "logButton": self.pages.contains(&slug), "baseLinks": bases })
            }
            Op::Editor => {
                if self.editor_open && self.fill_after > 0 {
                    self.fill_after -= 1;
                    return json!({
                        "open": true, "filled": false, "startedOnEmpty": false,
                        "status": { "known": self.known, "counts": {}, "active": [] }
                    });
                }
                json!({
                    "open": self.editor_open, "filled": self.editor_open,
                    "startedOnEmpty": self.started_on_empty,
                    "status": { "known": self.known, "counts": self.counts, "active": self.active }
                })
            }
            Op::Calendar => {
                let day = arg["day"].as_str().unwrap_or("").to_string();
                match self.stale.take() {
                    Some(old) => old.answer(&day),
                    None => self.snap().answer(&day),
                }
            }
            Op::Watch => json!({ "loads": self.loads, "ok": true }),
            Op::Dialog => {
                if self.dialog_wait > 0 {
                    self.dialog_wait -= 1;
                    if self.dialog_wait == 0 && !self.dialog_never {
                        let day = self.dialog_day.clone().unwrap();
                        let total = self
                            .draft
                            .get(&day)
                            .copied()
                            .or(self.saved(&day))
                            .unwrap_or(0);
                        self.hours = if total == 0 {
                            String::new()
                        } else {
                            (total / 60).to_string()
                        };
                        self.minutes = if total == 0 {
                            String::new()
                        } else {
                            (total % 60).to_string()
                        };
                        self.dialog_open = true;
                        self.loads += 1;
                    }
                } else if self.dialog_open {
                    if let Some(n) = self.stray_load_after.as_mut() {
                        if *n == 0 {
                            self.loads += 1;
                            self.stray_load_after = None;
                        } else {
                            *n -= 1;
                        }
                    }
                }
                json!({
                    "open": self.dialog_open, "hours": self.hours, "minutes": self.minutes,
                    "startPresent": true, "startDisabled": false, "startChecked": self.start_checked,
                    "loads": self.loads
                })
            }
            Op::Fields => {
                self.form_reads += 1;
                if let Some(n) = self.sign_out_after {
                    if self.form_reads > n {
                        self.path = "/login/".into();
                        self.editor_open = false;
                        self.editing = None;
                    }
                }
                if let (Some((n, change)), Some(f)) = (self.drift, self.editing.as_mut()) {
                    if self.form_reads == n + 1 {
                        change(f);
                    }
                }
                match self.editing.as_mut().filter(|_| self.editor_open) {
                    Some(f) => f.answer(),
                    None => json!({ "open": self.editor_open, "main": false }),
                }
            }
            Op::Leave => {
                let field = arg["field"].as_str().unwrap_or("");
                let ok = match self.editing.as_mut().filter(|_| self.editor_open) {
                    Some(f) => {
                        f.leave(field);
                        true
                    }
                    None => false,
                };
                if ok {
                    self.changed(field);
                }
                json!({ "ok": ok })
            }
            Op::Clear if script::TYPED.contains(&arg["field"].as_str().unwrap_or("")) => {
                let field = script::TYPED
                    .into_iter()
                    .find(|f| *f == arg["field"])
                    .unwrap();
                let open = self.editor_open;
                let ok = match self.editing.as_mut().filter(|_| open) {
                    Some(f) if !f.locks(typed_key(field)) => match f.text(field) {
                        Some(text) => {
                            text.clear();
                            f.focused = Some(field);
                            true
                        }
                        None => false,
                    },
                    _ => false,
                };
                if ok {
                    self.changed(field);
                }
                json!({ "ok": ok })
            }
            Op::Clear => {
                let field = if arg["field"] == "hours" {
                    "hours"
                } else {
                    "minutes"
                };
                if field == "hours" {
                    self.hours.clear()
                } else {
                    self.minutes.clear()
                }
                self.focused = Some(field);
                json!({ "ok": self.dialog_open })
            }
            Op::Structure => {
                json!({ "items": [{ "tag": "button", "id": "", "classes": ["btn"], "attrs": ["type"] }] })
            }
            Op::Rect => {
                let name = arg["name"].as_str().unwrap_or("").to_string();
                let present = match name.as_str() {
                    "consentDecline" => self.consent != "none" && self.decline_button,
                    "logButton" => self.pages.contains(&slug_of_path(&self.path)),
                    "playing" => self.editor_open && self.counts.get("playing") == Some(&1),
                    "journalTab" | "save" => self.editor_open && self.fill_after == 0,
                    "jumpToday" | "monthPrev" => self.journal,
                    "day" => {
                        self.journal
                            && arg["day"]
                                .as_str()
                                .is_some_and(|d| d.starts_with(&self.month))
                    }
                    "startLabel" | "update" => self.dialog_open,
                    other => self
                        .editing
                        .as_ref()
                        .is_some_and(|f| self.editor_open && f.present(other, arg)),
                };
                if !present {
                    return json!({ "found": false, "why": "missing" });
                }
                if name == "save" && self.swap_save {
                    return json!({ "found": false, "why": "forbidden" });
                }
                self.last_arg = arg.clone();
                if let Some(reads) = self.covered_for.get_mut(name.as_str()) {
                    if *reads > 0 {
                        *reads -= 1;
                        return json!({ "found": false, "why": "covered", "by": ["div", "", "modal-backdrop"] });
                    }
                }
                if self.covered.iter().any(|c| *c == name) {
                    return json!({ "found": false, "why": "covered", "by": ["div", "ad", "overlay"] });
                }
                self.last_rect = Some((name.clone(), arg["day"].as_str().map(str::to_string)));
                let x = NAMES.iter().position(|n| *n == name).unwrap() as f64 * 10.0 + 5.0;
                json!({ "found": true, "x": x, "y": 5.0, "w": 8.0, "h": 8.0, "vw": 1280, "vh": 900 })
            }
        }
    }

    fn snap(&self) -> CalSnap {
        let slug = slug_of_path(&self.path);
        CalSnap {
            ready: self.journal,
            month: self.month.clone(),
            entries: self
                .profile
                .keys()
                .filter(|(u, s, _)| *u == self.user && *s == slug)
                .map(|(_, _, d)| d.clone())
                .chain(self.draft.keys().cloned())
                .chain(self.unsaved.iter().cloned())
                .collect(),
        }
    }

    fn click(&mut self, at: Point) {
        if self.lag {
            self.stale = Some(self.snap());
        }
        let name = NAMES[(at.x / 10.0) as usize];
        let (last, day) = self.last_rect.clone().unwrap();
        assert_eq!(last, name);
        self.clicks.push(name.to_string());
        match name {
            "consentDecline" => self.consent = "none",
            "logButton" => {
                self.editor_open = true;
                let stale = self
                    .stale_log
                    .as_ref()
                    .filter(|(_, at)| self.clock < at + self.stale_ms)
                    .map(|(old, _)| old.clone());
                if stale.is_none() {
                    self.stale_log = None;
                }
                self.editing = stale.or_else(|| self.form.clone());
                self.month = self
                    .entry_days_all()
                    .last()
                    .map(|d| d[..7].to_string())
                    .unwrap_or_else(|| self.today[..7].to_string());
            }
            "playing" => {
                if self.playing_works {
                    self.active = vec!["playing".into()];
                }
            }
            "journalTab" => self.journal = true,
            "jumpToday" => self.month = self.today[..7].to_string(),
            "monthPrev" => self.month = prev_month(&self.month),
            "day" => {
                let day = day.unwrap();
                if self.dialog_wait > 0 || self.dialog_open {
                    self.day_clicks_while_loading += 1;
                } else if !self.has_entry(&day) {
                    self.unsaved.insert(day);
                } else {
                    self.dialog_day = Some(day);
                    self.dialog_wait = 2;
                }
            }
            "startLabel" => self.start_checked = !self.start_checked,
            "update" => {
                let total = parse_minutes(&self.hours, &self.minutes).unwrap();
                let mut day = self.dialog_day.clone().unwrap();
                if self.wrong_day || self.bad_day.as_deref() == Some(day.as_str()) {
                    let (y, m, d) = parse_day(&day).unwrap();
                    day = format_day(y, m, d + 1);
                    self.unsaved.remove(self.dialog_day.as_ref().unwrap());
                }
                if self.start_checked {
                    self.started_days.push(day.clone());
                }
                self.draft.insert(day, total);
                self.dialog_open = false;
            }
            "save" => {
                self.saved_clicked = true;
                if self.form.is_some() {
                    self.changes.push(("save".into(), self.committed));
                }
                if self.save_mode != SaveMode::Lost {
                    for (day, total) in std::mem::take(&mut self.draft) {
                        let key = self.key(&day);
                        self.profile.insert(key, total);
                    }
                    if let (Some(edited), Some(kept)) = (self.editing.clone(), self.form.as_mut()) {
                        let mut saved = edited;
                        saved.menu = false;
                        saved.platform_menu = false;
                        saved.focused = None;
                        match saved.partial {
                            Some("rating") => saved.rating = kept.rating,
                            Some("review") => saved.review = kept.review.clone(),
                            Some("finishedOn") => saved.finished = kept.finished.clone(),
                            Some(other) => panic!("no partial save of {other}"),
                            None => {}
                        }
                        if self.stale_log.is_none() {
                            self.stale_log = Some((kept.clone(), 0));
                        }
                        if let Some((_, at)) = self.stale_log.as_mut() {
                            *at = self.clock;
                        }
                        *kept = saved;
                    }
                }
                if self.save_mode == SaveMode::Works {
                    self.editor_open = false;
                    self.editing = None;
                }
            }
            other => {
                let (today, arg) = (self.today.clone(), self.last_arg.clone());
                let Some(editing) = self.editing.as_mut() else {
                    return;
                };
                editing.click(other, &arg, &today);
                if !matches!(other, "statusSelector" | "platformToggle" | "tracking") {
                    self.changed(other);
                }
            }
        }
    }

    fn entry_days_all(&self) -> Vec<String> {
        let slug = slug_of_path(&self.path);
        let mut days: Vec<String> = self
            .profile
            .keys()
            .filter(|(u, s, _)| *u == self.user && *s == slug)
            .map(|(_, _, d)| d.clone())
            .collect();
        days.sort();
        days
    }

    fn tick(&mut self) -> Result<(), DriveError> {
        self.calls += 1;
        if self.sign_out_at.is_some_and(|n| self.calls > n) {
            self.path = "/login/".into();
            self.editor_open = false;
            self.editing = None;
            self.journal = false;
        }
        match self.fail_after {
            Some(n) if self.calls > n && self.fail_cancel => Err(DriveError::Cancelled),
            Some(n) if self.calls > n => Err(DriveError::Window("injected")),
            _ => Ok(()),
        }
    }
}

struct Sim<'a> {
    site: std::sync::Mutex<Site>,
    db: Option<&'a crate::db::Db>,
    plans: Vec<store::JobPlan>,
    persisted: std::sync::Mutex<Option<(i64, i64)>>,
    persist_fails: bool,
    on_persist: std::sync::Mutex<Option<Meanwhile>>,
}

impl Sim<'_> {
    fn site(&self) -> std::sync::MutexGuard<'_, Site> {
        self.site.lock().unwrap()
    }
}

impl Host for Sim<'_> {
    async fn script(&self, op: Op, arg: Value) -> Result<String, DriveError> {
        let mut s = self.site();
        s.tick()?;
        Ok(s.answer(op, &arg).to_string())
    }
    async fn click(&self, at: Point) -> Result<(), DriveError> {
        let mut s = self.site();
        s.tick()?;
        s.click(at);
        Ok(())
    }
    async fn type_text(&self, text: String) -> Result<(), DriveError> {
        let mut s = self.site();
        s.tick()?;
        if let Some(f) = s.editing.as_mut().filter(|f| f.focused.is_some()) {
            let field = f.focused.unwrap();
            if !f.refuses(typed_key(field)) {
                f.text(field).unwrap().push_str(&text);
            }
            s.changed(field);
            return Ok(());
        }
        if s.form.is_some() && !s.editor_open {
            return Ok(());
        }
        match s.focused {
            Some("hours") => s.hours.push_str(&text),
            Some(_) => s.minutes.push_str(&text),
            None => panic!("typed without a field"),
        }
        Ok(())
    }
    async fn navigate(&self, url: String) -> Result<(), DriveError> {
        let mut s = self.site();
        s.tick()?;
        s.navigations += 1;
        let mut path = Url::parse(&url).unwrap().path().to_string();
        if let Some(to) = s.moved.get(&slug_of_path(&path)) {
            path = to.clone();
        }
        s.path = path;
        s.editor_open = false;
        s.editing = None;
        s.journal = false;
        s.dialog_open = false;
        s.dialog_wait = 0;
        s.draft.clear();
        s.unsaved.clear();
        Ok(())
    }
    fn on_allowed_host(&self) -> bool {
        self.site().on_host
    }
    fn refused(&self) -> Option<Stop> {
        let s = self.site();
        s.refuse
            .filter(|(after, _)| s.calls > *after)
            .map(|(_, stop)| stop)
    }
    async fn sleep(&self, ms: u64) {
        self.site().clock += ms;
        tokio::task::yield_now().await;
    }
    fn playing_set(&self) {
        self.site().playing_remembered += 1;
        if let Some(db) = self.db {
            let changed = store::playing_set(&db.lock(), &self.plans).unwrap();
            self.site().playing_changed.extend(changed);
        }
    }
    fn still_owed(&self, day: &str) -> bool {
        match (self.db, self.plans.iter().find(|p| p.day == day)) {
            (Some(db), Some(plan)) => store::still_owed(&db.lock(), plan).unwrap(),
            _ => true,
        }
    }
    fn persist(&self, day: &str, before: i64, target: i64) -> Result<(), String> {
        assert!(!self.site().saved_clicked, "stored after saving");
        if self.persist_fails {
            return Err("disk full".into());
        }
        if let (Some(db), Some(plan)) = (self.db, self.plans.iter().find(|p| p.day == day)) {
            if let Some(meanwhile) = self.on_persist.lock().unwrap().take() {
                meanwhile(&db.lock());
            }
            store::begin_attempt(&db.lock(), plan, before, target, 0)
                .map_err(|e| format!("{e:#}"))?;
        }
        *self.persisted.lock().unwrap() = Some((before, target));
        Ok(())
    }
}

fn site() -> Site {
    Site {
        genuine: true,
        user: "player".into(),
        consent: "none",
        decline_button: true,
        pages: ["hades".to_string()].into(),
        on_host: true,
        counts: ALL_WORDS.iter().map(|(w, n)| (w.to_string(), *n)).collect(),
        active: vec!["backlog".into()],
        playing_works: true,
        started_on_empty: true,
        month: "2026-07".into(),
        today: "2026-07-20".into(),
        ..Default::default()
    }
}

fn input(add: i64) -> JobInput {
    JobInput {
        slug: "hades".into(),
        day: "2026-07-03".into(),
        today: "2026-07-20".into(),
        add,
        pending: None,
        already_logged: false,
        status_owed: false,
        user: "player".into(),
        playing_allowed: true,
        more: Vec::new(),
    }
}

fn sim(s: Site) -> Sim<'static> {
    Sim {
        site: std::sync::Mutex::new(s),
        db: None,
        plans: Vec::new(),
        persisted: std::sync::Mutex::new(None),
        persist_fails: false,
        on_persist: std::sync::Mutex::new(None),
    }
}

async fn run(s: Site, job: &JobInput) -> (Outcome, Site, Option<(i64, i64)>) {
    run_sim(sim(s), job).await
}

async fn run_sim(fake: Sim<'_>, job: &JobInput) -> (Outcome, Site, Option<(i64, i64)>) {
    let results = job::run(&fake, job).await;
    let outcome = results
        .iter()
        .find(|(d, _)| *d == job.day)
        .map(|(_, o)| o.clone())
        .unwrap_or(Outcome::Cancelled);
    let persisted = *fake.persisted.lock().unwrap();
    (outcome, fake.site.into_inner().unwrap(), persisted)
}

fn day(s: &Site, d: &str) -> Option<i64> {
    s.profile
        .get(&("player".to_string(), "hades".to_string(), d.to_string()))
        .copied()
}

#[tokio::test]
async fn a_first_play_from_backlog_is_logged_as_playing_and_started() {
    let (outcome, s, persisted) = run(site(), &input(45)).await;
    assert_eq!(
        outcome,
        Outcome::Saved {
            before: 0,
            target: 45,
            first: true,
            status_not_set: false,
            playing_set: true,
            page: page_url("hades")
        }
    );
    assert_eq!(day(&s, "2026-07-03"), Some(45));
    assert_eq!(s.active, vec!["playing".to_string()]);
    assert_eq!(s.started_days, vec!["2026-07-03".to_string()]);
    assert_eq!(persisted, Some((0, 45)));
    assert_eq!(s.day_clicks_while_loading, 0);
    assert_eq!(s.clicks.iter().filter(|c| *c == "day").count(), 2);
}

#[test]
fn no_switch_on_means_a_new_game_only_when_every_switch_was_found() {
    let known = |active: &[&str]| StatusControls {
        known: true,
        ..controls(
            &[
                ("played", 1),
                ("playing", 1),
                ("backlog", 1),
                ("wishlist", 1),
            ],
            active,
        )
    };
    let decide = |active: &[&str], logged: bool, owed: bool, no_start: bool| {
        let c = known(active);
        first_plan(
            FirstEvidence {
                already_logged: logged,
                status_owed: owed,
                status: read_status(&c),
                started_on_empty: no_start,
                earlier_play: false,
                playing_allowed: true,
            },
            &c,
        )
    };
    assert_eq!(read_status(&known(&[])), Status::None);
    let new = decide(&[], false, false, true);
    assert!(new.first && new.set_playing && !new.status_not_set);
    for active in [
        &["played"][..],
        &["played", "backlog"],
        &["played", "playing"],
    ] {
        for owed in [false, true] {
            assert!(!decide(active, owed, owed, true).set_playing, "{active:?}");
        }
    }
    assert!(!decide(&[], true, false, false).set_playing);
    let owed = decide(&[], true, true, false);
    assert!(owed.set_playing && !owed.first && !owed.status_not_set);
    assert!(!decide(&[], false, false, false).set_playing);
}

#[tokio::test]
async fn a_new_game_is_set_to_playing_and_started() {
    let mut s = site();
    s.known = true;
    s.active.clear();
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(
            outcome,
            Outcome::Saved {
                first: true,
                status_not_set: false,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(s.clicks.iter().filter(|c| *c == "playing").count(), 1);
    assert_eq!(s.active, ["playing"]);
    assert_eq!(s.started_days, ["2026-07-03"]);

    let mut s = site();
    s.known = true;
    s.active = vec!["played".into()];
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(
            outcome,
            Outcome::Saved {
                first: false,
                status_not_set: false,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert!(!s.clicks.contains(&"playing".to_string()) && s.active == ["played"]);
}

#[tokio::test]
async fn playing_is_remembered_the_moment_it_is_set_even_if_the_visit_fails_after() {
    let new_game = || {
        let mut s = site();
        s.known = true;
        s.active.clear();
        s
    };
    let (_, whole, _) = run(new_game(), &input(10)).await;
    assert_eq!(whole.playing_remembered, 1);
    let (mut failed_after, mut unread) = (0, 0);
    for n in 0..whole.calls {
        let mut s = new_game();
        s.fail_after = Some(n);
        let (outcome, s, _) = run(s, &input(10)).await;
        let set = s.active == ["playing"] && s.clicks.contains(&"playing".to_string());
        assert!(
            s.playing_remembered <= u32::from(set),
            "after step {n}: {outcome:?}"
        );
        if set && s.playing_remembered == 0 {
            // Only when the read right after the click failed: Playing is remembered once seen.
            unread += 1;
        }
        if set && !matches!(outcome, Outcome::Saved { .. }) {
            failed_after += 1;
        }
    }
    assert!(
        failed_after > 5,
        "the visit failed after Playing at {failed_after} steps"
    );
    assert_eq!(unread, 1);
}

#[tokio::test]
async fn an_unrecognised_status_is_left_alone_and_reported() {
    let mut s = site();
    s.active.clear();
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(
            outcome,
            Outcome::Saved {
                first: true,
                status_not_set: true,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert!(!s.clicks.contains(&"playing".to_string()));
    let mut s = site();
    s.active = vec!["completed".into()];
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(matches!(
        outcome,
        Outcome::Saved {
            first: false,
            status_not_set: false,
            ..
        }
    ));
    assert!(s.started_days.is_empty() && !s.clicks.contains(&"playing".to_string()));
}

#[tokio::test]
async fn time_is_added_to_the_days_time_and_earlier_plays_prevent_started() {
    let mut s = site();
    s.profile
        .insert(("player".into(), "hades".into(), "2026-07-03".into()), 30);
    s.active = vec!["playing".into()];
    let (outcome, s, _) = run(s, &input(45)).await;
    assert!(
        matches!(
            outcome,
            Outcome::Saved {
                before: 30,
                target: 75,
                first: false,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(day(&s, "2026-07-03"), Some(75));
    assert!(s.started_days.is_empty());
    let mut s = site();
    s.profile
        .insert(("player".into(), "hades".into(), "2026-06-10".into()), 20);
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(matches!(outcome, Outcome::Saved { first: false, .. }));
    assert!(s.started_days.is_empty());
}

#[tokio::test]
async fn another_signed_in_account_stops_the_job_before_any_write() {
    let mut s = site();
    s.user = "someone-else".into();
    let (outcome, s, persisted) = run(s, &input(10)).await;
    assert_eq!(outcome, Outcome::Needs(NeedReason::OtherAccount));
    assert!(s.clicks.is_empty() && persisted.is_none() && s.profile.is_empty());
}

#[tokio::test]
async fn the_editors_contents_are_waited_for_not_only_its_frame() {
    let mut s = site();
    s.fill_after = 12;
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(
            outcome,
            Outcome::Saved {
                first: true,
                status_not_set: false,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(s.profile.values().sum::<i64>(), 10);

    let mut s = site();
    s.fill_after = u32::MAX;
    let (outcome, s, persisted) = run(s, &input(10)).await;
    assert!(
        matches!(outcome, Outcome::Failed { step: "editor", .. }),
        "{outcome:?}"
    );
    assert_eq!(s.clicks, ["logButton"]);
    assert!(persisted.is_none() && s.profile.is_empty());
}

#[tokio::test]
async fn a_control_covered_for_a_moment_is_clicked_once_it_is_free() {
    let mut s = site();
    s.covered_for = [("journalTab", 5), ("save", 5)].into();
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(matches!(outcome, Outcome::Saved { .. }), "{outcome:?}");
    assert_eq!(s.profile.values().sum::<i64>(), 10);
    for name in ["journalTab", "save"] {
        assert_eq!(s.clicks.iter().filter(|c| *c == name).count(), 1, "{name}");
    }
}

#[test]
fn what_blocks_a_click_is_described_without_page_text() {
    let reason = |json: &str| script::rect_reason(json);
    assert_eq!(
        reason(r#"{"found":false,"why":"covered","by":["div","","fade","show"]}"#).unwrap(),
        Some("covered by div.fade.show".into())
    );
    assert_eq!(
        reason(r#"{"found":false,"why":"missing"}"#).unwrap(),
        Some("missing".into())
    );
    assert!(reason(r#"{"found":false,"why":"covered","by":["Hello Sam!"]}"#).is_err());
}

#[tokio::test]
async fn a_covered_control_is_not_clicked() {
    let mut s = site();
    s.covered.insert("save");
    let (outcome, s, persisted) = run(s, &input(10)).await;
    assert!(
        matches!(outcome, Outcome::Failed { step: "save", .. }),
        "{outcome:?}"
    );
    assert!(!s.saved_clicked && s.profile.is_empty());
    assert_eq!(persisted, Some((0, 10)));
}

#[tokio::test]
async fn time_on_the_wrong_day_is_never_saved() {
    let mut s = site();
    s.wrong_day = true;
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(outcome, Outcome::Failed { step: "day", .. }),
        "{outcome:?}"
    );
    assert!(!s.saved_clicked && s.profile.is_empty());
}

#[tokio::test]
async fn a_late_dialog_reply_stops_the_job_before_update() {
    let mut s = site();
    s.stray_load_after = Some(3);
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(outcome, Outcome::Failed { step: "day", .. }),
        "{outcome:?}"
    );
    assert!(!s.clicks.contains(&"update".to_string()) && s.profile.is_empty());
    let mut s = site();
    s.profile
        .insert(("player".into(), "hades".into(), "2026-07-03".into()), 30);
    s.dialog_never = true;
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(matches!(outcome, Outcome::Failed { step: "day", .. }));
    assert_eq!(s.clicks.iter().filter(|c| *c == "day").count(), 1);
}

#[tokio::test]
async fn pages_that_are_not_the_requested_one_are_not_written() {
    let mut s = site();
    s.moved.insert("hades".into(), "/".into());
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(
            outcome,
            Outcome::Failed {
                step: "game page",
                ..
            }
        ),
        "{outcome:?}"
    );
    assert!(s.profile.is_empty());
    let mut s = site();
    s.moved.insert("hades".into(), "/games/hades-2/".into());
    s.pages.insert("hades-2".into());
    let (outcome, s, _) = run(s, &input(10)).await;
    assert_eq!(
        outcome,
        Outcome::Redirect {
            slug: "hades-2".into()
        }
    );
    assert!(s.clicks.is_empty());
    let mut s = site();
    s.genuine = false;
    assert_eq!(run(s, &input(10)).await.0, Outcome::Needs(NeedReason::Page));
    let mut s = site();
    s.user = String::new();
    assert_eq!(
        run(s, &input(10)).await.0,
        Outcome::Needs(NeedReason::SignedOut)
    );
    let mut s = site();
    s.consent = "shown";
    assert!(matches!(run(s, &input(10)).await.0, Outcome::Saved { .. }));
}

#[tokio::test]
async fn an_unknown_outcome_is_read_back() {
    let mut job = input(45);
    job.pending = Some((30, 75));
    let mut s = site();
    s.profile
        .insert(("player".into(), "hades".into(), "2026-07-03".into()), 75);
    let (outcome, s, _) = run(s, &job).await;
    assert_eq!(
        outcome,
        Outcome::AlreadyLogged {
            before: 30,
            target: 75,
            page: page_url("hades")
        }
    );
    assert!(!s.saved_clicked);
    let mut s = site();
    s.profile
        .insert(("player".into(), "hades".into(), "2026-07-03".into()), 50);
    let (outcome, s, _) = run(s, &job).await;
    assert_eq!(
        outcome,
        Outcome::Check {
            page: page_url("hades"),
            observed: 50
        }
    );
    assert!(!s.saved_clicked);
    let mut s = site();
    s.save_mode = SaveMode::Silent;
    let (outcome, s, _) = run(s, &input(10)).await;
    assert_eq!(
        outcome,
        Outcome::Unknown {
            page: page_url("hades")
        }
    );
    assert_eq!(day(&s, "2026-07-03"), Some(10));
}

fn db() -> crate::db::Db {
    crate::db::Db::memory().unwrap()
}

fn add_game(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO games(id,title,store) VALUES(?,?,'Steam')",
        params![id, format!("Game {id}")],
    )
    .unwrap();
}

fn add_session(conn: &Connection, game: &str, start: i64, seconds: i64) -> i64 {
    conn.execute(
        "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES(?,?,?,?,'launch')",
        params![game, start, start + seconds * 1000, seconds],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn utc(ms: i64) -> Option<String> {
    Some(day_at_offset(ms, 0))
}

fn refresh(conn: &Connection, now: i64) {
    store::refresh(conn, utc, now).unwrap();
}

fn only_entry(conn: &Connection) -> store::EntryRow {
    let all = store::entries(conn, "player").unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all[0].clone()
}

async fn send(
    database: &crate::db::Db,
    profile: &mut Profile,
    now: i64,
    tune: impl FnOnce(&mut Site),
) -> Option<Outcome> {
    let (plan, row_id) = {
        let conn = database.lock();
        let row = store::next_job(&conn, now, &HashSet::new(), true).unwrap()?;
        (store::prepare(&conn, row.id, now, true).unwrap()?, row.id)
    };
    let mut s = site();
    s.profile = std::mem::take(profile);
    s.user = plan.account.clone();
    s.pages = ["hades", "alpha", "beta", "gamma"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    s.today = day_at_offset(now, 0);
    tune(&mut s);
    let job = JobInput {
        slug: plan.slug.clone(),
        day: plan.day.clone(),
        today: s.today.clone(),
        add: plan.add,
        pending: plan.pending,
        already_logged: plan.already_logged,
        status_owed: plan.status_owed,
        user: plan.account.clone(),
        playing_allowed: true,
        more: Vec::new(),
    };
    let fake = Sim {
        site: std::sync::Mutex::new(s),
        db: Some(database),
        plans: vec![plan],
        persisted: std::sync::Mutex::new(None),
        persist_fails: false,
        on_persist: std::sync::Mutex::new(None),
    };
    let (outcome, s, _) = run_sim(fake, &job).await;
    *profile = s.profile;
    store::apply_outcome(&database.lock(), row_id, &outcome, now).unwrap();
    Some(outcome)
}

fn minutes(profile: &Profile, user: &str, page: &str, d: &str) -> i64 {
    profile
        .get(&(user.to_string(), page.to_string(), d.to_string()))
        .copied()
        .unwrap_or(0)
}

fn connected(conn: &Connection, at: i64) {
    store::connect(conn, "player", at).unwrap();
}

#[tokio::test]
async fn a_failure_after_the_attempt_was_stored_keeps_it_in_flight() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 1800);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    let o = send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.save_mode = SaveMode::Lost
    })
    .await;
    assert!(matches!(o, Some(Outcome::Unknown { .. })), "{o:?}");
    let e = only_entry(&database.lock());
    assert!(e.in_flight() && e.state == EntryState::Sending);
    let later = JULY_1 + 5 * H;
    let o = send(&database, &mut profile, later, |s| s.fail_after = Some(3)).await;
    assert!(matches!(o, Some(Outcome::Failed { .. })), "{o:?}");
    let e = only_entry(&database.lock());
    assert_eq!(
        (e.before, e.target, e.state),
        (Some(0), Some(30), EntryState::Sending)
    );
    let o = send(&database, &mut profile, later + 2 * H, |_| {}).await;
    assert!(
        matches!(
            o,
            Some(Outcome::Saved {
                before: 0,
                target: 30,
                ..
            })
        ),
        "{o:?}"
    );
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    let e = only_entry(&database.lock());
    assert_eq!(
        (e.sent, e.state, e.in_flight()),
        (30, EntryState::Sent, false)
    );
}

#[tokio::test]
async fn an_unknown_outcome_is_read_back_a_few_times_then_the_user_is_asked() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 1800);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    let mut now = JULY_1 + 2 * H;
    let o = send(&database, &mut profile, now, |s| {
        s.save_mode = SaveMode::Lost
    })
    .await;
    assert!(matches!(o, Some(Outcome::Unknown { .. })));
    for _ in 1..MAX_UNKNOWN_ATTEMPTS {
        now += 2 * 24 * H;
        let o = send(&database, &mut profile, now, |s| s.fail_after = Some(2)).await;
        assert!(matches!(o, Some(Outcome::Failed { .. })), "{o:?}");
    }
    let e = only_entry(&database.lock());
    assert_eq!(e.state, EntryState::Check);
    assert!(e.in_flight() && e.message.is_some());
    assert!(
        store::next_job(&database.lock(), now, &HashSet::new(), true)
            .unwrap()
            .is_none()
    );
    assert_eq!(retry_action(e.state, e.in_flight()), RetryAction::Refuse);
}

#[tokio::test]
async fn an_attempt_in_flight_is_never_moved_and_is_read_on_its_own_page() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 1800);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.save_mode = SaveMode::Silent
    })
    .await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    let id = only_entry(&database.lock()).id;
    {
        let conn = database.lock();
        store::set_game(&conn, "a", Some("alpha"), false, 0).unwrap();
        store::set_game(&conn, "a", Some("alpha"), true, 0).unwrap();
        store::set_game(&conn, "a", Some("alpha"), false, 0).unwrap();
        conn.execute("DELETE FROM play_sessions", []).unwrap();
        refresh(&conn, JULY_1 + 3 * H);
        let e = store::entry(&conn, id).unwrap().unwrap();
        assert_eq!(
            (e.unit.clone(), e.before, e.target),
            (Unit::Page("hades".into()), Some(0), Some(30))
        );
        assert_eq!(retry_action(e.state, e.in_flight()), RetryAction::Noop);
        store::requeue(&conn, id, 0).unwrap();
        assert!(store::entry(&conn, id).unwrap().unwrap().in_flight());
    }
    let o = send(&database, &mut profile, JULY_1 + 4 * H, |_| {}).await;
    assert!(matches!(o, Some(Outcome::AlreadyLogged { .. })), "{o:?}");
    let e = store::entry(&database.lock(), id).unwrap().unwrap();
    assert_eq!((e.sent, e.in_flight()), (30, false));
    assert_eq!(minutes(&profile, "player", "alpha", "2026-07-01"), 0);
}

#[tokio::test]
async fn disconnecting_keeps_an_attempt_in_flight_for_the_same_account() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 1800);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.save_mode = SaveMode::Silent
    })
    .await;
    {
        let conn = database.lock();
        store::disconnect(&conn, JULY_1 + 3 * H).unwrap();
        assert!(only_entry(&conn).in_flight());
        store::connect(&conn, "player", JULY_1 + 4 * H).unwrap();
    }
    send(&database, &mut profile, JULY_1 + 5 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    assert_eq!(only_entry(&database.lock()).sent, 30);
}

#[tokio::test]
async fn merging_splitting_restoring_and_editing_never_count_sent_time_again() {
    let database = db();
    let session;
    {
        let conn = database.lock();
        for (g, p) in [("a", "hades"), ("b", "alpha")] {
            add_game(&conn, g);
            store::set_game(&conn, g, Some(p), false, 0).unwrap();
        }
        connected(&conn, JULY_1);
        session = add_session(&conn, "a", JULY_1 + 23 * H, 1800);
        refresh(&conn, JULY_1 + 24 * H);
    }
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 24 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    let quiet = |conn: &Connection, now: i64| {
        refresh(conn, now);
        assert!(store::next_job(conn, now, &HashSet::new(), true)
            .unwrap()
            .is_none());
    };
    let conn = database.lock();
    conn.execute("UPDATE play_sessions SET gameId='b'", [])
        .unwrap();
    quiet(&conn, JULY_1 + 25 * H);
    conn.execute("UPDATE play_sessions SET gameId='a'", [])
        .unwrap();
    quiet(&conn, JULY_1 + 26 * H);
    conn.execute("DELETE FROM play_sessions WHERE id=?", [session])
        .unwrap();
    quiet(&conn, JULY_1 + 27 * H);
    add_game(&conn, "c");
    add_session(&conn, "b", JULY_1 + 23 * H, 1800);
    quiet(&conn, JULY_1 + 28 * H);
    conn.execute(
        "UPDATE play_sessions SET startedAt=startedAt+2*3600000,endedAt=endedAt+2*3600000,edited=1",
        [],
    )
    .unwrap();
    store::refresh(&conn, |ms| Some(day_at_offset(ms, 600)), JULY_1 + 30 * H).unwrap();
    assert!(
        store::next_job(&conn, JULY_1 + 30 * H, &HashSet::new(), true)
            .unwrap()
            .is_none()
    );
    let ledger = store::ledger(&conn).unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].day, "2026-07-01");
    assert_eq!(ledger[0].credited, 1800);
}

#[tokio::test]
async fn two_games_on_one_page_and_day_share_one_attempt() {
    let database = db();
    {
        let conn = database.lock();
        for g in ["a", "b"] {
            add_game(&conn, g);
            store::set_game(&conn, g, Some("hades"), false, 0).unwrap();
        }
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 50);
        add_session(&conn, "b", JULY_1 + 2 * H, 40);
        refresh(&conn, JULY_1 + 3 * H);
        assert_eq!(only_entry(&conn).pending, 1);
    }
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 3 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 1);
    {
        let conn = database.lock();
        add_session(&conn, "a", JULY_1 + 4 * H, 30);
        refresh(&conn, JULY_1 + 5 * H);
    }
    send(&database, &mut profile, JULY_1 + 5 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 2);
}

#[tokio::test]
async fn reconnecting_on_the_same_day_loses_and_repeats_nothing() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 90);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |_| {}).await;
    {
        let conn = database.lock();
        store::disconnect(&conn, JULY_1 + 3 * H).unwrap();
        add_session(&conn, "a", JULY_1 + 4 * H, 600);
        store::connect(&conn, "player", JULY_1 + 5 * H).unwrap();
        add_session(&conn, "a", JULY_1 + 6 * H, 30);
        refresh(&conn, JULY_1 + 7 * H);
    }
    send(&database, &mut profile, JULY_1 + 7 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 2);
}

#[tokio::test]
async fn a_status_that_could_not_be_set_is_set_with_the_next_session() {
    let database = one_game("hades", 600);
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 7 * H, |s| {
        s.active.clear()
    })
    .await;
    {
        let conn = database.lock();
        let e = only_entry(&conn);
        assert!(e.first && e.status_not_set && e.state == EntryState::Sent);
        add_session(&conn, "a", JULY_1 + 8 * H, 300);
        refresh(&conn, JULY_1 + 9 * H);
        let plan = store::prepare(&conn, only_entry(&conn).id, JULY_1, true)
            .unwrap()
            .unwrap();
        assert!(plan.already_logged && plan.status_owed);
    }
    send(&database, &mut profile, JULY_1 + 9 * H, |s| {
        s.known = true;
        s.active.clear();
        s.started_on_empty = false;
    })
    .await;
    let conn = database.lock();
    let e = only_entry(&conn);
    assert!(!e.status_not_set && e.first && e.state == EntryState::Sent);
    add_session(&conn, "a", JULY_1 + 10 * H, 300);
    refresh(&conn, JULY_1 + 11 * H);
    let plan = store::prepare(&conn, only_entry(&conn).id, JULY_1, true)
        .unwrap()
        .unwrap();
    assert!(plan.already_logged && !plan.status_owed);
}
#[tokio::test]
async fn another_account_closes_the_last_ones_unconfirmed_days() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 1800);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.save_mode = SaveMode::Silent
    })
    .await;
    {
        let conn = database.lock();
        assert!(store::connect(&conn, "other", JULY_1 + 3 * H).unwrap());
        let old = store::entries(&conn, "player").unwrap();
        assert_eq!(old[0].state, EntryState::Failed);
        assert!(store::entries(&conn, "other").unwrap().is_empty());
        refresh(&conn, JULY_1 + 4 * H);
        assert!(
            store::next_job(&conn, JULY_1 + 4 * H, &HashSet::new(), true)
                .unwrap()
                .is_none()
        );
        add_session(&conn, "a", JULY_1 + 5 * H, 600);
        refresh(&conn, JULY_1 + 6 * H);
        let plan = store::prepare(
            &conn,
            store::entries(&conn, "other").unwrap()[0].id,
            JULY_1,
            true,
        )
        .unwrap()
        .unwrap();
        assert!(!plan.already_logged);
        assert_eq!((plan.account.as_str(), plan.add), ("other", 10));
    }
}

#[tokio::test]
async fn hidden_and_excluded_play_is_never_logged_and_paused_play_waits() {
    let database = db();
    let conn = database.lock();
    for g in ["h", "x", "t"] {
        add_game(&conn, g);
        store::set_game(&conn, g, Some("hades"), false, 0).unwrap();
    }
    connected(&conn, JULY_1);
    conn.execute("UPDATE games SET hidden=1 WHERE id='h'", [])
        .unwrap();
    store::set_game(&conn, "x", Some("hades"), true, 0).unwrap();
    let mut settings = crate::db::get_settings(&conn).unwrap();
    settings.tracking_excluded_game_ids = vec!["t".into()];
    conn.execute(
        "UPDATE settings SET value=? WHERE key='app'",
        [serde_json::to_string(&settings).unwrap()],
    )
    .unwrap();
    for g in ["h", "x", "t"] {
        add_session(&conn, g, JULY_1 + H, 3600);
    }
    refresh(&conn, JULY_1 + 2 * H);
    conn.execute("UPDATE games SET hidden=0", []).unwrap();
    store::set_game(&conn, "x", Some("hades"), false, 0).unwrap();
    settings.tracking_excluded_game_ids.clear();
    conn.execute(
        "UPDATE settings SET value=? WHERE key='app'",
        [serde_json::to_string(&settings).unwrap()],
    )
    .unwrap();
    refresh(&conn, JULY_1 + 3 * H);
    assert!(store::entries(&conn, "player").unwrap().is_empty());
    conn.execute(
        "INSERT INTO play_sessions(gameId,startedAt,seconds,source) VALUES('h',?,60,'launch')",
        [JULY_1 + 4 * H],
    )
    .unwrap();
    refresh(&conn, JULY_1 + 4 * H + 60_000);
    conn.execute("UPDATE games SET hidden=1 WHERE id='h'", [])
        .unwrap();
    refresh(&conn, JULY_1 + 4 * H + 90_000);
    conn.execute("UPDATE games SET hidden=0 WHERE id='h'", [])
        .unwrap();
    conn.execute(
        "UPDATE play_sessions SET endedAt=startedAt+600000,seconds=600 WHERE endedAt IS NULL",
        [],
    )
    .unwrap();
    refresh(&conn, JULY_1 + 6 * H);
    assert!(store::entries(&conn, "player").unwrap().is_empty());
    store::set_value(&conn, "auto", "0").unwrap();
    add_session(&conn, "t", JULY_1 + 7 * H, 600);
    refresh(&conn, JULY_1 + 8 * H);
    let account = store::account(&conn).unwrap();
    assert!(!account.auto);
    assert!(
        store::next_job(&conn, JULY_1 + 8 * H, &HashSet::new(), false)
            .unwrap()
            .is_none()
    );
    assert!(
        store::next_job(&conn, JULY_1 + 8 * H, &HashSet::new(), true)
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_moved_page_moves_the_entry_before_anything_is_written() {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 600);
        refresh(&conn, JULY_1 + 2 * H);
    }
    let mut profile = Profile::new();
    let o = send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.moved.insert("hades".into(), "/games/alpha/".into());
    })
    .await;
    assert_eq!(
        o,
        Some(Outcome::Redirect {
            slug: "alpha".into()
        })
    );
    let id = only_entry(&database.lock()).id;
    assert_eq!(
        only_entry(&database.lock()).unit,
        Unit::Page("alpha".into())
    );
    send(&database, &mut profile, JULY_1 + 3 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "alpha", "2026-07-01"), 10);
    assert_eq!(only_entry(&database.lock()).id, id);
}

#[tokio::test]
async fn a_chosen_page_sends_days_that_waited_for_one_with_the_same_id() {
    let database = db();
    let conn = database.lock();
    add_game(&conn, "a");
    connected(&conn, JULY_1);
    add_session(&conn, "a", JULY_1 + H, 600);
    refresh(&conn, JULY_1 + 2 * H);
    let e = only_entry(&conn);
    assert_eq!(e.state, EntryState::NeedsGame);
    store::set_game(&conn, "a", Some("hades"), false, JULY_1 + 3 * H).unwrap();
    let after = only_entry(&conn);
    assert_eq!(
        (after.id, after.state, after.forced),
        (e.id, EntryState::Waiting, true)
    );
    assert_eq!(after.unit, Unit::Page("hades".into()));
}

#[test]
fn the_page_comes_from_the_user_then_igdb_then_wikidata_never_the_title() {
    let database = db();
    let conn = database.lock();
    add_game(&conn, "a");
    assert_eq!(store::resolve_slug(&conn, "a").unwrap(), None);
    conn.execute(
        "INSERT INTO wikimedia_match(gameId,qid,status,json,fetchedAt) VALUES('a','Q1','matched',?,0)",
        [json!({ "qid": "Q1", "label": "A", "igdb": ["wiki-slug"] }).to_string()],
    )
    .unwrap();
    assert_eq!(
        store::resolve_slug(&conn, "a").unwrap().unwrap().0,
        "wiki-slug"
    );
    conn.execute(
        "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt) VALUES('a',1,?,0)",
        [json!({ "url": "https://www.igdb.com/games/igdb-slug" }).to_string()],
    )
    .unwrap();
    assert_eq!(
        store::resolve_slug(&conn, "a").unwrap().unwrap().0,
        "igdb-slug"
    );
    store::set_game(&conn, "a", Some("mine"), false, 0).unwrap();
    assert_eq!(store::resolve_slug(&conn, "a").unwrap().unwrap().0, "mine");
}

#[test]
fn the_status_shows_the_accounts_entries_with_string_ids() {
    let database = db();
    let conn = database.lock();
    add_game(&conn, "a");
    store::set_game(&conn, "a", Some("hades"), false, 0).unwrap();
    connected(&conn, JULY_1);
    add_session(&conn, "a", JULY_1 + H, 600);
    refresh(&conn, JULY_1 + 2 * H);
    let e = entry(
        store::recent(&conn, "player", 50).unwrap().remove(0),
        &HashSet::new(),
    );
    assert_eq!(
        (e.minutes, e.state, e.page.as_deref()),
        (10, "waiting", Some("https://backloggd.com/games/hades/"))
    );
    let json = serde_json::to_value(&e).unwrap();
    for key in [
        "id",
        "gameId",
        "title",
        "day",
        "minutes",
        "state",
        "first",
        "statusNotSet",
        "updatedAt",
    ] {
        assert!(json.get(key).is_some(), "{key}");
    }
    assert!(json["id"].is_string());
    store::migrate(&conn).unwrap();
    assert_eq!(
        phase_name(Phase::NeedsYou(NeedReason::OtherAccount)),
        "needsYou"
    );
}

type Meanwhile = Box<dyn FnOnce(&Connection) + Send>;
type WorldChange = Box<dyn FnOnce(&mut World)>;

async fn send_meanwhile(
    database: &crate::db::Db,
    profile: &mut Profile,
    now: i64,
    meanwhile: Meanwhile,
) -> Option<Outcome> {
    let (plan, row_id) = {
        let conn = database.lock();
        let row = store::next_job(&conn, now, &HashSet::new(), true).unwrap()?;
        (store::prepare(&conn, row.id, now, true).unwrap()?, row.id)
    };
    let mut s = site();
    s.profile = std::mem::take(profile);
    s.user = plan.account.clone();
    s.pages = ["hades", "alpha", "beta", "gamma"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    s.today = day_at_offset(now, 0);
    let job = JobInput {
        slug: plan.slug.clone(),
        day: plan.day.clone(),
        today: s.today.clone(),
        add: plan.add,
        pending: plan.pending,
        already_logged: plan.already_logged,
        status_owed: plan.status_owed,
        user: plan.account.clone(),
        playing_allowed: true,
        more: Vec::new(),
    };
    let fake = Sim {
        site: std::sync::Mutex::new(s),
        db: Some(database),
        plans: vec![plan],
        persisted: std::sync::Mutex::new(None),
        persist_fails: false,
        on_persist: std::sync::Mutex::new(Some(meanwhile)),
    };
    let (outcome, s, _) = run_sim(fake, &job).await;
    *profile = s.profile;
    store::apply_outcome(&database.lock(), row_id, &outcome, now).unwrap();
    Some(outcome)
}

fn one_game(page: &str, seconds: i64) -> crate::db::Db {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some(page), false, 0).unwrap();
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, seconds);
        refresh(&conn, JULY_1 + 2 * H);
    }
    database
}

#[tokio::test]
async fn a_read_back_proving_not_saved_with_nothing_owed_lets_the_attempt_go() {
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    let o = send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.save_mode = SaveMode::Lost
    })
    .await;
    assert!(matches!(o, Some(Outcome::Unknown { .. })));
    {
        let conn = database.lock();
        conn.execute("DELETE FROM play_sessions", []).unwrap();
        refresh(&conn, JULY_1 + 3 * H);
    }
    let o = send(&database, &mut profile, JULY_1 + 4 * H, |_| {}).await;
    assert_eq!(
        o,
        Some(Outcome::NotSaved {
            before: 0,
            target: 30
        })
    );
    let conn = database.lock();
    let left = store::entries(&conn, "player").unwrap();
    assert!(
        left.iter()
            .all(|e| !e.in_flight() && e.state != EntryState::Check),
        "{left:?}"
    );
    assert!(profile.values().all(|m| *m == 0));
    assert!(store::ledger(&conn)
        .unwrap()
        .iter()
        .all(|r| r.attempt == 0 && r.entry_id.is_none()));
    let e = only_entry_or_none(&conn);
    assert!(e.is_none());
}

fn only_entry_or_none(conn: &Connection) -> Option<store::EntryRow> {
    let mut all = store::entries(conn, "player").unwrap();
    assert!(all.len() <= 1);
    all.pop()
}

#[tokio::test]
async fn a_stale_not_saved_answer_changes_nothing() {
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |s| {
        s.save_mode = SaveMode::Lost
    })
    .await;
    let conn = database.lock();
    let id = only_entry(&conn).id;
    store::apply_outcome(
        &conn,
        id,
        &Outcome::NotSaved {
            before: 5,
            target: 9,
        },
        0,
    )
    .unwrap();
    let e = only_entry(&conn);
    assert_eq!((e.before, e.target), (Some(0), Some(30)));
}

#[tokio::test]
async fn what_is_owed_is_read_again_before_the_attempt_is_stored() {
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    let o = send_meanwhile(
        &database,
        &mut profile,
        JULY_1 + 2 * H,
        Box::new(|conn: &Connection| {
            store::set_game(conn, "a", Some("hades"), true, 0).unwrap();
        }),
    )
    .await;
    assert!(matches!(o, Some(Outcome::Failed { .. })), "{o:?}");
    assert!(profile.is_empty());
    assert!(store::entries(&database.lock(), "player")
        .unwrap()
        .iter()
        .all(|e| !e.in_flight()));
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    let o = send_meanwhile(
        &database,
        &mut profile,
        JULY_1 + 2 * H,
        Box::new(|conn: &Connection| {
            store::set_game(conn, "a", Some("alpha"), false, 0).unwrap();
        }),
    )
    .await;
    assert!(matches!(o, Some(Outcome::Failed { .. })), "{o:?}");
    assert!(profile.is_empty());
    send(&database, &mut profile, JULY_1 + 5 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "alpha", "2026-07-01"), 30);
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 0);
    let database = db();
    {
        let conn = database.lock();
        for g in ["a", "b"] {
            add_game(&conn, g);
            store::set_game(&conn, g, Some("hades"), false, 0).unwrap();
        }
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 1800);
        add_session(&conn, "b", JULY_1 + 2 * H, 600);
        refresh(&conn, JULY_1 + 3 * H);
    }
    let mut profile = Profile::new();
    let o = send_meanwhile(
        &database,
        &mut profile,
        JULY_1 + 3 * H,
        Box::new(|conn: &Connection| {
            store::set_game(conn, "b", Some("hades"), true, 0).unwrap();
        }),
    )
    .await;
    assert!(matches!(o, Some(Outcome::Failed { .. })), "{o:?}");
    assert!(profile.is_empty());
    let e = only_entry(&database.lock());
    assert!(!e.in_flight() && e.pending == 30, "{e:?}");
    send(&database, &mut profile, JULY_1 + 5 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    let o = send_meanwhile(
        &database,
        &mut profile,
        JULY_1 + 2 * H,
        Box::new(|conn: &Connection| {
            conn.execute("DELETE FROM play_sessions", []).unwrap();
            refresh(conn, JULY_1 + 2 * H);
        }),
    )
    .await;
    assert!(matches!(o, Some(Outcome::Failed { .. })), "{o:?}");
    assert!(profile.is_empty());
}

#[tokio::test]
async fn a_backup_from_before_an_edit_does_not_log_again() {
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |_| {}).await;
    let conn = database.lock();
    conn.execute(
        "UPDATE play_sessions SET startedAt=startedAt+600000,endedAt=endedAt+600000,edited=1",
        [],
    )
    .unwrap();
    refresh(&conn, JULY_1 + 3 * H);
    conn.execute("DELETE FROM play_sessions", []).unwrap();
    add_session(&conn, "a", JULY_1 + H, 1800);
    refresh(&conn, JULY_1 + 4 * H);
    assert!(
        store::next_job(&conn, JULY_1 + 4 * H, &HashSet::new(), true)
            .unwrap()
            .is_none()
    );
    assert_eq!(store::ledger(&conn).unwrap().len(), 1);
}

#[tokio::test]
async fn a_reused_id_that_is_then_edited_is_a_new_session() {
    let database = one_game("hades", 1800);
    let mut profile = Profile::new();
    send(&database, &mut profile, JULY_1 + 2 * H, |_| {}).await;
    {
        let conn = database.lock();
        let old: i64 = conn
            .query_row("SELECT id FROM play_sessions", [], |r| r.get(0))
            .unwrap();
        conn.execute("DELETE FROM play_sessions", []).unwrap();
        refresh(&conn, JULY_1 + 3 * H);
        let new = add_session(&conn, "a", JULY_1 + 4 * H, 600);
        assert_eq!(new, old, "SQLite reuses the id");
        refresh(&conn, JULY_1 + 5 * H);
        conn.execute(
        "UPDATE play_sessions SET startedAt=startedAt+60000,endedAt=endedAt+60000,seconds=900,edited=1",
        [],
    )
    .unwrap();
        refresh(&conn, JULY_1 + 6 * H);
        let ledger = store::ledger(&conn).unwrap();
        assert_eq!(ledger.len(), 2);
        assert_eq!(
            (ledger[0].credited, ledger[1].credited, ledger[1].seconds),
            (1800, 0, 900)
        );
    }
    send(&database, &mut profile, JULY_1 + 7 * H, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 45);
}

#[tokio::test]
async fn a_followed_move_is_not_the_users_link_and_a_busy_target_counts_attempts() {
    let database = db();
    let mut profile = Profile::new();
    {
        let conn = database.lock();
        for (g, p) in [("a", "hades"), ("b", "alpha")] {
            add_game(&conn, g);
            store::set_game(&conn, g, Some(p), false, 0).unwrap();
        }
        connected(&conn, JULY_1);
        add_session(&conn, "a", JULY_1 + H, 600);
        add_session(&conn, "b", JULY_1 + 2 * H, 600);
        refresh(&conn, JULY_1 + 3 * H);
    }
    let alpha = store::entries(&database.lock(), "player")
        .unwrap()
        .into_iter()
        .find(|e| e.unit == Unit::Page("alpha".into()))
        .unwrap();
    {
        let conn = database.lock();
        let plan = store::prepare(&conn, alpha.id, JULY_1, true)
            .unwrap()
            .unwrap();
        store::begin_attempt(&conn, &plan, 0, 10, 0).unwrap();
    }
    let hades = store::entries(&database.lock(), "player")
        .unwrap()
        .into_iter()
        .find(|e| e.unit == Unit::Page("hades".into()))
        .unwrap();
    let conn = database.lock();
    store::apply_outcome(
        &conn,
        hades.id,
        &Outcome::Redirect {
            slug: "alpha".into(),
        },
        0,
    )
    .unwrap();
    let left = store::entry(&conn, hades.id).unwrap();
    assert!(left.as_ref().is_none_or(|e| e.pending == 0), "{left:?}");
    let alpha_now = store::entry(&conn, alpha.id).unwrap().unwrap();
    assert_eq!(
        (alpha_now.before, alpha_now.target, alpha_now.pending),
        (Some(0), Some(10), 20)
    );
    for _ in 0..5 {
        let next = store::next_job(&conn, JULY_1 + 9 * 24 * H, &HashSet::new(), true).unwrap();
        assert!(next.is_none_or(|e| e.id != hades.id));
    }
    conn.execute(
        "INSERT INTO backloggd_entries(account,unit,day,gameId,sentMinutes,pendingMinutes,state,updatedAt) VALUES('player','page:beta','2026-07-01','a',5,3,'waiting',0)",
        [],
    )
    .unwrap();
    let beta = conn.last_insert_rowid();
    conn.execute(
        "UPDATE backloggd_ledger SET entryId=?,credited=300 WHERE gameId='a'",
        [beta],
    )
    .unwrap();
    store::apply_outcome(
        &conn,
        beta,
        &Outcome::Redirect {
            slug: "alpha".into(),
        },
        0,
    )
    .unwrap();
    let b = store::entry(&conn, beta).unwrap().unwrap();
    assert_eq!((b.state, b.attempts), (EntryState::Failed, 1));
    assert!(b.next_at >= plan::entry_backoff_ms(1));
    for n in 2..=3 {
        store::apply_outcome(
            &conn,
            beta,
            &Outcome::Redirect {
                slug: "alpha".into(),
            },
            0,
        )
        .unwrap();
        assert_eq!(store::entry(&conn, beta).unwrap().unwrap().attempts, n);
    }
    let next = store::next_job(&conn, JULY_1 + 30 * 24 * H, &HashSet::new(), true).unwrap();
    assert!(next.is_none_or(|e| e.id != beta));
    assert_eq!(
        store::game_prefs(&conn, "a").unwrap().page,
        Some(page_url("hades"))
    );
    assert_eq!(
        store::resolve_slug(&conn, "a").unwrap(),
        Some(("alpha".into(), store::PageSource::User))
    );
    let _ = &mut profile;
}

#[tokio::test]
async fn calendar_render_delays_are_waited_out() {
    let mut s = site();
    s.lag = true;
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(outcome, Outcome::Saved { first: true, .. }),
        "{outcome:?}"
    );
    assert_eq!(s.started_days, vec!["2026-07-03".to_string()]);
    let mut s = site();
    s.lag = true;
    s.profile
        .insert(("player".into(), "hades".into(), "2026-06-10".into()), 20);
    let (outcome, s, _) = run(s, &input(10)).await;
    assert!(
        matches!(outcome, Outcome::Saved { first: false, .. }),
        "{outcome:?}"
    );
    assert!(s.started_days.is_empty());
}

#[test]
fn an_account_switch_is_shown_and_the_editors_form_is_described() {
    let source = include_str!("mod.rs");
    assert!(source.contains("changed.then(|| ACCOUNT_CHANGED.to_string())"));
    let js = script::PAGE_JS;
    assert!(js.contains("input[type=\"hidden\"][name=\"_method\"]"));
    assert!(js.contains("form.actionId = /\\/\\d+\\/?$/.test("));
    assert!(script::structure(
        r#"{"items":[],"form":{"method":"PATCH","actionId":false,"remove":false}}"#
    )
    .is_err());
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

#[derive(Clone, Debug)]
struct Played {
    account: Option<String>,
    day: String,
    eligible: bool,
    seconds: i64,
    max_seconds: i64,
    game: String,
    pages: std::collections::BTreeSet<String>,
    clean: bool,
    open: bool,
    first_start: i64,
    first_seconds: i64,
    start: i64,
    also: Option<String>,
}

impl Played {
    fn counts_for(&self, user: &str) -> bool {
        self.account.as_deref() == Some(user) || self.also.as_deref() == Some(user)
    }
}

const GAMES: [&str; 4] = ["g1", "g2", "g3", "g4"];
const PAGES: [&str; 4] = ["alpha", "beta", "gamma", "delta"];
const MOVED: (&str, &str) = ("delta", "epsilon");

struct World {
    db: crate::db::Db,
    profile: Profile,
    tz: i64,
    now: i64,
    site_user: String,
    connected: Option<String>,
    hidden: HashSet<String>,
    tracking_out: HashSet<String>,
    backloggd_out: HashSet<String>,
    pages: HashMap<String, String>,
    played: Vec<Played>,
    ids: HashMap<i64, usize>,
    deleted: Vec<usize>,
    wrong: HashSet<(String, String, String)>,
    outcomes: HashMap<&'static str, u32>,
    calm: bool,
}

fn outcome_name(o: &Outcome) -> &'static str {
    match o {
        Outcome::Saved { .. } => "saved",
        Outcome::AlreadyLogged { .. } => "already",
        Outcome::NotSaved { .. } => "notSaved",
        Outcome::Check { .. } => "check",
        Outcome::Needs(_) => "needs",
        Outcome::Failed { .. } => "failed",
        Outcome::Unknown { .. } => "unknown",
        Outcome::Redirect { .. } => "redirect",
        Outcome::Stopped(_) => "stopped",
        Outcome::Cancelled => "cancelled",
    }
}

fn first_page(i: usize) -> &'static str {
    if i == GAMES.len() - 1 {
        MOVED.0
    } else {
        PAGES[i % 3]
    }
}

fn expand(pages: &std::collections::BTreeSet<String>) -> HashSet<String> {
    let mut out: HashSet<String> = pages.iter().cloned().collect();
    if pages.contains(MOVED.0) {
        out.insert(MOVED.1.to_string());
    }
    out
}

impl World {
    fn new() -> Self {
        let mut w = Self {
            db: db(),
            profile: Profile::new(),
            tz: 0,
            now: JULY_1,
            site_user: "player".into(),
            connected: None,
            hidden: HashSet::new(),
            tracking_out: HashSet::new(),
            backloggd_out: HashSet::new(),
            pages: HashMap::new(),
            played: Vec::new(),
            ids: HashMap::new(),
            deleted: Vec::new(),
            wrong: HashSet::new(),
            outcomes: HashMap::new(),
            calm: false,
        };
        {
            let conn = w.db.lock();
            for (i, g) in GAMES.iter().enumerate() {
                add_game(&conn, g);
                store::set_game(&conn, g, Some(first_page(i)), false, 0).unwrap();
            }
        }
        for (i, g) in GAMES.iter().enumerate() {
            w.pages.insert(g.to_string(), first_page(i).to_string());
        }
        w.connect("player");
        w
    }

    fn refresh(&self) {
        let tz = self.tz;
        store::refresh(&self.db.lock(), |ms| Some(day_at_offset(ms, tz)), self.now).unwrap();
    }

    fn connect(&mut self, user: &str) {
        store::connect(&self.db.lock(), user, self.now).unwrap();
        self.connected = Some(user.to_string());
        self.site_user = user.to_string();
    }

    fn game_ok(&self, game: &str) -> bool {
        !self.hidden.contains(game)
            && !self.tracking_out.contains(game)
            && !self.backloggd_out.contains(game)
    }

    fn live_of_game(&self, game: &str) -> Vec<usize> {
        self.ids
            .values()
            .copied()
            .filter(|i| self.played[*i].game == game)
            .collect()
    }

    fn write_settings(&self) {
        let conn = self.db.lock();
        let mut settings = crate::db::get_settings(&conn).unwrap();
        settings.tracking_excluded_game_ids = self.tracking_out.iter().cloned().collect();
        conn.execute(
            "UPDATE settings SET value=? WHERE key='app'",
            [serde_json::to_string(&settings).unwrap()],
        )
        .unwrap();
    }

    fn spoil_game(&mut self, game: &str) {
        for i in self.live_of_game(game) {
            self.played[i].clean = false;
            if self.played[i].open {
                self.played[i].eligible = false;
            }
        }
    }

    fn set_page(&mut self, game: &str, page: &str) {
        self.pages.insert(game.to_string(), page.to_string());
        for i in self.live_of_game(game) {
            self.played[i].pages.insert(page.to_string());
            self.played[i].clean = false;
        }
    }

    fn insert(&mut self, game: &str, start: i64, seconds: i64, open: bool) -> i64 {
        let conn = self.db.lock();
        if open {
            conn.execute(
                "INSERT INTO play_sessions(gameId,startedAt,seconds,source) VALUES(?,?,?,'detected')",
                params![game, start, seconds],
            )
            .unwrap();
        } else {
            conn.execute(
                "INSERT INTO play_sessions(gameId,startedAt,endedAt,seconds,source) VALUES(?,?,?,?,'launch')",
                params![game, start, start + seconds * 1000, seconds],
            )
            .unwrap();
        }
        conn.last_insert_rowid()
    }

    fn play(&mut self, game: &str, seconds: i64, open: bool) {
        let start = self.now;
        let id = self.insert(game, start, seconds, open);
        self.played.push(Played {
            account: self.connected.clone(),
            day: day_at_offset(start, self.tz),
            eligible: self.connected.is_some() && self.game_ok(game),
            seconds,
            max_seconds: seconds,
            game: game.to_string(),
            pages: [self.pages[game].clone()].into(),
            clean: true,
            open,
            first_start: start,
            first_seconds: seconds,
            start,
            also: None,
        });
        self.ids.insert(id, self.played.len() - 1);
        self.now += seconds * 1000 + 1000;
    }

    fn random_id(&mut self, rng: &mut Rng, closed: bool) -> Option<i64> {
        let mut ids: Vec<i64> = self
            .ids
            .iter()
            .filter(|(_, i)| !closed || !self.played[**i].open)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        (!ids.is_empty()).then(|| ids[rng.below(ids.len() as u64) as usize])
    }

    fn delete(&mut self, id: i64) {
        self.db
            .lock()
            .execute("DELETE FROM play_sessions WHERE id=?", [id])
            .unwrap();
        let i = self.ids.remove(&id).unwrap();
        self.played[i].clean = false;
        self.deleted.push(i);
    }

    fn step(&mut self, rng: &mut Rng) {
        let game = rng.pick(&GAMES).to_string();
        let roll = if self.calm {
            match rng.below(28) {
                r @ 0..=20 => r,
                _ => 99,
            }
        } else {
            rng.below(44)
        };
        match roll {
            0..=15 => self.play(&game, 20 + rng.below(2400) as i64, false),
            16 | 17 => self.play(&game, 10 + rng.below(300) as i64, true),
            18 | 19 => {
                let open: Vec<i64> = self
                    .ids
                    .iter()
                    .filter(|(_, i)| self.played[**i].open)
                    .map(|(id, _)| *id)
                    .collect();
                if let Some(id) = open.first().copied() {
                    let i = self.ids[&id];
                    let more = rng.below(1200) as i64;
                    self.played[i].seconds += more;
                    self.played[i].max_seconds = self.played[i].seconds;
                    let s = self.played[i].seconds;
                    let close = rng.below(2) == 0;
                    let conn = self.db.lock();
                    if close {
                        conn.execute("UPDATE play_sessions SET seconds=?2,endedAt=startedAt+?2*1000 WHERE id=?1", params![id, s]).unwrap();
                    } else {
                        conn.execute(
                            "UPDATE play_sessions SET seconds=?2 WHERE id=?1",
                            params![id, s],
                        )
                        .unwrap();
                    }
                    drop(conn);
                    self.played[i].open = !close;
                    self.now += more * 1000;
                }
            }
            20 => {
                if let Some(id) = self.random_id(rng, true) {
                    let i = self.ids[&id];
                    let seconds = 1 + rng.below(3000) as i64;
                    let shift = if rng.below(2) == 0 {
                        0
                    } else {
                        rng.below(4 * H as u64) as i64
                    };
                    self.db
                        .lock()
                        .execute(
                            "UPDATE play_sessions SET seconds=?2,startedAt=startedAt+?3,endedAt=startedAt+?3+?2*1000,edited=1 WHERE id=?1",
                            params![id, seconds, shift],
                        )
                        .unwrap();
                    let p = &mut self.played[i];
                    if seconds < p.seconds {
                        p.clean = false;
                    }
                    p.seconds = seconds;
                    p.start += shift;
                    p.max_seconds = p.max_seconds.max(seconds);
                }
            }
            21 => {
                if let Some(id) = self.random_id(rng, true) {
                    self.delete(id);
                }
            }
            22 | 23 => {
                if !self.deleted.is_empty() {
                    let i = self
                        .deleted
                        .remove(rng.below(self.deleted.len() as u64) as usize);
                    let conn = self.db.lock();
                    let old = rng.below(2) == 0;
                    let (start, seconds) = if old {
                        (self.played[i].first_start, self.played[i].first_seconds)
                    } else {
                        let p = &self.played[i];
                        (p.first_start, p.seconds)
                    };
                    let game = self.played[i].game.clone();
                    drop(conn);
                    let id = self.insert(&game, start, seconds, false);
                    let p = &mut self.played[i];
                    p.open = false;
                    p.seconds = seconds;
                    p.start = start;
                    p.max_seconds = p.max_seconds.max(seconds);
                    let page = self.pages[&game].clone();
                    self.played[i].pages.insert(page);
                    self.ids.insert(id, i);
                }
            }
            24 => {
                let moving: Vec<i64> = if rng.below(2) == 0 {
                    let other = rng.pick(&GAMES).to_string();
                    self.ids
                        .iter()
                        .filter(|(_, i)| self.played[**i].game == other)
                        .map(|(id, _)| *id)
                        .collect()
                } else {
                    self.random_id(rng, false).into_iter().collect()
                };
                for id in moving {
                    self.db
                        .lock()
                        .execute(
                            "UPDATE play_sessions SET gameId=? WHERE id=?",
                            params![game, id],
                        )
                        .unwrap();
                    let i = self.ids[&id];
                    let page = self.pages[&game].clone();
                    let p = &mut self.played[i];
                    if p.game != game {
                        p.clean = false;
                    }
                    p.game = game.clone();
                    p.pages.insert(page);
                    if p.open
                        && !(!self.hidden.contains(&game)
                            && !self.tracking_out.contains(&game)
                            && !self.backloggd_out.contains(&game))
                    {
                        p.eligible = false;
                    }
                }
            }
            25 => {
                if !self.hidden.remove(&game) {
                    self.hidden.insert(game.clone());
                    self.spoil_game(&game);
                }
                self.db
                    .lock()
                    .execute(
                        "UPDATE games SET hidden=? WHERE id=?",
                        params![self.hidden.contains(&game) as i64, game],
                    )
                    .unwrap();
            }
            26 => {
                if !self.tracking_out.remove(&game) {
                    self.tracking_out.insert(game.clone());
                    self.spoil_game(&game);
                }
                self.write_settings();
            }
            27 => {
                if !self.backloggd_out.remove(&game) {
                    self.backloggd_out.insert(game.clone());
                    self.spoil_game(&game);
                }
                let page = self.pages[&game].clone();
                self.refresh();
                store::set_game(
                    &self.db.lock(),
                    &game,
                    Some(&page),
                    self.backloggd_out.contains(&game),
                    self.now,
                )
                .unwrap();
            }
            28 => {
                let auto = store::account(&self.db.lock()).unwrap().auto;
                store::set_value(&self.db.lock(), "auto", if auto { "0" } else { "1" }).unwrap();
            }
            29 => {
                if let Some(user) = self.connected.take() {
                    store::disconnect(&self.db.lock(), self.now).unwrap();
                    for p in self.played.iter_mut().filter(|p| p.counts_for(&user)) {
                        p.clean = false;
                        if p.open {
                            p.eligible = false;
                        }
                    }
                } else {
                    let user = if rng.below(4) == 0 { "other" } else { "player" };
                    self.connect(user);
                }
            }
            30 => {
                self.site_user = if self.site_user == "intruder" {
                    self.connected.clone().unwrap_or_else(|| "player".into())
                } else {
                    "intruder".into()
                };
            }
            31 | 32 => self.tz = *rng.pick(&[-600, -300, 0, 60, 330, 600]),
            33 => {
                let page = rng.pick(&PAGES).to_string();
                self.set_page(&game, &page);
                store::set_game(
                    &self.db.lock(),
                    &game,
                    Some(&page),
                    self.backloggd_out.contains(&game),
                    self.now,
                )
                .unwrap();
            }
            34 => {
                if let Some(id) = self.ids.keys().copied().max() {
                    if !self.played[self.ids[&id]].open {
                        self.delete(id);
                        self.refresh();
                        self.play(&game, 30 + rng.below(1200) as i64, false);
                        self.refresh();
                        if let Some(new) = self.ids.keys().copied().max() {
                            let i = self.ids[&new];
                            let seconds = self.played[i].seconds + rng.below(600) as i64;
                            self.db
                                .lock()
                                .execute(
                                    "UPDATE play_sessions SET seconds=?2,startedAt=startedAt+60000,endedAt=startedAt+60000+?2*1000,edited=1 WHERE id=?1",
                                    params![new, seconds],
                                )
                                .unwrap();
                            self.played[i].seconds = seconds;
                            self.played[i].start += 60000;
                            self.played[i].max_seconds = seconds;
                        }
                    }
                }
            }
            35..=38 => self.choose_past(rng, &game),
            _ => self.now += rng.below(6 * H as u64) as i64,
        }
        self.refresh();
    }

    fn answer_checks(&mut self, mut rng: Option<&mut Rng>) {
        let Some(user) = self.connected.clone() else {
            return;
        };
        let conn = self.db.lock();
        for e in store::entries(&conn, &user).unwrap() {
            if e.state != EntryState::Check {
                continue;
            }
            let slug = e.unit.slug().unwrap().to_string();
            let correct = e.target == Some(minutes(&self.profile, &user, &slug, &e.day));
            let wrongly = rng.as_deref_mut().is_some_and(|r| r.below(3) == 0);
            let logged = if wrongly { !correct } else { correct };
            if logged != correct {
                self.wrong.insert((user.clone(), slug, e.day.clone()));
            }
            store::resolve_check(&conn, e.id, logged, self.now).unwrap();
        }
    }

    async fn job(&mut self, mut rng: Option<&mut Rng>) -> bool {
        self.now += SETTLE_MS + 30_000;
        if rng.is_some() {
            self.answer_checks(rng.as_deref_mut());
        }
        let auto = store::account(&self.db.lock()).unwrap().auto;
        let mut plans = {
            let conn = self.db.lock();
            let Some(row) = store::next_job(&conn, self.now, &HashSet::new(), auto).unwrap() else {
                return false;
            };
            store::prepare_batch(
                &conn,
                &row,
                self.now,
                &HashSet::new(),
                auto,
                &day_at_offset(self.now, 0),
            )
            .unwrap()
        };
        if plans.is_empty() {
            return false;
        }
        let mut s = site();
        let mut meanwhile: Option<(Meanwhile, WorldChange)> = None;
        let (mut timeout, mut crash) = (false, false);
        if let Some(rng) = rng {
            plans.truncate(1 + rng.below(20) as usize);
            if rng.below(3) == 0 {
                s.fail_after = Some(rng.below(150 + 60 * plans.len() as u64) as u32);
                s.fail_cancel = rng.below(3) == 0;
            }
            s.save_mode = *rng.pick(&[
                SaveMode::Works,
                SaveMode::Works,
                SaveMode::Lost,
                SaveMode::Silent,
            ]);
            s.lag = rng.below(3) == 0;
            timeout = rng.below(10) == 0;
            crash = rng.below(8) == 0;
            if !self.calm && rng.below(12) == 0 {
                let keys: Vec<(String, String, String)> = self.profile.keys().cloned().collect();
                if !keys.is_empty() {
                    let key = keys[rng.below(keys.len() as u64) as usize].clone();
                    *self.profile.get_mut(&key).unwrap() += 5;
                    self.wrong.insert(key);
                }
            }
            if !self.calm && rng.below(6) == 0 {
                let game = rng.pick(&GAMES).to_string();
                let now = self.now;
                if rng.below(2) == 0 {
                    let page = rng.pick(&PAGES).to_string();
                    let excluded = self.backloggd_out.contains(&game);
                    let (g, p) = (game.clone(), page.clone());
                    meanwhile = Some((
                        Box::new(move |conn: &Connection| {
                            store::set_game(conn, &g, Some(&p), excluded, now).unwrap()
                        }),
                        Box::new(move |w: &mut World| w.set_page(&game, &page)),
                    ));
                } else {
                    let page = self.pages[&game].clone();
                    let g = game.clone();
                    meanwhile = Some((
                        Box::new(move |conn: &Connection| {
                            store::set_game(conn, &g, Some(&page), true, now).unwrap()
                        }),
                        Box::new(move |w: &mut World| {
                            w.backloggd_out.insert(game.clone());
                            w.spoil_game(&game);
                        }),
                    ));
                }
            }
        }
        s.profile = std::mem::take(&mut self.profile);
        s.user = self.site_user.clone();
        s.pages = PAGES
            .iter()
            .chain([&MOVED.1])
            .map(|p| p.to_string())
            .collect();
        s.moved
            .insert(MOVED.0.into(), format!("/games/{}/", MOVED.1));
        s.today = day_at_offset(self.now, self.tz);
        let lead = plans[0].clone();
        let job = JobInput {
            slug: lead.slug.clone(),
            day: lead.day.clone(),
            today: s.today.clone(),
            add: lead.add,
            pending: lead.pending,
            already_logged: lead.already_logged,
            status_owed: lead.status_owed,
            playing_allowed: lead.playing_allowed,
            user: lead.account.clone(),
            more: plans[1..].iter().map(|p| (p.day.clone(), p.add)).collect(),
        };
        let (db_part, world_part) = match meanwhile {
            Some((d, w)) => (Some(d), Some(w)),
            None => (None, None),
        };
        let shared: std::sync::Arc<std::sync::Mutex<Option<Meanwhile>>> =
            std::sync::Arc::new(std::sync::Mutex::new(db_part));
        let hook: Option<Meanwhile> = {
            let shared = shared.clone();
            Some(Box::new(move |conn: &Connection| {
                if let Some(f) = shared.lock().unwrap().take() {
                    f(conn);
                }
            }))
        };
        let fake = Sim {
            site: std::sync::Mutex::new(s),
            db: Some(&self.db),
            plans: plans.clone(),
            persisted: std::sync::Mutex::new(None),
            persist_fails: false,
            on_persist: std::sync::Mutex::new(hook),
        };
        let mut results = job::run(&fake, &job).await;
        self.profile = fake.site.into_inner().unwrap().profile;
        if let Some(f) = shared.lock().unwrap().take() {
            f(&self.db.lock());
        }
        if let Some(w) = world_part {
            w(self);
        }
        if timeout {
            results = vec![(
                lead.day.clone(),
                Outcome::Failed {
                    message: "Backloggd took too long to answer.",
                    step: "timeout",
                    page: None,
                },
            )];
        }
        for (_, o) in &results {
            *self.outcomes.entry(outcome_name(o)).or_default() += 1;
        }
        if results
            .iter()
            .filter(|(_, o)| matches!(o, Outcome::Saved { .. }))
            .count()
            > 1
        {
            *self.outcomes.entry("batch").or_default() += 1;
        }
        let skip = crash
            && results.iter().any(|(_, o)| {
                matches!(
                    o,
                    Outcome::Saved { .. } | Outcome::Unknown { .. } | Outcome::AlreadyLogged { .. }
                )
            });
        if !skip {
            store::apply_batch(&self.db.lock(), &plans, &results, self.now).unwrap();
        }
        if results
            .iter()
            .any(|(_, o)| *o == Outcome::Needs(NeedReason::OtherAccount))
        {
            self.site_user = self.connected.clone().unwrap_or_default();
        }
        self.refresh();
        self.check_safety();
        true
    }

    fn choose_past(&mut self, rng: &mut Rng, game: &str) {
        let Some(user) = self.connected.clone() else {
            return;
        };
        if !self.game_ok(game) {
            return;
        }
        let tz = self.tz;
        let listed = {
            let conn = self.db.lock();
            store::past_sessions(&conn, game, |ms| Some(day_at_offset(ms, tz)), self.now).unwrap()
        };
        let picked: Vec<i64> = listed
            .iter()
            .filter(|s| s.state == plan::PastState::Available && rng.below(2) == 0)
            .map(|s| s.id)
            .collect();
        if picked.is_empty() {
            return;
        }
        let mut ids = picked.clone();
        ids.push(picked[0]);
        store::choose(
            &self.db.lock(),
            game,
            &ids,
            |ms| Some(day_at_offset(ms, tz)),
            self.now,
        )
        .unwrap();
        *self.outcomes.entry("chosen").or_default() += picked.len() as u32;
        for id in picked {
            let i = self.ids[&id];
            let p = &mut self.played[i];
            if p.account.is_none() {
                p.day = day_at_offset(p.start, tz);
            }
            if p.account.as_deref() != Some(user.as_str()) {
                p.also = Some(user.clone());
            }
            p.eligible = true;
            p.clean = false;
        }
    }
    fn check_safety(&self) {
        for ((user, page, day), minutes) in &self.profile {
            if self
                .wrong
                .contains(&(user.clone(), page.clone(), day.clone()))
            {
                continue;
            }
            let seconds: i64 = self
                .played
                .iter()
                .filter(|p| {
                    p.eligible
                        && p.counts_for(user)
                        && p.day == *day
                        && expand(&p.pages).contains(page)
                })
                .map(|p| p.max_seconds)
                .sum();
            if *minutes > seconds / 60 {
                for p in self.played.iter().filter(|p| p.day == *day) {
                    eprintln!("played: {p:?}");
                }
                for r in store::ledger(&self.db.lock())
                    .unwrap()
                    .iter()
                    .filter(|r| r.day == *day)
                {
                    eprintln!("ledger: {r:?}");
                }
                for e in store::entries(&self.db.lock(), user)
                    .unwrap()
                    .iter()
                    .filter(|e| e.day == *day)
                {
                    eprintln!("entry: {e:?}");
                }
            }
            assert!(
                *minutes <= seconds / 60,
                "{user} {page} {day}: {minutes} minutes on Backloggd for {seconds} s of play"
            );
        }
    }
}

#[tokio::test]
async fn randomised_sequences_never_count_a_minute_twice_and_deliver_the_rest() {
    let (mut sent, mut outcomes, mut equal) = (0i64, HashMap::<&'static str, u32>::new(), 0usize);
    for seed in [1u64, 7, 42, 99, 1234, 31337, 65_537, 0x9e37_79b9, 2024] {
        let mut rng = Rng(seed);
        let mut w = World::new();
        for _ in 0..200 {
            w.step(&mut rng);
            if rng.below(2) == 0 {
                w.job(Some(&mut rng)).await;
            }
        }
        if w.connected.is_none() {
            w.connect("player");
        }
        for (i, g) in GAMES.iter().enumerate() {
            let page = PAGES[i % 3];
            if w.pages[*g] != page {
                w.set_page(g, page);
                store::set_game(
                    &w.db.lock(),
                    g,
                    Some(page),
                    w.backloggd_out.contains(*g),
                    w.now,
                )
                .unwrap();
            }
        }
        w.hidden.clear();
        w.tracking_out.clear();
        w.write_settings();
        w.db.lock()
            .execute("UPDATE games SET hidden=0", [])
            .unwrap();
        for g in std::mem::take(&mut w.backloggd_out) {
            let page = w.pages[&g].clone();
            store::set_game(&w.db.lock(), &g, Some(&page), false, w.now).unwrap();
        }
        w.refresh();
        w.site_user = w.connected.clone().unwrap();
        w.calm = true;
        w.now += 3 * 24 * H;
        for _ in 0..100 {
            w.step(&mut rng);
            if rng.below(2) == 0 {
                w.job(Some(&mut rng)).await;
            }
        }
        let open: Vec<i64> = w
            .ids
            .iter()
            .filter(|(_, i)| w.played[**i].open)
            .map(|(id, _)| *id)
            .collect();
        for id in open {
            w.db.lock()
                .execute(
                    "UPDATE play_sessions SET endedAt=startedAt+seconds*1000 WHERE id=?",
                    [id],
                )
                .unwrap();
            let i = w.ids[&id];
            w.played[i].open = false;
        }
        if w.connected.is_none() {
            w.connect("player");
        }
        w.site_user = w.connected.clone().unwrap();
        store::set_value(&w.db.lock(), "auto", "1").unwrap();
        let user = w.connected.clone().unwrap();
        for _ in 0..400 {
            w.now += 2 * 24 * H;
            w.refresh();
            w.answer_checks(None);
            {
                let conn = w.db.lock();
                for e in store::entries(&conn, &user).unwrap() {
                    if e.state == EntryState::Failed && !e.in_flight() {
                        store::requeue(&conn, e.id, w.now).unwrap();
                    }
                }
            }
            if !w.job(None).await {
                let conn = w.db.lock();
                let busy = store::entries(&conn, &user)
                    .unwrap()
                    .iter()
                    .any(|e| e.in_flight() || e.pending > 0 || e.state == EntryState::Check);
                if !busy {
                    break;
                }
            }
        }
        w.check_safety();
        let conn = w.db.lock();
        for e in store::entries(&conn, &user).unwrap() {
            let Some(slug) = e.unit.slug() else { continue };
            if w.wrong
                .contains(&(user.clone(), slug.to_string(), e.day.clone()))
            {
                continue;
            }
            assert!(!e.in_flight() && e.pending == 0, "seed {seed}: {e:?}");
            assert_eq!(
                minutes(&w.profile, &user, slug, &e.day),
                e.sent,
                "seed {seed}: {e:?}"
            );
        }
        drop(conn);
        let mut groups: BTreeMap<(String, String), Vec<&Played>> = BTreeMap::new();
        for p in w.played.iter().filter(|p| p.counts_for(&user)) {
            for page in expand(&p.pages) {
                groups.entry((page, p.day.clone())).or_default().push(p);
            }
        }
        for ((page, day), plays) in groups {
            let clean = plays.iter().all(|p| {
                p.clean && p.eligible && p.pages.len() == 1 && expand(&p.pages).len() == 1
            });
            if !clean || w.wrong.contains(&(user.clone(), page.clone(), day.clone())) {
                continue;
            }
            let seconds: i64 = plays.iter().map(|p| p.seconds).sum();
            assert_eq!(
                minutes(&w.profile, &user, &page, &day),
                seconds / 60,
                "seed {seed}: {page} {day}"
            );
            equal += 1;
        }
        sent += w.profile.values().sum::<i64>();
        for (k, v) in &w.outcomes {
            *outcomes.entry(k).or_default() += v;
        }
    }
    eprintln!(
        "randomised: {sent} minutes sent, {equal} page-days checked exactly; outcomes {outcomes:?}"
    );
    assert!(sent > 2000, "{sent}");
    assert!(equal > 40, "{equal}");
    for kind in [
        "chosen",
        "batch",
        "saved",
        "already",
        "failed",
        "unknown",
        "needs",
        "redirect",
        "cancelled",
    ] {
        assert!(
            outcomes.get(kind).copied().unwrap_or(0) > 0,
            "{kind}: {outcomes:?}"
        );
    }
}

const D: i64 = 24 * H;

fn utc_tz(ms: i64) -> Option<String> {
    Some(day_at_offset(ms, 0))
}

async fn send_batch(
    database: &crate::db::Db,
    profile: &mut Profile,
    now: i64,
    auto: bool,
    tune: impl FnOnce(&mut Site),
) -> Vec<(String, Outcome)> {
    let plans = {
        let conn = database.lock();
        let Some(row) = store::next_job(&conn, now, &HashSet::new(), auto).unwrap() else {
            return Vec::new();
        };
        store::prepare_batch(
            &conn,
            &row,
            now,
            &HashSet::new(),
            auto,
            &day_at_offset(now, 0),
        )
        .unwrap()
    };
    if plans.is_empty() {
        return Vec::new();
    }
    let lead = plans[0].clone();
    let mut s = site();
    s.profile = std::mem::take(profile);
    s.user = lead.account.clone();
    s.pages = ["hades", "alpha", "beta", "gamma"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    s.today = day_at_offset(now, 0);
    tune(&mut s);
    let job = JobInput {
        slug: lead.slug.clone(),
        day: lead.day.clone(),
        today: s.today.clone(),
        add: lead.add,
        pending: lead.pending,
        already_logged: lead.already_logged,
        status_owed: lead.status_owed,
        playing_allowed: lead.playing_allowed,
        user: lead.account.clone(),
        more: plans[1..].iter().map(|p| (p.day.clone(), p.add)).collect(),
    };
    let fake = Sim {
        site: std::sync::Mutex::new(s),
        db: Some(database),
        plans: plans.clone(),
        persisted: std::sync::Mutex::new(None),
        persist_fails: false,
        on_persist: std::sync::Mutex::new(None),
    };
    let results = job::run(&fake, &job).await;
    let s = fake.site.into_inner().unwrap();
    *profile = s.profile.clone();
    LAST_SITE.with(|l| *l.borrow_mut() = Some(s));
    store::apply_batch(&database.lock(), &plans, &results, now).unwrap();
    results
}

thread_local! {
    static LAST_SITE: std::cell::RefCell<Option<Site>> = const { std::cell::RefCell::new(None) };
}

fn last_site() -> Site {
    LAST_SITE.with(|l| l.borrow_mut().take().unwrap())
}

fn library(page: &str, sessions: &[(i64, i64)], connected: i64) -> crate::db::Db {
    let database = db();
    {
        let conn = database.lock();
        add_game(&conn, "a");
        store::set_game(&conn, "a", Some(page), false, 0).unwrap();
        for (start, seconds) in sessions {
            add_session(&conn, "a", *start, *seconds);
        }
        store::connect(&conn, "player", connected).unwrap();
        refresh(&conn, connected + 1);
    }
    database
}

fn past(conn: &Connection, now: i64) -> Vec<store::PastSession> {
    store::sight(conn, utc_tz, now).unwrap();
    store::past_sessions(conn, "a", utc_tz, now).unwrap()
}

#[tokio::test]
async fn sessions_from_before_connecting_can_be_chosen_once() {
    let now = JULY_1 + 10 * D;
    let database = library(
        "hades",
        &[(JULY_1 + H, 1800), (JULY_1 + 2 * D, 0)],
        JULY_1 + 5 * D,
    );
    let ids: Vec<i64> = {
        let conn = database.lock();
        let list = past(&conn, now);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].state, PastState::TooShort);
        assert_eq!(
            (list[1].state, list[1].day.as_str()),
            (PastState::Available, "2026-07-01")
        );
        let id = list[1].id;
        assert_eq!(
            store::choose(&conn, "a", &[id, id], utc_tz, now).unwrap(),
            1
        );
        refresh(&conn, now);
        vec![id]
    };
    let mut profile = Profile::new();
    send_batch(&database, &mut profile, now, true, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    let conn = database.lock();
    assert_eq!(past(&conn, now)[1].state, PastState::Sent);
    assert_eq!(store::choose(&conn, "a", &ids, utc_tz, now).unwrap(), 0);
    refresh(&conn, now + D);
    assert!(store::next_job(&conn, now + D, &HashSet::new(), true)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn a_chosen_session_joins_its_days_remainder_exactly() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 90)], JULY_1 + 2 * H);
    let mut profile = Profile::new();
    {
        let conn = database.lock();
        add_session(&conn, "a", JULY_1 + 3 * H, 90);
        refresh(&conn, now);
    }
    send_batch(&database, &mut profile, now, true, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 1);
    {
        let conn = database.lock();
        let id = past(&conn, now)
            .into_iter()
            .find(|s| s.state == PastState::Available)
            .unwrap()
            .id;
        store::choose(&conn, "a", &[id], utc_tz, now).unwrap();
        refresh(&conn, now);
    }
    send_batch(&database, &mut profile, now + H, true, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 3);
}

#[tokio::test]
async fn while_paused_only_the_chosen_session_goes() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 300)], JULY_1 + 2 * H);
    let mut profile = Profile::new();
    {
        let conn = database.lock();
        add_session(&conn, "a", JULY_1 + 3 * H, 600);
        store::set_value(&conn, "auto", "0").unwrap();
        refresh(&conn, now);
        assert!(store::next_job(&conn, now, &HashSet::new(), false)
            .unwrap()
            .is_none());
        let list = past(&conn, now);
        assert!(list.iter().all(|s| s.state == PastState::Available));
        let id = list.iter().find(|s| s.started_at == JULY_1 + H).unwrap().id;
        store::choose(&conn, "a", &[id], utc_tz, now).unwrap();
        refresh(&conn, now);
    }
    send_batch(&database, &mut profile, now, false, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 5);
    refresh(&database.lock(), now + H);
    assert!(send_batch(&database, &mut profile, now + H, false, |_| {})
        .await
        .is_empty());
    store::set_value(&database.lock(), "auto", "1").unwrap();
    refresh(&database.lock(), now + 2 * H);
    send_batch(&database, &mut profile, now + 2 * H, true, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 15);
}

#[tokio::test]
async fn chosen_then_edited_deleted_merged_or_split_never_doubles() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600)], JULY_1 + 2 * H);
    let mut profile = Profile::new();
    let id = {
        let conn = database.lock();
        add_game(&conn, "b");
        store::set_game(&conn, "b", Some("alpha"), false, 0).unwrap();
        let id = past(&conn, now)[0].id;
        store::choose(&conn, "a", &[id], utc_tz, now).unwrap();
        conn.execute(
            "UPDATE play_sessions SET seconds=900,endedAt=startedAt+900000,edited=1 WHERE id=?",
            [id],
        )
        .unwrap();
        refresh(&conn, now);
        id
    };
    send_batch(&database, &mut profile, now, true, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 15);
    {
        let conn = database.lock();
        conn.execute("UPDATE play_sessions SET gameId='b' WHERE id=?", [id])
            .unwrap();
        refresh(&conn, now + H);
        conn.execute("UPDATE play_sessions SET gameId='a' WHERE id=?", [id])
            .unwrap();
        refresh(&conn, now + 2 * H);
        conn.execute("DELETE FROM play_sessions WHERE id=?", [id])
            .unwrap();
        refresh(&conn, now + 3 * H);
        assert!(store::next_job(&conn, now + 3 * H, &HashSet::new(), true)
            .unwrap()
            .is_none());
    }
    assert_eq!(profile.values().sum::<i64>(), 15);
}

#[test]
fn another_accounts_rows_and_the_games_state_decide_what_may_be_chosen() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600), (JULY_1 + 2 * H, 600)], JULY_1);
    let conn = database.lock();
    let rows = store::ledger(&conn).unwrap();
    conn.execute(
        "UPDATE backloggd_ledger SET account='other',credited=600 WHERE id=?",
        [rows[0].id],
    )
    .unwrap();
    conn.execute(
        "UPDATE backloggd_ledger SET account='other' WHERE id=?",
        [rows[1].id],
    )
    .unwrap();
    let list = past(&conn, now);
    let state_of = |sid: i64| list.iter().find(|s| s.id == sid).unwrap().state;
    assert_eq!(state_of(rows[0].session_id), PastState::Sent);
    assert_eq!(state_of(rows[1].session_id), PastState::Available);
    assert_eq!(
        store::choose(
            &conn,
            "a",
            &[rows[0].session_id, rows[1].session_id],
            utc_tz,
            now
        )
        .unwrap(),
        1
    );
    let after = store::ledger(&conn).unwrap();
    assert_eq!(
        (after[0].account.as_str(), after[0].credited),
        ("other", 600)
    );
    assert_eq!(
        (after[1].account.as_str(), after[1].chosen),
        ("player", true)
    );
    conn.execute("UPDATE games SET hidden=1", []).unwrap();
    refresh(&conn, now);
    assert_eq!(
        choose_refusal(&conn, "a").unwrap(),
        Some("This game is hidden. Show it in the library first.")
    );
    conn.execute("UPDATE games SET hidden=0", []).unwrap();
    refresh(&conn, now);
    assert!(store::entries(&conn, "player").unwrap().is_empty());
    assert_eq!(
        past(&conn, now)
            .iter()
            .find(|s| s.id == rows[1].session_id)
            .unwrap()
            .state,
        PastState::Available
    );
    store::set_game(&conn, "a", Some("hades"), true, 0).unwrap();
    assert_eq!(
        choose_refusal(&conn, "a").unwrap(),
        Some("This game is excluded from Backloggd.")
    );
    store::disconnect(&conn, now).unwrap();
    assert_eq!(
        choose_refusal(&conn, "a").unwrap(),
        Some("Connect Backloggd first.")
    );
}

#[test]
fn sessions_beyond_the_calendar_are_too_old() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 - 800 * D, 600)], JULY_1);
    let conn = database.lock();
    assert_eq!(past(&conn, now)[0].state, PastState::TooOld);
    assert_eq!(
        store::choose(&conn, "a", &[past(&conn, now)[0].id], utc_tz, now).unwrap(),
        0
    );
}

#[tokio::test]
async fn past_months_go_in_one_batch_and_the_earliest_day_is_started() {
    let now = JULY_1 + 20 * D;
    let days = [
        JULY_1 - 50 * D,
        JULY_1 - 20 * D,
        JULY_1 - 19 * D,
        JULY_1 + 3 * D,
    ];
    let sessions: Vec<(i64, i64)> = days.iter().map(|d| (*d + H, 600)).collect();
    let database = library("hades", &sessions, JULY_1 + 10 * D);
    {
        let conn = database.lock();
        let ids: Vec<i64> = past(&conn, now).iter().map(|s| s.id).collect();
        assert_eq!(store::choose(&conn, "a", &ids, utc_tz, now).unwrap(), 4);
        refresh(&conn, now);
    }
    let mut profile = Profile::new();
    let results = send_batch(&database, &mut profile, now, true, |_| {}).await;
    assert_eq!(
        results
            .iter()
            .filter(|(_, o)| matches!(o, Outcome::Saved { .. }))
            .count(),
        4,
        "{results:?}"
    );
    let s = last_site();
    assert_eq!(s.clicks.iter().filter(|c| *c == "save").count(), 1);
    for d in &days {
        assert_eq!(
            minutes(&profile, "player", "hades", &day_at_offset(*d, 0)),
            10
        );
    }
    assert_eq!(s.started_days, vec![day_at_offset(days[0], 0)]);
    assert_eq!(s.active, vec!["playing".to_string()]);
}

#[tokio::test]
async fn old_days_leave_the_status_alone() {
    for (age, playing) in [(29, true), (31, false)] {
        let now = JULY_1 + 60 * D;
        let database = library("hades", &[(now - age * D - H, 600)], JULY_1 + 59 * D);
        {
            let conn = database.lock();
            let id = past(&conn, now)[0].id;
            store::choose(&conn, "a", &[id], utc_tz, now).unwrap();
            refresh(&conn, now);
        }
        let mut profile = Profile::new();
        let results = send_batch(&database, &mut profile, now, true, |_| {}).await;
        let s = last_site();
        assert_eq!(
            s.clicks.contains(&"playing".to_string()),
            playing,
            "{age} days"
        );
        assert!(
            matches!(
                results[0].1,
                Outcome::Saved {
                    status_not_set: false,
                    ..
                }
            ),
            "{results:?}"
        );
    }
}

#[tokio::test]
async fn a_lost_confirmation_in_a_batch_is_read_back_day_by_day() {
    let now = JULY_1 + 20 * D;
    let database = library(
        "hades",
        &[
            (JULY_1 + H, 600),
            (JULY_1 + D + H, 600),
            (JULY_1 + 2 * D + H, 600),
        ],
        JULY_1,
    );
    let mut profile = Profile::new();
    let results = send_batch(&database, &mut profile, now, true, |s| {
        s.save_mode = SaveMode::Silent
    })
    .await;
    assert_eq!(
        results
            .iter()
            .filter(|(_, o)| matches!(o, Outcome::Unknown { .. }))
            .count(),
        3
    );
    for e in store::entries(&database.lock(), "player").unwrap() {
        assert!(e.in_flight());
    }
    for k in 1..=3 {
        let r = send_batch(&database, &mut profile, now + k * H, true, |_| {}).await;
        assert_eq!(r.len(), 1, "a read-back goes alone");
        assert!(matches!(r[0].1, Outcome::AlreadyLogged { .. }), "{r:?}");
    }
    assert_eq!(profile.values().sum::<i64>(), 30);
    assert!(store::entries(&database.lock(), "player")
        .unwrap()
        .iter()
        .all(|e| e.sent == 10 && !e.in_flight()));
}

#[tokio::test]
async fn a_bad_day_stops_the_batch_unsaved_and_then_goes_alone() {
    let now = JULY_1 + 20 * D;
    let database = library(
        "hades",
        &[
            (JULY_1 + H, 600),
            (JULY_1 + D + H, 600),
            (JULY_1 + 2 * D + H, 600),
        ],
        JULY_1,
    );
    let mut profile = Profile::new();
    let results = send_batch(&database, &mut profile, now, true, |s| {
        s.bad_day = Some("2026-07-02".into())
    })
    .await;
    assert!(profile.is_empty(), "nothing saved");
    assert!(!last_site().saved_clicked);
    let by_day: HashMap<String, Outcome> = results.into_iter().collect();
    assert!(matches!(
        by_day["2026-07-02"],
        Outcome::Failed { step: "day", .. }
    ));
    assert!(matches!(
        by_day["2026-07-03"],
        Outcome::Failed { step: "batch", .. }
    ));
    assert_eq!(by_day["2026-07-01"], Outcome::Cancelled);
    for k in 1..=8 {
        send_batch(&database, &mut profile, now + k * D, true, |_| {}).await;
    }
    assert_eq!(profile.values().sum::<i64>(), 30);
}

#[tokio::test]
async fn a_day_excluded_mid_batch_drops_out_before_it_is_stored() {
    let now = JULY_1 + 20 * D;
    let database = db();
    {
        let conn = database.lock();
        for g in ["a", "b"] {
            add_game(&conn, g);
            store::set_game(&conn, g, Some("hades"), false, 0).unwrap();
        }
        store::connect(&conn, "player", JULY_1).unwrap();
        add_session(&conn, "b", JULY_1 + H, 600);
        add_session(&conn, "a", JULY_1 + D + H, 600);
        refresh(&conn, now);
    }
    let plans = {
        let conn = database.lock();
        let row = store::next_job(&conn, now, &HashSet::new(), true)
            .unwrap()
            .unwrap();
        store::prepare_batch(
            &conn,
            &row,
            now,
            &HashSet::new(),
            true,
            &day_at_offset(now, 0),
        )
        .unwrap()
    };
    assert_eq!(plans.len(), 2);
    let lead = plans[0].clone();
    let mut s = site();
    s.today = day_at_offset(now, 0);
    let job = JobInput {
        slug: lead.slug.clone(),
        day: lead.day.clone(),
        today: s.today.clone(),
        add: lead.add,
        pending: None,
        already_logged: false,
        status_owed: false,
        playing_allowed: true,
        user: "player".into(),
        more: plans[1..].iter().map(|p| (p.day.clone(), p.add)).collect(),
    };
    let fake = Sim {
        site: std::sync::Mutex::new(s),
        db: Some(&database),
        plans: plans.clone(),
        persisted: std::sync::Mutex::new(None),
        persist_fails: false,
        on_persist: std::sync::Mutex::new(Some(Box::new(|conn: &Connection| {
            store::set_game(conn, "b", Some("hades"), true, 0).unwrap();
        }))),
    };
    let results = job::run(&fake, &job).await;
    let s = fake.site.into_inner().unwrap();
    store::apply_batch(&database.lock(), &plans, &results, now).unwrap();
    let by_day: HashMap<String, Outcome> = results.into_iter().collect();
    assert!(
        matches!(by_day["2026-07-02"], Outcome::Saved { .. }),
        "{by_day:?}"
    );
    assert_eq!(by_day["2026-07-01"], Outcome::Cancelled);
    assert_eq!(s.profile.len(), 1);
}

#[tokio::test]
async fn a_batch_decides_the_status_once_and_keeps_the_warning() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600), (JULY_1 + D + H, 600)], JULY_1);
    let mut profile = Profile::new();
    let results = send_batch(&database, &mut profile, now, true, |s| s.active.clear()).await;
    assert_eq!(
        results
            .iter()
            .filter(|(_, o)| matches!(o, Outcome::Saved { .. }))
            .count(),
        2
    );
    let conn = database.lock();
    let flagged = store::entries(&conn, "player")
        .unwrap()
        .iter()
        .filter(|e| e.status_not_set)
        .count();
    assert_eq!(flagged, 1);
    add_session(&conn, "a", JULY_1 + 2 * D + H, 600);
    refresh(&conn, now + H);
    let e = store::next_job(&conn, now + H, &HashSet::new(), true)
        .unwrap()
        .unwrap();
    assert!(
        store::prepare(&conn, e.id, now + H, true)
            .unwrap()
            .unwrap()
            .status_owed
    );
}

#[tokio::test]
async fn sent_time_is_never_offered_again_after_a_merge_and_an_edit_between_two_looks() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600)], JULY_1);
    let mut profile = Profile::new();
    send_batch(&database, &mut profile, now, true, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 10);
    let conn = database.lock();
    add_game(&conn, "b");
    store::set_game(&conn, "b", Some("hades"), false, 0).unwrap();
    conn.execute(
        "UPDATE play_sessions SET gameId='b',startedAt=startedAt+600000,endedAt=endedAt+600000,edited=1",
        [],
    )
    .unwrap();
    store::sight(&conn, utc_tz, now + H).unwrap();
    let list = store::past_sessions(&conn, "b", utc_tz, now + H).unwrap();
    assert_eq!(list[0].state, PastState::Sent, "{list:?}");
    assert_eq!(
        store::choose(&conn, "b", &[list[0].id], utc_tz, now + H).unwrap(),
        0
    );
}

#[test]
fn a_batch_stores_every_day_it_can() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600), (JULY_1 + D + H, 600)], JULY_1);
    let conn = database.lock();
    let row = store::next_job(&conn, now, &HashSet::new(), true)
        .unwrap()
        .unwrap();
    let plans =
        store::prepare_batch(&conn, &row, now, &HashSet::new(), true, "2026-07-11").unwrap();
    assert_eq!(plans.len(), 2);
    for p in &plans {
        store::begin_attempt(&conn, p, 0, 10, now).unwrap();
    }
    let saved = |before| Outcome::Saved {
        before,
        target: 10,
        first: false,
        status_not_set: false,
        playing_set: false,
        page: page_url("hades"),
    };
    let results = vec![
        (plans[0].day.clone(), saved(3)),
        (plans[1].day.clone(), saved(0)),
    ];
    assert!(store::apply_batch(&conn, &plans, &results, now).is_err());
    let second = store::entry(&conn, plans[1].entry_id).unwrap().unwrap();
    assert_eq!((second.sent, second.in_flight()), (10, false));
    assert!(store::entry(&conn, plans[0].entry_id)
        .unwrap()
        .unwrap()
        .in_flight());
}

#[test]
fn a_timeout_counts_only_the_days_that_were_tried() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600), (JULY_1 + D + H, 600)], JULY_1);
    let conn = database.lock();
    let row = store::next_job(&conn, now, &HashSet::new(), true)
        .unwrap()
        .unwrap();
    let plans =
        store::prepare_batch(&conn, &row, now, &HashSet::new(), true, "2026-07-11").unwrap();
    store::begin_attempt(&conn, &plans[1], 0, 10, now).unwrap();
    store::timed_out(&conn, &plans, now).unwrap();
    let lead = store::entry(&conn, plans[0].entry_id).unwrap().unwrap();
    let tried = store::entry(&conn, plans[1].entry_id).unwrap().unwrap();
    assert_eq!((lead.attempts, lead.state), (0, EntryState::Waiting));
    assert_eq!(tried.attempts, 1);
    assert!(tried.in_flight());
}

#[test]
fn the_calendar_limit_of_a_batch_uses_the_local_day() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600), (JULY_1 + D + H, 600)], JULY_1);
    let conn = database.lock();
    let row = store::next_job(&conn, now, &HashSet::new(), true)
        .unwrap()
        .unwrap();
    let plans =
        store::prepare_batch(&conn, &row, now, &HashSet::new(), true, "2028-08-01").unwrap();
    assert_eq!(plans.len(), 1);
}

#[tokio::test]
async fn a_session_held_back_by_the_pause_can_be_chosen_and_goes_while_paused() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600)], JULY_1);
    {
        let conn = database.lock();
        store::set_value(&conn, "auto", "0").unwrap();
        let list = past(&conn, now);
        assert_eq!(list[0].state, PastState::Available);
        store::choose(&conn, "a", &[list[0].id], utc_tz, now).unwrap();
        refresh(&conn, now);
        assert_eq!(past(&conn, now)[0].state, PastState::Waiting);
    }
    let mut profile = Profile::new();
    send_batch(&database, &mut profile, now, false, |_| {}).await;
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 10);
}

#[test]
fn a_chosen_day_under_a_minute_is_offered_again() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 30)], JULY_1);
    let conn = database.lock();
    assert_eq!(past(&conn, now)[0].state, PastState::Available);
    let id = past(&conn, now)[0].id;
    store::choose(&conn, "a", &[id], utc_tz, now).unwrap();
    refresh(&conn, now);
    assert_eq!(past(&conn, now)[0].state, PastState::Available);
}

#[test]
fn the_same_add_right_after_the_first_is_harmless() {
    let now = JULY_1 + 10 * D;
    let database = library("hades", &[(JULY_1 + H, 600)], JULY_1 + 2 * D);
    let conn = database.lock();
    let id = past(&conn, now)[0].id;
    assert_eq!(store::choose(&conn, "a", &[id], utc_tz, now).unwrap(), 1);
    refresh(&conn, now);
    let listed: HashMap<i64, store::PastSession> =
        past(&conn, now).into_iter().map(|s| (s.id, s)).collect();
    let taken = store::choose(&conn, "a", &[id], utc_tz, now).unwrap();
    assert_eq!(taken, 0);
    assert!(add_result(taken, &[id], &listed).is_ok());
    conn.execute("UPDATE backloggd_ledger SET credited=600", [])
        .unwrap();
    let listed: HashMap<i64, store::PastSession> =
        past(&conn, now).into_iter().map(|s| (s.id, s)).collect();
    assert!(add_result(0, &[id], &listed).is_err());
}

const M: i64 = 60_000;

#[test]
fn visits_are_spaced_and_limited_per_hour_and_day() {
    let now = JULY_1 + 10 * D;
    assert_eq!(next_visit(&[], now, 0, 0), (now, Wait::Gap));
    assert_eq!(next_visit(&[now - M], now, 0, 0), (now + 2 * M, Wait::Gap));
    assert_eq!(next_visit(&[now - M], now, 2, 0), (now + 11 * M, Wait::Gap));
    let hour: Vec<i64> = (0..6).map(|i| now - 50 * M + i * 10 * M).collect();
    assert_eq!(next_visit(&hour, now, 0, 0), (now + 10 * M, Wait::Hour));
    let day: Vec<i64> = (0..24).map(|i| now - 30 * M - i * H).collect();
    assert_eq!(next_visit(&day, now, 0, 0), (now + 30 * M, Wait::Day));
    assert_eq!(next_visit(&[], now, 0, now + H), (now + H, Wait::Pause));
    assert_eq!(next_visit(&[], now, 0, now - 1), (now, Wait::Gap));

    let evening = JULY_1 + 20 * H;
    let across: Vec<i64> = (0..24).map(|i| evening + i * 30 * M).collect();
    let morning = JULY_1 + D + 8 * H;
    assert_eq!(day_at_offset(morning, 0), "2026-07-02");
    assert_eq!(
        next_visit(&across, morning, 0, 0),
        (evening + D, Wait::Day),
        "a new calendar day does not reset the limit"
    );

    let future: Vec<i64> = (0..6).map(|i| now + 5 * H + i * M).collect();
    assert_eq!(
        next_visit(&future, now, 0, 0),
        (now + H, Wait::Hour),
        "visits after a clock moved back count as now"
    );
}

#[test]
fn pauses_after_a_stop_are_long_grow_and_honor_retry_after() {
    let limited = |ms| Stop::RateLimited { retry_after_ms: ms };
    assert_eq!(pause_ms(Stop::Check, 1), 6 * H);
    assert_eq!(pause_ms(Stop::Check, 2), 12 * H);
    assert_eq!(pause_ms(Stop::Refused, 1), 6 * H);
    assert_eq!(pause_ms(Stop::Page, 50), 7 * D);
    assert_eq!(pause_ms(limited(None), 1), 2 * H);
    assert_eq!(pause_ms(limited(None), 3), 8 * H);
    assert_eq!(pause_ms(limited(Some(M)), 1), 2 * H);
    assert_eq!(pause_ms(limited(Some(5 * H)), 1), 5 * H);
    assert_eq!(pause_ms(limited(Some(i64::MAX)), 1), 7 * D);
    for stop in [limited(None), Stop::Refused, Stop::Check, Stop::Page] {
        assert_eq!(
            Stop::parse(stop.as_str()).map(|s| s.as_str()),
            Some(stop.as_str())
        );
    }
}

#[test]
fn only_a_429_or_403_from_backloggd_itself_is_a_refusal() {
    let response = |kind: &str, url: &str, status: u16, headers: Value| {
        json!({ "type": kind, "response": { "url": url, "status": status, "headers": headers } })
            .to_string()
    };
    assert_eq!(
        refusal(&response(
            "Document",
            "https://backloggd.com/",
            429,
            json!({ "Retry-After": "120" })
        )),
        Some(Stop::RateLimited {
            retry_after_ms: Some(120_000)
        })
    );
    assert_eq!(
        refusal(&response(
            "XHR",
            "https://www.backloggd.com/log/",
            429,
            json!({ "retry-after": "Wed, 21 Oct 2026 07:28:00 GMT" })
        )),
        Some(Stop::RateLimited {
            retry_after_ms: None
        })
    );
    assert_eq!(
        refusal(&response(
            "Fetch",
            "https://backloggd.com/games/hades/",
            403,
            json!({})
        )),
        Some(Stop::Refused)
    );
    for (kind, url, status) in [
        ("Image", "https://backloggd.com/a.png", 429),
        ("Document", "https://cdn.example.com/", 403),
        ("Document", "https://backloggd.com.example.com/", 429),
        ("Document", "https://backloggd.com/", 500),
        ("Document", "https://backloggd.com/", 404),
    ] {
        assert_eq!(
            refusal(&response(kind, url, status, json!({}))),
            None,
            "{kind} {url} {status}"
        );
    }
    assert_eq!(refusal("not json"), None);
}

#[test]
fn limits_and_pauses_are_kept_in_the_library_and_survive_a_clock_moved_back() {
    let database = db();
    let conn = database.lock();
    let now = JULY_1 + 10 * D;
    for i in 0..6 {
        store::record_visit(&conn, now - 50 * M + i * 10 * M).unwrap();
    }
    assert_eq!(
        store::next_visit(&conn, now).unwrap(),
        (now + 10 * M, Wait::Hour)
    );
    let back = now - D;
    assert_eq!(
        store::next_visit(&conn, back).unwrap(),
        (back + H, Wait::Hour)
    );
    store::record_visit(&conn, back).unwrap();
    assert!(store::visits(&conn, now).unwrap().is_empty());
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM backloggd_visits WHERE at>?",
            [back],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "visits after a clock moved back are moved to now");

    let until = store::stop(&conn, Stop::Check, now).unwrap();
    assert_eq!(until, now + 6 * H);
    assert_eq!(
        store::pause(&conn, now).unwrap(),
        store::Pause {
            until,
            reason: Some(Stop::Check)
        }
    );
    assert_eq!(store::next_visit(&conn, now).unwrap(), (until, Wait::Pause));
    assert_eq!(
        store::stop(&conn, Stop::Page, now + 7 * H).unwrap(),
        now + 19 * H
    );
    store::clear_strikes(&conn).unwrap();
    assert_eq!(
        store::stop(&conn, Stop::Refused, now + 20 * H).unwrap(),
        now + 26 * H
    );
    assert_eq!(store::pause(&conn, now + 27 * H).unwrap().reason, None);
    let early = now - 30 * D;
    assert!(store::pause(&conn, early).unwrap().until <= early + MAX_PAUSE_MS);
    store::set_failures(&conn, 3).unwrap();
    assert_eq!(store::failures(&conn).unwrap(), 3);
}

#[test]
fn a_clock_moved_back_by_a_year_never_blocks_sending_for_good() {
    let database = db();
    let conn = database.lock();
    let ahead = JULY_1 + 365 * D;
    for i in 0..6 {
        store::record_visit(&conn, ahead + i * M).unwrap();
    }
    store::stop(&conn, Stop::Refused, ahead).unwrap();
    assert_eq!(
        store::next_visit(&conn, JULY_1).unwrap(),
        (JULY_1 + MAX_PAUSE_MS, Wait::Pause)
    );
    let later = JULY_1 + MAX_PAUSE_MS;
    assert_eq!(store::next_visit(&conn, later).unwrap().0, later);

    let database = db();
    let conn = database.lock();
    for i in 0..6 {
        store::record_visit(&conn, ahead + i * M).unwrap();
    }
    let (at, why) = store::next_visit(&conn, JULY_1).unwrap();
    assert_eq!((at, why), (JULY_1 + H, Wait::Hour));
    assert_eq!(
        store::next_visit(&conn, JULY_1 + 30 * M).unwrap().0,
        JULY_1 + H
    );
    assert_eq!(store::next_visit(&conn, at).unwrap().0, at);

    let database = db();
    let conn = database.lock();
    store::record_visit(&conn, ahead).unwrap();
    store::end_visit(&conn, ahead + M).unwrap();
    store::set_last_change(&conn, "hades", ahead + M).unwrap();
    let gap = job_gap_ms(0);
    let (at, _) = store::next_visit(&conn, JULY_1).unwrap();
    assert_eq!(
        at,
        JULY_1 + gap,
        "a visit that ended in the future ended now"
    );
    assert_eq!(
        store::next_visit(&conn, at).unwrap().0,
        at,
        "and the wait ends"
    );
    let until = store::change_wait(&conn, "hades", JULY_1).unwrap();
    assert_eq!(until, Some(JULY_1 + store::AFTER_CHANGE_MS));
    assert_eq!(
        store::change_wait(&conn, "hades", JULY_1 + store::AFTER_CHANGE_MS).unwrap(),
        None,
        "a change in the future doesn't hold the page for good"
    );
}

fn on_day(o: Outcome) -> Vec<(String, Outcome)> {
    vec![("2026-07-01".to_string(), o)]
}

fn saved_outcome() -> Outcome {
    Outcome::Saved {
        before: 0,
        target: 10,
        first: false,
        status_not_set: false,
        playing_set: false,
        page: page_url("hades"),
    }
}

#[test]
fn what_stops_all_work_and_what_only_fails_a_day() {
    let r = visit_result(&on_day(saved_outcome()), None);
    assert_eq!(
        (r.stop, r.failed, r.saved, r.need),
        (None, false, true, None)
    );
    let r = visit_result(&on_day(saved_outcome()), Some(Stop::Refused));
    assert_eq!((r.stop, r.failed), (Some(Stop::Refused), true));
    assert_eq!(
        visit_result(&on_day(Outcome::Needs(NeedReason::Page)), None).stop,
        Some(Stop::Check)
    );
    assert_eq!(
        visit_result(&on_day(Outcome::Stopped(Stop::Page)), None).stop,
        Some(Stop::Page)
    );
    for reason in [NeedReason::SignedOut, NeedReason::OtherAccount] {
        let r = visit_result(&on_day(Outcome::Needs(reason)), None);
        assert_eq!((r.stop, r.need, r.failed), (None, Some(reason), false));
    }
    let failed = Outcome::Failed {
        message: "x",
        step: "day",
        page: None,
    };
    let r = visit_result(&on_day(failed), None);
    assert_eq!((r.stop, r.failed), (None, true));
}

#[test]
fn stops_in_a_row_wait_longer_and_a_save_starts_over() {
    let database = db();
    let conn = database.lock();
    let now = JULY_1;
    let check = visit_result(&on_day(Outcome::Needs(NeedReason::Page)), None);
    record_verdict(&conn, &check, now).unwrap();
    let first = store::pause(&conn, now).unwrap().until;
    record_verdict(&conn, &check, first).unwrap();
    let second = store::pause(&conn, first).unwrap().until;
    assert_eq!((first - now, second - first), (6 * H, 12 * H));
    assert_eq!(store::failures(&conn).unwrap(), 2);
    store::record_visit(&conn, second).unwrap();
    assert_eq!(
        store::next_visit(&conn, second).unwrap(),
        (second + job_gap_ms(2), Wait::Gap)
    );
    record_verdict(&conn, &visit_result(&on_day(saved_outcome()), None), second).unwrap();
    assert_eq!(store::failures(&conn).unwrap(), 0);
    record_verdict(&conn, &check, second).unwrap();
    assert_eq!(store::pause(&conn, second).unwrap().until - second, 6 * H);
}

#[test]
fn the_card_says_until_when_work_waits() {
    let now = JULY_1;
    let none = store::Pause::default();
    let check = store::Pause {
        until: now + H,
        reason: Some(Stop::Check),
    };
    assert_eq!(wait_of(check, None, now), Some((now + H, "check")));
    assert_eq!(
        wait_of(none, Some((now + H, Wait::Hour)), now),
        Some((now + H, "hour"))
    );
    assert_eq!(
        wait_of(none, Some((now + D, Wait::Day)), now),
        Some((now + D, "day"))
    );
    assert_eq!(wait_of(none, Some((now + M, Wait::Gap)), now), None);
    let over = store::Pause {
        until: now - 1,
        reason: Some(Stop::Page),
    };
    assert_eq!(wait_of(over, None, now), None);
}

#[tokio::test]
async fn a_refusal_stops_the_visit_and_is_never_reported_as_sent() {
    let limited = Stop::RateLimited {
        retry_after_ms: None,
    };
    let mut s = site();
    s.refuse = Some((0, limited));
    let (outcome, s, persisted) = run(s, &input(10)).await;
    assert_eq!(outcome, Outcome::Stopped(limited));
    assert!(s.clicks.is_empty() && persisted.is_none() && s.profile.is_empty());
    assert_eq!(s.navigations, 1, "no other page is loaded");

    let (_, clean, _) = run(site(), &input(10)).await;
    assert!(clean.calls > 20);
    for after in 0..clean.calls {
        let mut s = site();
        s.refuse = Some((after, Stop::Refused));
        let (outcome, s, _) = run(s, &input(10)).await;
        assert!(
            !matches!(outcome, Outcome::Saved { .. }),
            "{after}: {outcome:?}"
        );
        if s.saved_clicked {
            assert!(
                matches!(outcome, Outcome::Unknown { .. }),
                "{after}: {outcome:?}"
            );
        } else {
            assert!(
                matches!(
                    outcome,
                    Outcome::Stopped(Stop::Refused) | Outcome::Unknown { .. }
                ),
                "{after}: {outcome:?}"
            );
        }
    }
}

#[tokio::test]
async fn several_sessions_and_days_of_one_game_go_in_one_visit_and_one_save() {
    let now = JULY_1 + 20 * D;
    let database = library(
        "hades",
        &[
            (JULY_1 + H, 600),
            (JULY_1 + 3 * H, 900),
            (JULY_1 + 5 * H, 300),
            (JULY_1 + D + H, 1200),
            (JULY_1 + 2 * D + H, 600),
        ],
        JULY_1,
    );
    assert_eq!(store::entries(&database.lock(), "player").unwrap().len(), 3);
    assert_eq!(
        store::queued_visits(&database.lock(), now, true).unwrap(),
        1
    );
    let mut profile = Profile::new();
    let results = send_batch(&database, &mut profile, now, true, |_| {}).await;
    let s = last_site();
    assert_eq!(results.len(), 3, "{results:?}");
    assert_eq!(s.navigations, 2, "the home page and the game's page");
    assert_eq!(s.clicks.iter().filter(|c| *c == "save").count(), 1);
    assert_eq!(minutes(&profile, "player", "hades", "2026-07-01"), 30);
    assert_eq!(profile.values().sum::<i64>(), 60);
    assert_eq!(
        store::queued_visits(&database.lock(), now, true).unwrap(),
        0
    );
}

#[test]
fn a_game_closed_a_moment_ago_waits_so_its_next_session_goes_with_it() {
    let end = JULY_1 + H + 600_000;
    let database = library("hades", &[(JULY_1 + H, 600)], JULY_1);
    let conn = database.lock();
    let none = HashSet::new();
    assert!(store::next_job(&conn, end + 10 * M, &none, true)
        .unwrap()
        .is_none());
    add_session(&conn, "a", end + 10 * M, 300);
    refresh(&conn, end + 16 * M);
    assert!(store::next_job(&conn, end + 16 * M, &none, true)
        .unwrap()
        .is_none());
    let row = store::next_job(&conn, end + 31 * M, &none, true)
        .unwrap()
        .unwrap();
    assert_eq!(row.pending, 15);
    assert_eq!(store::entries(&conn, "player").unwrap().len(), 1);
}

#[test]
fn adding_many_past_days_tells_roughly_how_long_it_takes() {
    let now = JULY_1;
    let ends = visit_ends(&[], now, 0, 0, 0, 10);
    assert_eq!(ends[0], now + VISIT_MS);
    assert_eq!(ends[1], now + 3 * M + VISIT_MS);
    assert!(ends[5] < now + H && ends[6] >= now + H, "{ends:?}");
    assert_eq!(visit_ends(&[], now, 0, 0, 3, 1), vec![ends[3]]);
    assert_eq!(
        visit_ends(&[], now, 0, now + 6 * H, 0, 1),
        vec![now + 6 * H + VISIT_MS]
    );
    let many = visit_ends(&[], now, 0, 0, 0, 50);
    assert!(many[49] > now + 2 * D);
    assert!(many.windows(2).all(|w| w[0] < w[1]));
}

#[tokio::test]
async fn waiting_work_survives_a_restart_and_goes_once_the_pause_is_over() {
    let now = JULY_1 + 2 * D;
    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    let check = visit_result(&on_day(Outcome::Needs(NeedReason::Page)), None);
    record_verdict(&database.lock(), &check, now).unwrap();
    {
        let conn = database.lock();
        let row = store::next_job(&conn, now + H, &HashSet::new(), true)
            .unwrap()
            .unwrap();
        assert_eq!((row.state, row.pending), (EntryState::Waiting, 30));
        assert_eq!(
            store::next_visit(&conn, now + H).unwrap(),
            (now + 6 * H, Wait::Pause)
        );
        assert_eq!(
            store::next_visit(&conn, now + 6 * H).unwrap().0,
            now + 6 * H
        );
    }
    let mut profile = Profile::new();
    send_batch(&database, &mut profile, now + 6 * H, true, |_| {}).await;
    assert_eq!(profile.values().sum::<i64>(), 30);
}

#[tokio::test]
async fn a_new_game_set_to_playing_on_backloggd_shows_playing_here_too() {
    let now = JULY_1 + 2 * D;
    let status = |database: &crate::db::Db, id: &str| {
        crate::backlog::status_of(&database.lock(), id).unwrap()
    };
    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    let mut profile = Profile::new();
    let results = send_batch(&database, &mut profile, now, true, |_| {}).await;
    assert!(
        matches!(
            results[0].1,
            Outcome::Saved {
                playing_set: true,
                ..
            }
        ),
        "{results:?}"
    );
    assert_eq!(status(&database, "a").as_deref(), Some("playing"));
    let plans = {
        let conn = database.lock();
        crate::backlog::set_status(&conn, "a", None).unwrap();
        let entry_id: i64 = conn
            .query_row("SELECT id FROM backloggd_entries LIMIT 1", [], |r| r.get(0))
            .unwrap();
        vec![store::JobPlan {
            entry_id,
            account: "player".into(),
            slug: "hades".into(),
            day: "2026-07-01".into(),
            add: 0,
            pending: None,
            already_logged: false,
            status_owed: false,
            playing_allowed: true,
            chosen_only: false,
            rows: Vec::new(),
        }]
    };
    assert_eq!(
        store::playing_set(&database.lock(), &plans).unwrap(),
        vec!["a".to_string()],
        "the games that changed are named, so the screens hear of it"
    );
    assert!(store::playing_set(&database.lock(), &plans)
        .unwrap()
        .is_empty());

    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    crate::backlog::set_status(&database.lock(), "a", Some("backlog")).unwrap();
    send_batch(&database, &mut Profile::new(), now, true, |_| {}).await;
    assert_eq!(status(&database, "a").as_deref(), Some("playing"));

    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    let done = crate::backlog::CompletionInput {
        outcome: "shelved".into(),
        ..Default::default()
    };
    crate::backlog::finish(&database.lock(), "a", &done).unwrap();
    let results = send_batch(&database, &mut Profile::new(), now, true, |_| {}).await;
    assert!(matches!(
        results[0].1,
        Outcome::Saved {
            playing_set: true,
            ..
        }
    ));
    assert_eq!(status(&database, "a").as_deref(), Some("shelved"));

    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    let results = send_batch(&database, &mut Profile::new(), now, true, |s| {
        s.known = true;
        s.active = vec!["played".into()];
    })
    .await;
    assert!(matches!(
        results[0].1,
        Outcome::Saved {
            playing_set: false,
            ..
        }
    ));
    assert_eq!(
        status(&database, "a"),
        None,
        "Backloggd's Played is left alone"
    );

    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    let results = send_batch(&database, &mut Profile::new(), now, true, |s| {
        s.playing_works = false;
    })
    .await;
    assert!(matches!(
        results[0].1,
        Outcome::Saved {
            playing_set: false,
            status_not_set: true,
            ..
        }
    ));
    assert_eq!(status(&database, "a"), None);
}

#[tokio::test]
async fn playing_follows_a_linked_game_and_a_removed_game_is_left_out() {
    let now = JULY_1 + 2 * D;
    let database = library("hades", &[(JULY_1 + H, 1800)], JULY_1);
    let entry = only_entry(&database.lock()).id;
    {
        let conn = database.lock();
        add_game(&conn, "k");
        conn.execute(
            "INSERT INTO game_links(memberId,gameId,linkedAt,snapshot) VALUES('a','k',0,'{}')",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM games WHERE id='a'", []).unwrap();
        conn.execute(
            "UPDATE backloggd_ledger SET entryId=? WHERE gameId='a'",
            [entry],
        )
        .unwrap();
        assert_eq!(store::entry_games(&conn, entry).unwrap(), ["k"]);
        let saved = Outcome::Saved {
            before: 0,
            target: 10,
            first: false,
            status_not_set: false,
            playing_set: true,
            page: page_url("hades"),
        };
        conn.execute(
            "UPDATE backloggd_entries SET beforeMinutes=0,targetMinutes=10,state='sending' WHERE id=?",
            [entry],
        )
        .unwrap();
        store::apply_outcome(&conn, entry, &saved, now).unwrap();
        assert_eq!(
            crate::backlog::status_of(&conn, "k").unwrap().as_deref(),
            Some("playing")
        );
        conn.execute("DELETE FROM game_links", []).unwrap();
        conn.execute("DELETE FROM games WHERE id='k'", []).unwrap();
        assert!(store::entry_games(&conn, entry).unwrap().is_empty());
    }
}

#[path = "fill.tests.rs"]
mod fill_tests;

#[path = "sends.tests.rs"]
mod sends_tests;
