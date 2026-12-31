use super::*;
use crate::db::Db;

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

fn candidate(id: &str, hardcore: bool, at: Option<i64>) -> Candidate {
    Candidate {
        id: id.into(),
        name: format!("Achievement {id}"),
        icon: None,
        points: Some(5),
        hardcore,
        at,
    }
}

fn run(db: &Db, list: Vec<Candidate>) -> Vec<UnlockNotice> {
    announce(
        &db.lock(),
        Provider::RetroAchievements,
        "acct",
        "1",
        Some("rom:a"),
        "Sonic",
        list,
        NOW,
    )
    .unwrap()
}

#[test]
fn each_unlock_is_announced_once_ever() {
    let db = Db::memory().unwrap();
    let first = run(&db, vec![candidate("1", false, Some(NOW - HOUR))]);
    assert_eq!(first.len(), 1);
    let n = &first[0];
    assert_eq!(
        (n.game_id.as_deref(), n.game_title.as_str(), n.name.as_str()),
        (Some("rom:a"), "Sonic", "Achievement 1")
    );
    assert_eq!(
        (n.points, n.hardcore, n.unlocked_at),
        (Some(5), false, Some(NOW - HOUR))
    );
    assert!(run(&db, vec![candidate("1", false, Some(NOW - HOUR))]).is_empty());
    let hard = run(&db, vec![candidate("1", true, Some(NOW))]);
    assert_eq!(hard.len(), 1, "a later hardcore unlock is announced once");
    assert!(run(&db, vec![candidate("1", true, Some(NOW))]).is_empty());
    let twice = run(
        &db,
        vec![candidate("2", false, None), candidate("2", false, None)],
    );
    assert_eq!(twice.len(), 1);
    let other_account = announce(
        &db.lock(),
        Provider::RetroAchievements,
        "other",
        "1",
        None,
        "Sonic",
        vec![candidate("1", false, None)],
        NOW,
    )
    .unwrap();
    assert_eq!(other_account.len(), 1);
    let steam = announce(
        &db.lock(),
        Provider::Steam,
        "acct",
        "1",
        None,
        "Sonic",
        vec![candidate("1", false, None)],
        NOW,
    )
    .unwrap();
    assert_eq!(steam.len(), 1, "providers are separate");
}

#[test]
fn at_most_ten_per_refresh_only_recent_ones_and_none_when_turned_off() {
    let db = Db::memory().unwrap();
    let many: Vec<Candidate> = (0..15)
        .map(|i| candidate(&i.to_string(), false, Some(NOW)))
        .collect();
    assert_eq!(run(&db, many.clone()).len(), MAX_PER_REFRESH);
    assert!(run(&db, many).is_empty(), "the rest count as announced");
    let old = run(
        &db,
        vec![
            candidate("old", false, Some(NOW - 25 * HOUR)),
            candidate("new", false, Some(NOW - 23 * HOUR)),
        ],
    );
    let ids: Vec<&str> = old.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["new"]);
    crate::db::put_settings(
        &db.lock(),
        serde_json::json!({"achievementNotifications": false})
            .as_object()
            .unwrap()
            .clone(),
    )
    .unwrap();
    assert!(run(&db, vec![candidate("off", false, None)]).is_empty());
    crate::db::put_settings(
        &db.lock(),
        serde_json::json!({"achievementNotifications": true})
            .as_object()
            .unwrap()
            .clone(),
    )
    .unwrap();
    assert!(
        run(&db, vec![candidate("off", false, None)]).is_empty(),
        "announced while off"
    );
}

fn unlock(id: &str) -> Unlock {
    Unlock {
        id: id.into(),
        at: Some(NOW),
    }
}

fn defs() -> Vec<Definition> {
    ["A", "B", "C"]
        .iter()
        .map(|id| Definition {
            id: id.to_string(),
            name: format!("Name {id}"),
            description: None,
            hidden: false,
            icon: Some(format!("https://cdn.akamai.steamstatic.com/{id}.jpg")),
            icon_locked: None,
        })
        .collect()
}

#[test]
fn steam_candidates_come_only_from_the_same_account_after_a_first_load() {
    let prev = vec![unlock("A")];
    let next = vec![unlock("A"), unlock("B"), unlock("ZZ")];
    let found = steam_candidates(
        Some(&prev),
        Some(Origin::Account),
        Origin::Account,
        &next,
        &defs(),
    );
    let ids: Vec<&str> = found.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["B"], "unknown ids are ignored");
    assert_eq!(found[0].name, "Name B");
    assert_eq!(found[0].points, None);
    let local = steam_candidates(
        Some(&prev),
        Some(Origin::Account),
        Origin::ThisPc,
        &next,
        &defs(),
    );
    assert_eq!(
        local.len(),
        1,
        "the Steam client's file of the same account counts"
    );
    assert!(
        steam_candidates(None, None, Origin::Account, &next, &defs()).is_empty(),
        "first load"
    );
    assert!(steam_candidates(
        Some(&prev),
        Some(Origin::Account),
        Origin::OtherAccount,
        &next,
        &defs()
    )
    .is_empty());
    assert!(steam_candidates(
        Some(&prev),
        Some(Origin::OtherAccount),
        Origin::Account,
        &next,
        &defs()
    )
    .is_empty());
    let empty: Vec<Unlock> = Vec::new();
    assert_eq!(
        steam_candidates(
            Some(&empty),
            Some(Origin::Account),
            Origin::Account,
            &next,
            &defs()
        )
        .len(),
        2
    );
}

#[test]
fn notices_have_the_documented_shape() {
    let db = Db::memory().unwrap();
    let n = run(&db, vec![candidate("1", true, None)]);
    let json = serde_json::to_value(&n[0]).unwrap();
    assert_eq!(json["provider"], "retroachievements");
    for key in [
        "gameId",
        "gameTitle",
        "id",
        "name",
        "icon",
        "points",
        "hardcore",
        "unlockedAt",
    ] {
        assert!(json.get(key).is_some(), "{key}");
    }
}

#[test]
fn the_notification_setting_defaults_on_and_is_validated() {
    assert!(crate::types::Settings::default().achievement_notifications);
    let mut old = serde_json::to_value(crate::types::Settings::default()).unwrap();
    old.as_object_mut()
        .unwrap()
        .remove("achievementNotifications");
    let parsed: crate::types::Settings = serde_json::from_value(old).unwrap();
    assert!(parsed.achievement_notifications);
    let json = serde_json::to_value(crate::types::Settings::default()).unwrap();
    assert_eq!(json["achievementNotifications"], true);
    assert!(crate::validation::settings_patch(
        &serde_json::json!({"achievementNotifications": false})
    )
    .is_ok());
    assert!(crate::validation::settings_patch(
        &serde_json::json!({"achievementNotifications": "no"})
    )
    .is_err());
}
