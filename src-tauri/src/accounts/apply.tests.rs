use super::*;

fn owned(id: &str, title: &str, minutes: Option<i64>) -> OwnedGame {
    OwnedGame {
        store_id: id.into(),
        title: title.into(),
        launch: Some(format!("goggalaxy://openGameView/{id}")),
        playtime_seconds: minutes.map(|m| m * 60),
        last_played_ms: minutes.map(|_| 1_700_000_000_000),
    }
}

fn outcome(games: Vec<OwnedGame>, complete: bool) -> Result<FetchOutcome, FetchError> {
    let ids: HashSet<String> = games.iter().map(|g| g.store_id.clone()).collect();
    Ok(FetchOutcome {
        owned_ids: ids.clone(),
        games,
        complete,
        playtime_checked: if complete { ids } else { HashSet::new() },
    })
}

fn galaxy_game(id: &str, title: &str) -> Game {
    crate::importers::single_route_game(
        format!("gog:{id}"),
        title.into(),
        "GOG",
        None,
        GameRoute {
            source_id: "gog-galaxy".into(),
            store: "GOG".into(),
            app_id: Some(id.into()),
            launch_target: format!("goggalaxy://openGameView/{id}"),
            owned: Some(true),
            installed: Some(true),
            ..Default::default()
        },
    )
}

#[test]
fn account_games_never_touch_what_the_library_already_has() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    db::upsert_imported_games(
        &mut conn,
        &[galaxy_game("1", "Witcher"), galaxy_game("50", "Gwent")],
    )
    .unwrap();
    conn.execute(
        "UPDATE games SET title='My Witcher',favorite=1 WHERE id='gog:1'",
        [],
    )
    .unwrap();
    let before = db::get_game(&conn, "gog:1").unwrap().unwrap();
    let status = apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(
            vec![
                owned("1", "The Witcher", Some(90)),
                owned("2", "Gwent", None),
                owned("3", "Cyberpunk", Some(5)),
            ],
            true,
        ),
        1000,
        None,
    )
    .unwrap();
    assert!(status.ok, "{}", status.message);
    assert_eq!(status.message, "3 owned games on GOG · 1 added");
    assert_eq!(db::get_game(&conn, "gog:1").unwrap().unwrap(), before);
    assert!(
        db::get_game(&conn, "gog:2").unwrap().is_none(),
        "same title, same store: skipped"
    );
    let new = db::get_game(&conn, "gog:3").unwrap().unwrap();
    assert_eq!(new.store, "GOG");
    let route = &new.routes[0];
    assert_eq!(
        (
            route.source_id.as_str(),
            route.owned,
            route.installed,
            route.launch_target.as_str()
        ),
        (
            "gog-account",
            Some(true),
            Some(false),
            "goggalaxy://openGameView/3"
        )
    );
    assert_eq!(
        new.playtime_seconds,
        Some(0),
        "tracked playtime is never written"
    );
    let times = crate::stats::store_times(&conn).unwrap();
    assert_eq!(times["gog:1"].seconds, 5400);
    assert_eq!(times["gog:3"].source, "gog");
    let account = crate::accounts::load_account(&conn, AccountStore::Gog).unwrap();
    assert_eq!(account.sync.unwrap().ids, ["3"]);
}

#[test]
fn incomplete_lists_remove_nothing_and_gone_games_go_behind_the_guard() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let many: Vec<OwnedGame> = (1..=30)
        .map(|i| owned(&i.to_string(), &format!("Game {i}"), None))
        .collect();
    apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(many.clone(), true),
        1000,
        None,
    )
    .unwrap();
    assert_eq!(db::game_count(&conn).unwrap(), 30);
    conn.execute("UPDATE games SET favorite=1 WHERE id='gog:2'", [])
        .unwrap();
    apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(many[..1].to_vec(), false),
        2000,
        None,
    )
    .unwrap();
    assert_eq!(db::game_count(&conn).unwrap(), 30);
    let status = apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(many[..1].to_vec(), true),
        3000,
        None,
    )
    .unwrap();
    assert!(
        status.message.contains("nothing was removed"),
        "{}",
        status.message
    );
    assert_eq!(db::game_count(&conn).unwrap(), 30);
    apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(many[..1].to_vec(), true),
        3000 + PENDING_MIN_AGE_MS,
        None,
    )
    .unwrap();
    assert_eq!(db::game_count(&conn).unwrap(), 2);
    assert!(db::get_game(&conn, "gog:2").unwrap().unwrap().favorite);
    apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(vec![owned("99", "Newer", None)], true),
        4000 + PENDING_MIN_AGE_MS,
        None,
    )
    .unwrap();
    assert!(db::get_game(&conn, "gog:1").unwrap().is_none());
}

#[test]
fn gog_playtime_is_merged_part_by_part_and_pruned_when_complete() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let games = vec![
        owned("1", "A", Some(10)),
        owned("2", "B", Some(20)),
        owned("3", "C", None),
    ];
    let mut first = outcome(games.clone(), true).unwrap();
    first.playtime_checked = ["1".to_string(), "3".to_string()].into();
    apply_account(&mut conn, AccountStore::Gog, &Ok(first), 1000, None).unwrap();
    let ages = crate::stats::store_playtime_ages(&conn, "gog").unwrap();
    assert_eq!(
        ages.len(),
        2,
        "checked games only, a zero is kept as checked"
    );
    let mut second = outcome(games.clone(), true).unwrap();
    second.playtime_checked = ["2".to_string()].into();
    apply_account(&mut conn, AccountStore::Gog, &Ok(second), 2000, None).unwrap();
    let ages = crate::stats::store_playtime_ages(&conn, "gog").unwrap();
    assert_eq!((ages["1"], ages["2"], ages["3"]), (1000, 2000, 1000));
    let times = crate::stats::store_times(&conn).unwrap();
    assert_eq!(
        (times["gog:1"].seconds, times["gog:2"].seconds),
        (600, 1200)
    );
    assert!(!times.contains_key("gog:3"), "zero is never shown");
    let mut third = outcome(vec![owned("1", "A", Some(10)), owned("3", "C", None)], true).unwrap();
    third.playtime_checked = Default::default();
    apply_account(&mut conn, AccountStore::Gog, &Ok(third), 3000, None).unwrap();
    assert!(!crate::stats::store_playtime_ages(&conn, "gog")
        .unwrap()
        .contains_key("2"));
}

#[test]
fn an_empty_list_after_a_full_one_removes_nothing() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let many: Vec<OwnedGame> = (1..=30)
        .map(|i| owned(&i.to_string(), &format!("Game {i}"), None))
        .collect();
    apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &outcome(many, true),
        1000,
        None,
    )
    .unwrap();
    for at in [
        2000,
        2000 + PENDING_MIN_AGE_MS,
        3000 + 2 * PENDING_MIN_AGE_MS,
    ] {
        let status = apply_account(
            &mut conn,
            AccountStore::Battlenet,
            &outcome(Vec::new(), true),
            at,
            None,
        )
        .unwrap();
        assert!(!status.ok);
        assert!(
            status.message.contains("returned no games"),
            "{}",
            status.message
        );
    }
    assert_eq!(db::game_count(&conn).unwrap(), 30);
    let status = apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(Vec::new(), true),
        1000,
        None,
    )
    .unwrap();
    assert!(status.ok);
}

#[test]
fn failures_keep_the_library_and_schedule_the_retry() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &outcome(vec![owned("WoW", "World of Warcraft", None)], true),
        1000,
        None,
    )
    .unwrap();
    let sync = |conn: &Connection| {
        crate::accounts::load_account(conn, AccountStore::Battlenet)
            .unwrap()
            .sync
            .unwrap()
    };
    assert_eq!(sync(&conn).next_at, 1000 + REFRESH_AFTER_MS);
    assert!(!is_due(&sync(&conn), 1000 + REFRESH_AFTER_MS - 1));
    assert!(is_due(&sync(&conn), 1000 + REFRESH_AFTER_MS));
    let status = apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &Err(FetchError::RateLimited),
        2000,
        Some(120),
    )
    .unwrap();
    assert!(!status.ok);
    assert_eq!(sync(&conn).next_at, 2000 + 120_000);
    apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &Err(FetchError::RateLimited),
        3000,
        Some(999_999),
    )
    .unwrap();
    assert_eq!(sync(&conn).next_at, 3000 + MAX_BACKOFF_MS);
    apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &Err(FetchError::Status(500)),
        4000,
        None,
    )
    .unwrap();
    assert_eq!(sync(&conn).next_at, 4000 + RETRY_AFTER_MS);
    let status = apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &Err(FetchError::Rejected),
        5000,
        None,
    )
    .unwrap();
    assert!(status.needs_sign_in && status.message.contains("Sign in again"));
    assert!(!is_due(&sync(&conn), i64::MAX / 2));
    assert_eq!(db::game_count(&conn).unwrap(), 1);
    assert_eq!(sync(&conn).ids, ["WoW"]);
}

#[test]
fn sign_out_removes_the_session_games_playtime_and_state() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let session = crate::accounts::session::Session::cookies(&Default::default(), "ua", None, 1);
    crate::accounts::session::save(&conn, AccountStore::Gog, &session).unwrap();
    apply_account(
        &mut conn,
        AccountStore::Gog,
        &outcome(
            vec![owned("7", "Kept", Some(10)), owned("8", "Gone", Some(5))],
            true,
        ),
        1000,
        None,
    )
    .unwrap();
    conn.execute("UPDATE games SET favorite=1 WHERE id='gog:7'", [])
        .unwrap();
    apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &outcome(vec![owned("cool_game", "Cool", None)], true),
        1000,
        None,
    )
    .unwrap();
    assert_eq!(sign_out(&mut conn, AccountStore::Gog).unwrap(), 1);
    assert!(db::get_game(&conn, "gog:8").unwrap().is_none());
    let kept = db::get_game(&conn, "gog:7").unwrap().unwrap();
    assert_eq!(kept.routes[0].owned, None);
    assert!(!crate::accounts::session::exists(&conn, AccountStore::Gog).unwrap());
    assert_eq!(
        crate::accounts::load_account(&conn, AccountStore::Gog).unwrap(),
        Default::default()
    );
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM store_playtime WHERE source='gog'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
    assert!(db::get_game(&conn, "battlenet:cool_game")
        .unwrap()
        .is_some());
    crate::accounts::session::save(&conn, AccountStore::Battlenet, &session).unwrap();
    assert_eq!(undo_account(&mut conn, AccountStore::Battlenet).unwrap(), 1);
    assert!(crate::accounts::session::exists(&conn, AccountStore::Battlenet).unwrap());
}

#[test]
fn owned_only_entries_are_listed_but_never_launch() {
    let database = db::Db::memory().unwrap();
    let mut conn = database.lock();
    let game = OwnedGame {
        store_id: "cool_game".into(),
        title: "Cool Game".into(),
        launch: None,
        playtime_seconds: None,
        last_played_ms: None,
    };
    apply_account(
        &mut conn,
        AccountStore::Battlenet,
        &outcome(vec![game], true),
        1000,
        None,
    )
    .unwrap();
    let entry = db::get_game(&conn, "battlenet:cool_game").unwrap().unwrap();
    assert_eq!(entry.store, "Battle.net");
    assert_eq!(
        entry.routes[0].launch_target,
        "owned-only:battlenet:cool_game"
    );
    assert!(crate::launch::is_owned_only(&entry.routes[0].launch_target));
    let value = serde_json::to_value(&entry).unwrap();
    assert!(crate::validation::game(&value).is_ok());
}

fn ids(range: std::ops::RangeInclusive<usize>) -> HashSet<String> {
    range.map(|i| i.to_string()).collect()
}

#[test]
fn small_or_partial_removals_apply_at_once() {
    let plan = plan_removal(&ids(1..=10), &ids(1..=9), &HashSet::new(), 0, 5);
    assert_eq!(plan.to_drop.len(), 9);
    let plan = plan_removal(&ids(1..=100), &ids(1..=40), &HashSet::new(), 0, 5);
    assert_eq!(
        (plan.to_drop.len(), plan.held.len(), plan.pending_since),
        (40, 0, 0)
    );
}

#[test]
fn a_mass_removal_waits_for_an_agreeing_fetch_six_hours_later() {
    let previous = ids(1..=100);
    let gone = ids(2..=100);
    let first = plan_removal(&previous, &gone, &HashSet::new(), 0, 1000);
    assert!(first.to_drop.is_empty());
    assert_eq!((first.held.len(), first.pending_since), (99, 1000));
    let early = plan_removal(
        &previous,
        &gone,
        &first.held,
        1000,
        1000 + PENDING_MIN_AGE_MS - 1,
    );
    assert!(early.to_drop.is_empty());
    assert_eq!(early.pending_since, 1000);
    let later = plan_removal(
        &previous,
        &gone,
        &first.held,
        1000,
        1000 + PENDING_MIN_AGE_MS,
    );
    assert_eq!(
        (later.to_drop.len(), later.held.len(), later.pending_since),
        (99, 0, 0)
    );
    let other = plan_removal(&previous, &ids(50..=100), &first.held, 1000, 9_000_000_000);
    assert!(other.to_drop.is_empty());
    assert_eq!(other.pending_since, 9_000_000_000);
}
