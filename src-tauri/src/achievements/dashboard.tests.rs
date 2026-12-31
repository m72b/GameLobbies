use super::*;
use crate::accounts::http::tests::{ok, store_server, store_server_any};
use crate::achievements::retro_sync::tests::{
    game_body, game_path, overview_server, put, Fx, MIN, T0,
};
use crate::achievements::{store_definitions, store_progress, Definition, Mode, Unlock};
use crate::types::{Game, GameRoute};

const DAY: i64 = 24 * 60 * MIN;

fn flags(enabled: bool) -> RetroFlags {
    RetroFlags {
        key_set: true,
        user_set: true,
        enabled,
    }
}

fn dash(fx: &Fx, f: RetroFlags) -> AchievementsDashboard {
    build(&fx.db.lock(), &fx.state, (true, true), f, fx.now()).unwrap()
}

fn find<'a>(d: &'a AchievementsDashboard, provider: Provider, id: &str) -> &'a DashboardGame {
    d.games
        .iter()
        .find(|g| g.provider == provider && g.external_id == id)
        .unwrap_or_else(|| panic!("{id}"))
}

fn steam_game(conn: &Connection) {
    put(
        conn,
        &Game {
            id: "steam:570".into(),
            title: "Dota".into(),
            store: "Steam".into(),
            cover: Some("https://cdn.akamai.steamstatic.com/c.jpg".into()),
            routes: vec![GameRoute {
                source_id: "steam".into(),
                store: "Steam".into(),
                app_id: Some("570".into()),
                launch_target: "steam://run/570".into(),
                installed: Some(true),
                ..Default::default()
            }],
            ..Default::default()
        },
    );
}

fn defs(n: usize) -> Vec<Definition> {
    (1..=n)
        .map(|i| Definition {
            id: format!("A{i}"),
            name: format!("Steam {i}"),
            description: None,
            hidden: false,
            icon: None,
            icon_locked: None,
        })
        .collect()
}

#[test]
fn never_loaded_progress_is_unknown_and_never_shown_as_zero() {
    let fx = Fx::new();
    {
        let conn = fx.db.lock();
        steam_game(&conn);
        store_definitions(&conn, Provider::Steam, "570", &defs(2), T0).unwrap();
    }
    let d = dash(&fx, flags(true));
    let steam = find(&d, Provider::Steam, "570");
    assert_eq!(
        (steam.state, steam.unlocked, steam.total),
        (GameState::Unknown, 0, 2)
    );
    assert_eq!(steam.game_id.as_deref(), Some("steam:570"));
    assert_eq!(
        steam.cover.as_deref(),
        Some("https://cdn.akamai.steamstatic.com/c.jpg")
    );
    let retro = find(&d, Provider::RetroAchievements, "1");
    assert_eq!(
        retro.state,
        GameState::Unknown,
        "matched, nothing loaded yet"
    );
    assert_eq!(retro.hardcore, None);
    assert_eq!(retro.game_id.as_deref(), Some("rom:sonic"));
    assert_eq!(d.games.len(), 2, "an unmatched ROM is not listed");
    {
        let conn = fx.db.lock();
        store_progress(
            &conn,
            &fx.state,
            fx.state.generation(),
            Provider::Steam,
            "570",
            (Origin::Account, &[]),
            T0,
        )
        .unwrap();
    }
    let d = dash(&fx, flags(true));
    assert_eq!(
        find(&d, Provider::Steam, "570").state,
        GameState::NotStarted
    );
    let json = serde_json::to_value(&d).unwrap();
    assert!(json["games"][0]["state"].as_str().is_some());
    for key in [
        "provider",
        "externalId",
        "gameId",
        "title",
        "consoleName",
        "icon",
        "cover",
        "unlocked",
        "hardcore",
        "total",
        "percent",
        "points",
        "lastUnlockAt",
        "state",
        "url",
    ] {
        assert!(json["games"][0].get(key).is_some(), "{key}");
    }
}

#[tokio::test]
async fn cached_progress_and_the_overview_are_joined_with_the_library() {
    let fx = Fx::new();
    let (game, _) = store_server(vec![(
        game_path(1),
        ok(&game_body(1, &[(101, true, true), (102, true, false)]), ""),
    )])
    .await;
    fx.refresh(&game, 1, Mode::Auto).await;
    let d = dash(&fx, flags(true));
    let sonic = find(&d, Provider::RetroAchievements, "1");
    assert_eq!(
        (
            sonic.state,
            sonic.unlocked,
            sonic.hardcore,
            sonic.total,
            sonic.percent
        ),
        (GameState::InProgress, 2, Some(1), 3, 66)
    );
    assert_eq!(
        sonic.points,
        Some(GamePoints {
            earned: 15,
            total: 40
        })
    );
    assert_eq!(sonic.console_name.as_deref(), Some("Mega Drive"));
    assert_eq!(
        sonic.url.as_deref(),
        Some("https://retroachievements.org/game/1")
    );
    assert_eq!(
        sonic.icon.as_deref(),
        Some("https://media.retroachievements.org/Images/067895.png")
    );
    fx.advance(MIN);
    let (base, _) = overview_server().await;
    assert!(fx.overview(&base, Mode::Auto).await);
    let d = dash(&fx, flags(true));
    let sonic = find(&d, Provider::RetroAchievements, "1");
    assert_eq!(
        (sonic.state, sonic.unlocked, sonic.hardcore),
        (GameState::Completed, 3, Some(1)),
        "the newer overview wins"
    );
    assert_eq!(sonic.game_id.as_deref(), Some("rom:sonic"));
    let elsewhere = find(&d, Provider::RetroAchievements, "7");
    assert_eq!(
        (
            elsewhere.state,
            elsewhere.unlocked,
            elsewhere.total,
            elsewhere.game_id.as_deref()
        ),
        (GameState::InProgress, 2, 10, None)
    );
    assert_eq!(d.games.iter().filter(|g| g.external_id == "1").count(), 1);
    let ids: Vec<(&str, bool)> = d
        .recent
        .iter()
        .map(|u| (u.id.as_str(), u.hardcore))
        .collect();
    assert_eq!(
        ids,
        [("101", true), ("102", false), ("103", false)],
        "cache and recent list merged, newest first"
    );
    assert!(d
        .recent
        .iter()
        .all(|u| u.provider == Provider::RetroAchievements));
    let r103 = d.recent.iter().find(|u| u.id == "103").unwrap();
    assert_eq!(
        (
            r103.game_id.as_deref(),
            r103.game_title.as_str(),
            r103.points
        ),
        (Some("rom:sonic"), "Sonic", Some(25))
    );
    let retro = &d.providers[1];
    assert_eq!(
        (retro.provider, retro.ready, retro.updated_at),
        (Provider::RetroAchievements, true, Some(fx.now()))
    );
}

#[test]
fn recent_unlocks_are_deduplicated_and_old_ones_left_out() {
    let fx = Fx::new();
    {
        let conn = fx.db.lock();
        steam_game(&conn);
        store_definitions(&conn, Provider::Steam, "570", &defs(3), T0).unwrap();
        let unlocks = [
            Unlock {
                id: "A1".into(),
                at: Some(T0 - DAY),
            },
            Unlock {
                id: "A2".into(),
                at: Some(T0 - 40 * DAY),
            },
            Unlock {
                id: "A3".into(),
                at: None,
            },
        ];
        store_progress(
            &conn,
            &fx.state,
            fx.state.generation(),
            Provider::Steam,
            "570",
            (Origin::Account, &unlocks),
            T0,
        )
        .unwrap();
    }
    let d = dash(&fx, flags(true));
    let ids: Vec<&str> = d.recent.iter().map(|u| u.id.as_str()).collect();
    assert_eq!(ids, ["A1"]);
    let steam = find(&d, Provider::Steam, "570");
    assert_eq!(
        (steam.state, steam.unlocked, steam.last_unlock_at),
        (GameState::Completed, 3, Some(T0 - DAY))
    );
    assert_eq!(d.providers[0].updated_at, Some(T0));
    {
        let conn = fx.db.lock();
        store_progress(
            &conn,
            &fx.state,
            fx.state.generation(),
            Provider::Steam,
            "570",
            (
                Origin::OtherAccount,
                &[Unlock {
                    id: "A1".into(),
                    at: Some(T0),
                }],
            ),
            T0,
        )
        .unwrap();
    }
    let d = dash(&fx, flags(true));
    assert!(
        d.recent.is_empty(),
        "another account's unlocks are not recent unlocks"
    );
    let steam = find(&d, Provider::Steam, "570");
    assert!(steam.other_account);
    assert_eq!(steam.unlocked, 1, "its numbers stay");
    assert!(!find(&d, Provider::RetroAchievements, "1").other_account);
    let json = serde_json::to_value(&d).unwrap();
    assert_eq!(json["refreshing"], false);
    assert!(json["games"][0].get("otherAccount").is_some());
}

#[tokio::test]
async fn one_provider_failing_disabled_or_unset_keeps_the_rest() {
    let fx = Fx::new();
    {
        let conn = fx.db.lock();
        steam_game(&conn);
        store_definitions(&conn, Provider::Steam, "570", &defs(1), T0).unwrap();
    }
    let (down, _) =
        store_server_any("HTTP/1.1 503 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into())
            .await;
    assert!(!fx.overview(&down, Mode::Manual).await);
    let d = dash(&fx, flags(true));
    assert_eq!(
        d.providers[1].problem.as_ref().map(|p| p.kind),
        Some(ProblemKind::Unavailable)
    );
    assert!(d.providers[1]
        .problem
        .as_ref()
        .unwrap()
        .message
        .contains("RetroAchievements"));
    assert_eq!(d.providers[0].problem, None);
    assert!(d.games.iter().any(|g| g.provider == Provider::Steam));
    let off = dash(&fx, flags(false));
    assert_eq!(
        off.providers[1].problem.as_ref().map(|p| p.kind),
        Some(ProblemKind::Disabled)
    );
    assert!(!off.providers[1].ready);
    assert!(
        off.games
            .iter()
            .any(|g| g.provider == Provider::RetroAchievements),
        "cached data stays"
    );
    let unset = build(
        &fx.db.lock(),
        &fx.state,
        (false, false),
        RetroFlags {
            key_set: false,
            user_set: true,
            enabled: true,
        },
        fx.now(),
    )
    .unwrap();
    assert_eq!(
        unset.providers[0].problem.as_ref().map(|p| p.kind),
        Some(ProblemKind::MissingKey)
    );
    assert_eq!(
        unset.providers[1].problem.as_ref().map(|p| p.kind),
        Some(ProblemKind::MissingKey)
    );
    let json = serde_json::to_value(&unset).unwrap();
    assert_eq!(json["providers"][0]["provider"], "steam");
    assert!(json["providers"][1]["updatedAt"].is_null());
}

#[tokio::test]
async fn building_the_dashboard_never_asks_anything() {
    let fx = Fx::new();
    let (base, seen) = overview_server().await;
    let _ = dash(&fx, flags(true));
    assert!(seen.lock().unwrap().is_empty());
    fx.overview(&base, Mode::Auto).await;
    fx.advance(10 * MIN);
    assert!(
        !fx.overview(&base, Mode::Auto).await,
        "an opened dashboard reuses a fresh overview"
    );
    assert_eq!(seen.lock().unwrap().len(), 2);
    let source = include_str!("../lib.rs");
    let setup = &source[source.find(".setup(").unwrap()..source.find(".invoke_handler(").unwrap()];
    assert!(
        !setup.contains("retro") && !setup.contains("achievements::"),
        "nothing at startup"
    );
}
