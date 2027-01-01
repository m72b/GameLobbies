use super::*;
use crate::launch::{parse_launch_arguments, store_launch, StoreLaunch};
use serde_json::json;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("lobby-clients-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, path: &str, content: &str) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    fn at(&self, path: &str) -> String {
        self.0.join(path).to_string_lossy().into_owned()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn client(id: &str) -> &'static Client {
    CLIENTS.iter().find(|c| c.id == id).unwrap()
}

fn entry(key: &str, values: &[(&str, &str)]) -> RegistryEntry {
    RegistryEntry {
        key: key.into(),
        values: values
            .iter()
            .map(|(k, v)| (k.to_lowercase(), v.to_string()))
            .collect(),
    }
}

fn titles(games: &[Game]) -> Vec<(&str, &str)> {
    games
        .iter()
        .map(|g| (g.id.as_str(), g.title.as_str()))
        .collect()
}

fn args(game: &Game) -> Vec<String> {
    parse_launch_arguments(game.routes[0].launch_args.as_deref())
}

fn missing_drive() -> String {
    ('D'..='Z')
        .rev()
        .map(|c| format!("{c}:\\"))
        .find(|root| !Path::new(root).exists())
        .map(|root| format!("{root}Games\\Gone"))
        .unwrap()
}

#[test]
fn every_client_is_a_known_store_with_its_own_source() {
    let mut sources = HashSet::new();
    for c in &CLIENTS {
        assert!(crate::types::STORES.contains(&c.name), "{}", c.name);
        assert!(
            crate::types::STORE_SOURCES.contains(&(c.id, c.name)),
            "{}",
            c.id
        );
        assert!(sources.insert(c.source));
        assert!(!registry_sources().contains(&c.source));
    }
}

fn registry_sources() -> Vec<&'static str> {
    crate::importers::registry::SOURCES
        .iter()
        .map(|s| s.id)
        .collect()
}

#[test]
fn scanning_this_pc_never_fails_on_absent_clients() {
    for c in &CLIENTS {
        if let Err(e) = c.scan() {
            assert!(e.to_string().contains("not connected"), "{}: {e:#}", c.id);
        }
    }
}

#[test]
fn rockstar_games_start_with_their_play_program() {
    let t = Temp::new();
    t.file("GTAV/PlayGTAV.exe", "");
    t.file("GTAV/GTA5.exe", "");
    t.file("Noire/LANoire.exe", "");
    let uninstall = |id: &str| {
        format!(
            r#""C:\Program Files\Rockstar Games\Launcher\Launcher.exe" -enableFullMode -uninstall={id}"#
        )
    };
    let games = rockstar(
        client("rockstar"),
        &[
            entry(
                "a",
                &[
                    ("DisplayName", "Grand Theft Auto V"),
                    ("Publisher", "Rockstar Games"),
                    ("InstallLocation", &t.at("GTAV")),
                    ("UninstallString", &uninstall("gta5")),
                ],
            ),
            entry(
                "b",
                &[
                    ("DisplayName", "L.A. Noire"),
                    ("Publisher", "Rockstar Games"),
                    ("InstallLocation", &t.at("Noire")),
                    ("UninstallString", &uninstall("lanoire")),
                ],
            ),
            entry(
                "c",
                &[
                    ("DisplayName", "Rockstar Games Launcher"),
                    ("Publisher", "Rockstar Games"),
                    ("InstallLocation", &t.at("GTAV")),
                    ("UninstallString", r"C:\R\Launcher\uninstall.exe"),
                ],
            ),
            entry(
                "d",
                &[
                    ("DisplayName", "Someone Else"),
                    ("Publisher", "Other"),
                    ("InstallLocation", &t.at("Noire")),
                    ("UninstallString", &uninstall("other")),
                ],
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        titles(&games),
        [
            ("rockstar:gta5", "Grand Theft Auto V"),
            ("rockstar:lanoire", "L.A. Noire")
        ]
    );
    assert!(games[0].routes[0].launch_target.ends_with("PlayGTAV.exe"));
    assert!(games[1].routes[0].launch_target.ends_with("LANoire.exe"));
    assert_eq!(games[0].store, "Rockstar Games");
    assert!(matches!(
        store_launch(&games[0].routes[0].launch_target).unwrap(),
        StoreLaunch::Path(_)
    ));
}

#[test]
fn riot_games_start_through_the_client_and_stay_separate() {
    let t = Temp::new();
    let exe = t.file("Riot Client/RiotClientServices.exe", "");
    t.file("VALORANT/live/VALORANT.exe", "");
    t.file("League/LeagueClient.exe", "");
    let slashes = |p: String| p.replace('\\', "/");
    let uninstall = |exe: String| {
        [entry(
            r"HKEY_CURRENT_USER\Uninstall\Riot Game valorant.live",
            &[(
                "UninstallString",
                &format!(r#""{exe}" --uninstall-product=valorant --uninstall-patchline=live"#),
            )],
        )]
    };
    let exe = exe.to_string_lossy().into_owned();
    let entries = uninstall(exe.clone());
    let planted = t.file("data/x.exe", "").to_string_lossy().into_owned();
    t.file(
        "data/RiotClientInstalls.json",
        &json!({ "rc_live": slashes(planted.clone()) }).to_string(),
    );
    let product = |id: &str, folder: String| {
        t.file(
            &format!("data/Metadata/{id}/{id}.product_settings.yaml"),
            &format!(
                "locale: x\nproduct_install_full_path: \"{}\"\n",
                slashes(folder)
            ),
        );
    };
    product("valorant.live", t.at("VALORANT/live"));
    product("league_of_legends.pbe", t.at("League"));
    product("bacon.live", t.at("Uninstalled"));
    product("riot_client.", t.at("Riot Client"));
    product("bad product.live", t.at("League"));
    let games = riot(client("riot"), &t.0.join("data"), &entries).unwrap();
    assert_eq!(
        titles(&games),
        [
            ("riot:league_of_legends.pbe", "League of Legends (PBE)"),
            ("riot:valorant.live", "VALORANT")
        ]
    );
    assert_eq!(
        args(&games[1]),
        ["--launch-product=valorant", "--launch-patchline=live"]
    );
    let db = crate::db::Db::memory().unwrap();
    let mut conn = db.lock();
    crate::db::upsert_imported_games(&mut conn, &games).unwrap();
    crate::db::upsert_imported_games(&mut conn, &games).unwrap();
    assert_eq!(crate::db::all_games(&conn).unwrap().len(), 2);
    assert_eq!(games[1].routes[0].launch_target, exe.replace('/', "\\"));
    let scan = |folder: &str, entries: &[RegistryEntry]| {
        riot(client("riot"), &t.0.join(folder), entries).unwrap()
    };
    assert!(scan("none", &entries).is_empty());
    assert!(
        scan("data", &[]).is_empty(),
        "ProgramData alone is not trusted"
    );
    assert!(scan("data", &uninstall(planted)).is_empty());
}

#[test]
fn a_store_client_is_never_tracked_as_the_game() {
    use crate::tracker::{PathGuard, Targets};
    let route = |folder: &str| GameRoute {
        source_id: "riot-installed".into(),
        store: "Riot Games".into(),
        app_id: Some("valorant.live".into()),
        launch_target: r"C:\Riot Games\Riot Client\RiotClientServices.exe".into(),
        install_path: Some(folder.into()),
        installed: Some(true),
        ..Default::default()
    };
    let owner = |folder: &str, exe: &str| {
        let game = Game {
            id: "riot:valorant.live".into(),
            routes: vec![route(folder)],
            ..Default::default()
        };
        Targets::build(&[game], &PathGuard::default(), &[])
            .owner(exe)
            .map(str::to_owned)
    };
    let client = r"c:\riot games\riot client\riotclientservices.exe";
    let folder = r"C:\Riot Games\VALORANT\live";
    assert_eq!(
        owner(folder, r"c:\riot games\valorant\live\valorant.exe").as_deref(),
        Some("riot:valorant.live")
    );
    assert_eq!(owner(folder, client), None);
    assert_eq!(
        owner(r"C:\Games", client),
        None,
        "a folder that can't be tracked"
    );
}

#[test]
fn hoyoplay_games_use_the_launcher_above_them() {
    let t = Temp::new();
    t.file("HoYoPlay/launcher.exe", "");
    t.file("Genshin Impact game/GenshinImpact.exe", "");
    let root = r"HKEY_CURRENT_USER\SOFTWARE\Cognosphere\HYP\1_0";
    let games = hoyoplay(
        client("hoyoplay"),
        &[
            entry(root, &[("InstallPath", &t.at("HoYoPlay"))]),
            entry(
                &format!(r"{root}\hk4e_global"),
                &[
                    ("GameBiz", "hk4e_global"),
                    ("GameInstallPath", &t.at("Genshin Impact game")),
                ],
            ),
            entry(
                &format!(r"{root}\nap_global"),
                &[("GameInstallPath", &t.at("Removed"))],
            ),
            entry(
                r"HKEY_CURRENT_USER\SOFTWARE\Other\hkrpg_global",
                &[("GameInstallPath", &t.at("Genshin Impact game"))],
            ),
        ],
    )
    .unwrap();
    assert_eq!(titles(&games), [("hoyoplay:hk4e_global", "Genshin Impact")]);
    assert_eq!(args(&games[0]), ["--game=hk4e_global"]);
}

#[test]
fn wargaming_games_open_in_the_game_center() {
    let t = Temp::new();
    t.file("World_of_Tanks_EU/wgc_api.exe", "");
    let folder = t.at("World_of_Tanks_EU");
    let games = wargaming(
        client("wargaming"),
        &[
            entry(
                r"HKEY_CURRENT_USER\Uninstall\WOT.EU.PRODUCTION",
                &[
                    ("DisplayName", "World_of_Tanks_EU"),
                    ("InstallLocation", &folder),
                    (
                        "UninstallString",
                        &format!(r#""{folder}\wgc_api.exe" --uninstall"#),
                    ),
                ],
            ),
            entry(
                r"HKEY_CURRENT_USER\Uninstall\Wargaming.net Game Center",
                &[
                    ("DisplayName", "Wargaming.net Game Center"),
                    ("InstallLocation", &folder),
                    ("UninstallString", r"C:\WGC\wgc.exe --uninstall"),
                ],
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        titles(&games),
        [("wargaming:wot.eu.production", "World of Tanks EU")]
    );
    assert_eq!(args(&games[0]), ["--open"]);
}

#[test]
fn humble_lists_installed_games_of_both_config_shapes() {
    let t = Temp::new();
    t.file("Humble/One/bin/One.exe", "");
    t.file("Humble/two_collection/Two.exe", "");
    let game = |id: &str, name: &str, status: &str, extra: Value| {
        let mut v = json!({ "machineName": id, "gameName": name, "status": status });
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        v
    };
    let config = json!({ "user": { "secret": 1 }, "game-collection-4": [
        game("one_collection", "One", "installed", json!({ "filePath": t.at("Humble/One"), "executablePath": "bin/One.exe" })),
        game("two_collection", "Two", "downloaded", json!({ "filePath": null, "downloadFilePath": t.at("Humble"), "executablePath": "Two.exe" })),
        game("three", "Three", "available", json!({ "filePath": t.at("Humble/One"), "executablePath": "bin/One.exe" })),
        game("four", "Four", "installed", json!({ "filePath": t.at("Humble/One"), "executablePath": "..\\two_collection\\Two.exe" })),
        game("five", "Five", "installed", json!({ "filePath": t.at("Humble/One"), "executablePath": "C:\\Windows\\explorer.exe" })),
    ]});
    let file = t.file("config.json", &config.to_string());
    let games = humble(client("humble"), &file).unwrap();
    assert_eq!(
        titles(&games),
        [
            ("humble:one_collection", "One"),
            ("humble:two_collection", "Two")
        ]
    );
    assert_eq!(games[0].store, "Humble");
}

#[test]
fn indiegala_reads_text_and_list_paths() {
    let t = Temp::new();
    t.file("IG/first-game/First.exe", "");
    t.file("IG/second-game/second game.exe", "");
    let item = |slug: &str, name: &str, path: Value, exe: Value| json!({ "path": path, "target": { "item_data": { "name": name, "slugged_name": slug }, "game_data": { "exe_path": exe } } });
    let file = t.file(
        "installed.json",
        &json!([
            item(
                "first-game",
                "First Game",
                json!(t.at("IG")),
                json!("First.exe")
            ),
            item(
                "second-game",
                "Second Game",
                json!([t.at("IG")]),
                Value::Null
            ),
            item("..", "Escape", json!(t.at("IG")), json!("First.exe")),
        ])
        .to_string(),
    );
    let games = indiegala(client("indiegala"), &file).unwrap();
    assert_eq!(
        titles(&games),
        [
            ("indiegala:first-game", "First Game"),
            ("indiegala:second-game", "Second Game")
        ]
    );
}

#[test]
fn legacy_and_big_fish_games_come_from_the_registry() {
    let t = Temp::new();
    let exe = t.file("Legacy/Game.exe", "").to_string_lossy().into_owned();
    let uuid = "8f0c2f6e-1111-2222-3333-444455556666";
    let games = legacy(
        client("legacy"),
        &[
            entry(
                r"HKEY_CURRENT_USER\SOFTWARE\Legacy Games\A Game",
                &[
                    ("ProductName", "A Game"),
                    ("InstDir", &t.at("Legacy")),
                    ("GameExe", "Game.exe"),
                    ("InstallerUUID", &format!("{{{uuid}}}")),
                ],
            ),
            entry(
                r"HKEY_CURRENT_USER\SOFTWARE\Legacy Games\Gone",
                &[
                    ("ProductName", "Gone"),
                    ("InstDir", &t.at("Gone")),
                    ("GameExe", "Game.exe"),
                    ("InstallerUUID", uuid),
                ],
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        titles(&games),
        [(format!("legacy:{uuid}").as_str(), "A Game")]
    );
    let games = bigfish(
        client("bigfish"),
        &[
            entry(
                r"X\GameDB\F1T1L1",
                &[("Name", "Mystery"), ("ExecutablePath", &exe)],
            ),
            entry(
                &format!(r"X\GameDB\{BIG_FISH_CLIENT}"),
                &[("Name", "Game Manager"), ("ExecutablePath", &exe)],
            ),
            entry(r"X\GameDB\F2T1L1", &[("Name", "Nothing")]),
        ],
    )
    .unwrap();
    assert_eq!(titles(&games), [("bigfish:f1t1l1", "Mystery")]);
}

#[test]
fn game_jolt_skips_unfinished_installs() {
    let t = Temp::new();
    t.file("GJ/one/data/One.exe", "");
    t.file(
        "GJ/one/.manifest",
        r#"{"gameInfo":{"dir":"data"},"launchOptions":{"executable":"One.exe"}}"#,
    );
    t.file("GJ/two/data/win/Two.exe", "");
    t.file(
        "User/packages.wttf",
        &json!({ "objects": {
            "10": { "game_id": 1, "title": "Full build", "install_dir": t.at("GJ/one"), "install_state": null },
            "20": { "game_id": 2, "title": "Two", "install_dir": t.at("GJ/two"), "launch_options": [{ "os": "linux", "executable_path": "two" }, { "os": "windows", "executable_path": "win/Two.exe" }] },
            "30": { "game_id": 1, "title": "Busy", "install_dir": t.at("GJ/one"), "install_state": 1 },
        }})
        .to_string(),
    );
    t.file(
        "User/games.wttf",
        r#"{"objects":{"1":{"title":"One the Game"}}}"#,
    );
    let games = gamejolt(client("gamejolt"), &t.0.join("User")).unwrap();
    assert_eq!(
        titles(&games),
        [("gamejolt:10", "One the Game"), ("gamejolt:20", "Two")]
    );
}

#[test]
fn meta_lists_store_apps_but_not_its_own_or_other_programs() {
    let t = Temp::new();
    t.file("Software/studio-beat-game/Beat.exe", "");
    let manifest = |file: &str, v: Value| {
        t.file(&format!("Manifests/{file}"), &v.to_string());
    };
    let app = json!({ "canonicalName": "studio-beat-game", "launchFile": "Beat.exe", "isCore": false, "thirdParty": false });
    manifest("studio-beat-game.json", app.clone());
    manifest("studio-beat-game.json.mini", app);
    manifest(
        "studio-beat-game_assets.json",
        json!({ "canonicalName": "studio-beat-game_assets", "launchFile": "" }),
    );
    manifest(
        "oculus-client.json",
        json!({ "canonicalName": "studio-beat-game", "launchFile": "Beat.exe", "isCore": true }),
    );
    manifest(
        "firefox.json",
        json!({ "canonicalName": "firefox", "launchFile": "C:\\x\\firefox.exe", "thirdParty": true }),
    );
    let games = meta(client("meta"), &[t.0.clone(), t.0.join("absent")]).unwrap();
    assert_eq!(
        titles(&games),
        [("meta:studio-beat-game", "Studio Beat Game")]
    );
}

#[test]
fn a_disconnected_drive_stops_the_scan_and_broken_files_are_reported() {
    let gone = missing_drive();
    let entries = [entry(
        r"X\Uninstall\WOT",
        &[
            ("DisplayName", "Tanks"),
            ("InstallLocation", &gone),
            ("UninstallString", "wgc_api.exe --uninstall"),
        ],
    )];
    let error = wargaming(client("wargaming"), &entries).unwrap_err();
    assert!(error.to_string().contains("not connected"), "{error}");
    let t = Temp::new();
    let broken = t.file("config.json", r#"{"token":"SecretValue", oops"#);
    let error = format!("{:#}", humble(client("humble"), &broken).unwrap_err());
    assert!(
        error.contains("config.json") && !error.contains("SecretValue"),
        "{error}"
    );
    assert!(!present(client("humble"), Path::new(r"\\server\share\x")).unwrap());
    assert!(!present(client("humble"), Path::new("relative")).unwrap());
}

fn play_shortcut(link: &str, padding: usize) -> Vec<u8> {
    let mut bytes = vec![0x4c, 0, 0, 0, 0x01, 0x14, 0x02, 0];
    bytes.resize(76 + padding, 0);
    bytes.extend(link.encode_utf16().flat_map(u16::to_le_bytes));
    bytes.extend([0, 0]);
    bytes
}

#[test]
fn google_play_games_come_from_their_shortcuts() {
    let t = Temp::new();
    let shortcut = |name: &str, bytes: Vec<u8>| {
        std::fs::write(t.file(&format!("Play/{name}"), ""), bytes).unwrap();
    };
    let link = "googleplaygames://launch/?id=com.Example.clash_game&lid=1&pid=1";
    shortcut("Clash Game.lnk", play_shortcut(link, 0));
    shortcut("Clash Game copy.lnk", play_shortcut(link, 0));
    shortcut(
        "كملنا - Odd.lnk",
        play_shortcut(
            "googleplaygames://launch/?id=com.example.odd&lid=1&pid=1",
            1,
        ),
    );
    shortcut("Google Play Games.lnk", play_shortcut("C:\\x.exe", 0));
    shortcut("Notes.txt", play_shortcut(link, 0));
    shortcut("Broken.lnk", b"L".to_vec());
    shortcut(
        "Bad.lnk",
        play_shortcut("googleplaygames://launch/?id=com.example/../x&lid=1", 0),
    );
    let games = googleplay(client("googleplay"), &t.0.join("Play")).unwrap();
    let ids: Vec<&str> = games.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "googleplay:com.example.clash_game",
            "googleplay:com.example.odd"
        ]
    );
    assert_eq!(games[1].title, "كملنا - Odd");
    let route = &games[0].routes[0];
    assert_eq!(route.app_id.as_deref(), Some("com.Example.clash_game"));
    assert!(matches!(
        store_launch(&route.launch_target).unwrap(),
        StoreLaunch::Link(uri) if uri == link
    ));
    let none = googleplay(client("googleplay"), &t.0.join("absent")).unwrap();
    assert!(none.is_empty());
}
