use super::*;
use crate::db;

const FAKE_KEY: &str = "0123456789abcdef0123456789abcdef";
const FAKE_ID: &str = "tw1tchc1ientid0123456789abcdef";
const FAKE_SECRET: &str = "tw1tchc1ientsecret9876543210zyx";
const FAKE_BLOB: &[u8] = b"DPAPI-BLOB-0123456789-abcdefghijklmnopqrstuvwxyz";
const FAKE_STEAM_KEY: &str = "fedcba9876543210fedcba9876543210";
const FAKE_STEAM_ID: &str = "76561197960287930";

fn environment() -> Environment {
    Environment {
        app_version: "0.3.0".into(),
        windows: "Windows 11 Pro 24H2 (build 26200.5000)".into(),
        arch: "x86_64".into(),
        webview: Some("130.0.2849.80".into()),
        data_dir: r"C:\Users\Alice\AppData\Roaming\app.gamelobby.desktop".into(),
        update_endpoints: vec![
            "https://github.com/m72b/GameLobbies/releases/latest/download/latest.json".into(),
        ],
    }
}

fn library_with_secrets() -> db::Db {
    let database = db::Db::memory().unwrap();
    {
        let conn = database.lock();
        for (id, store) in [("a", "steam"), ("b", "steam"), ("c", "epic")] {
            conn.execute(
                "INSERT INTO games(id,title,store) VALUES(?,?,?)",
                [id, id, store],
            )
            .unwrap();
        }
        for name in [
            "steamgriddb-api-key-dpapi",
            "igdb-client-id-dpapi",
            "igdb-client-secret-dpapi",
            crate::secrets::STEAM_OWNED_API_KEY,
            crate::secrets::STEAM_OWNED_STEAM_ID,
        ] {
            db::write_secret(&conn, name, FAKE_BLOB).unwrap();
        }
        conn.execute(
            "INSERT OR REPLACE INTO settings(key,value) VALUES('leak',?)",
            [format!(
                "{FAKE_KEY} {FAKE_ID} {FAKE_SECRET} {FAKE_STEAM_KEY} {FAKE_STEAM_ID}"
            )],
        )
        .unwrap();
    }
    database
}

#[test]
fn the_report_has_the_facts_and_no_secret_even_when_secrets_are_stored() {
    let database = library_with_secrets();
    let lines = vec![
        "2026-11-15T10:00:00.000Z INFO  game_lobby_lib Library opened".to_string(),
        format!(
            "2026-11-15T10:00:01.000Z WARN  game_lobby_lib failed: client_secret={FAKE_SECRET}"
        ),
        format!(
            "2026-11-15T10:00:02.000Z WARN  game_lobby_lib stray key {FAKE_KEY} and {FAKE_ID}"
        ),
        r"2026-11-15T10:00:03.000Z INFO  game_lobby_lib read C:\Users\Alice\Documents\x"
            .to_string(),
        format!(
            "2026-11-15T10:00:04.000Z WARN  reqwest GET https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/?key={FAKE_STEAM_KEY}&steamid={FAKE_STEAM_ID}&include_appinfo=1"
        ),
    ];
    let report = render(
        &environment(),
        &database.lock(),
        &lines,
        Some(r"C:\Users\Alice"),
    )
    .unwrap();
    for fact in [
        "App version: 0.3.0",
        "Windows: Windows 11 Pro 24H2 (build 26200.5000)",
        "Architecture: x86_64",
        "WebView2: 130.0.2849.80",
        "Games: 3",
        "Stores: epic 1, steam 2",
        "Update channel: stable (latest GitHub release)",
        "releases/latest/download/latest.json",
        "SteamGridDB API key set: yes",
        "IGDB credentials set: yes (Client ID set: yes; Client Secret set: yes)",
        "Steam owned games import: yes (API key set: yes; SteamID set: yes)",
        "--- Last 5 log lines ---",
        "Library opened",
    ] {
        assert!(report.contains(fact), "missing {fact:?} in\n{report}");
    }
    for secret in [
        FAKE_KEY,
        FAKE_ID,
        FAKE_SECRET,
        FAKE_STEAM_KEY,
        FAKE_STEAM_ID,
        "DPAPI-BLOB",
        "Alice",
    ] {
        assert!(!report.contains(secret), "{secret} leaked in\n{report}");
    }
    assert!(report.contains(r"Data folder: %USERPROFILE%\AppData\Roaming"));
    assert!(report.contains(r"read %USERPROFILE%\Documents\x"));
    assert!(report.contains("client_secret=[redacted]"));
}

#[test]
fn presence_flags_say_no_when_nothing_is_stored() {
    let database = db::Db::memory().unwrap();
    let report = render(&environment(), &database.lock(), &[], None).unwrap();
    assert!(report.contains("SteamGridDB API key set: no"));
    assert!(report.contains("IGDB credentials set: no (Client ID set: no; Client Secret set: no)"));
    assert!(report.contains("Steam owned games import: no (API key set: no; SteamID set: no)"));
    assert!(report.contains("Games: 0"));
    assert!(report.contains("Stores: none"));
}

#[test]
fn retroachievements_shows_only_whether_things_are_set() {
    let database = db::Db::memory().unwrap();
    let key = "RaKeyValue9876543210zyxw";
    {
        let conn = database.lock();
        db::write_secret(&conn, crate::secrets::RETRO_API_KEY, key.as_bytes()).unwrap();
        db::write_secret(&conn, crate::secrets::RETRO_USERNAME, b"Player1").unwrap();
        crate::achievements::retro_db::set_state(&conn, "enabled", Some("0")).unwrap();
    }
    let lines = vec![format!(
        "WARN GET https://retroachievements.org/API/API_GetGameInfoAndUserProgress.php?g=1&u=Player1&y={key}"
    )];
    let report = render(&environment(), &database.lock(), &lines, None).unwrap();
    assert!(report.contains(
        "RetroAchievements: yes (username set: yes; Web API key set: yes; turned on: no)"
    ));
    assert!(!report.contains(key), "{report}");
    assert!(report.contains("y=[redacted]"));
    let empty = db::Db::memory().unwrap();
    let report = render(&environment(), &empty.lock(), &[], None).unwrap();
    assert!(report
        .contains("RetroAchievements: no (username set: no; Web API key set: no; turned on: yes)"));
}
