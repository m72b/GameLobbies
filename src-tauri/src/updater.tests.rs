use super::*;
use serde_json::Value;

fn v(text: &str) -> Version {
    Version::parse(text).unwrap()
}

#[test]
fn only_newer_versions_are_updates() {
    assert!(is_newer(&v("0.3.0"), &v("0.3.1")));
    assert!(is_newer(&v("0.3.0"), &v("1.0.0")));
    assert!(is_newer(&v("0.3.0-beta.1"), &v("0.3.0")));
    assert!(!is_newer(&v("0.3.0"), &v("0.3.0")), "same version");
    assert!(!is_newer(&v("0.3.0"), &v("0.2.9")), "downgrade");
    assert!(
        !is_newer(&v("0.3.0"), &v("0.3.0-rc.1")),
        "pre-release of the same version"
    );
    assert!(
        !is_newer(&v("0.3.0"), &v("0.3.0+build.7")),
        "build metadata only"
    );
    assert!(!is_newer(&v("1.0.0"), &v("0.99.99")));
}

#[test]
fn notes_are_plain_trimmed_text() {
    assert_eq!(sanitize_notes(""), None);
    assert_eq!(sanitize_notes(" \r\n\t "), None);
    assert_eq!(
        sanitize_notes("  Fixes\r\n- one\r- two\t(tab)\n\n").as_deref(),
        Some("Fixes\n- one\n- two\t(tab)")
    );
    assert_eq!(
        sanitize_notes("a\u{0}b\u{7}c\u{1b}[31md\u{7f}e\u{85}f").as_deref(),
        Some("abc[31mdef")
    );
    assert_eq!(
        sanitize_notes("safe\u{202E}txt.exe\u{2066}x\u{200F}").as_deref(),
        Some("safetxt.exex")
    );
    assert_eq!(
        sanitize_notes("<b>bold</b>").as_deref(),
        Some("<b>bold</b>")
    );
}

#[test]
fn long_notes_are_cut_on_a_character_boundary() {
    let long = "é".repeat(5000);
    let notes = sanitize_notes(&long).unwrap();
    assert!(notes.len() <= NOTES_MAX_BYTES, "{}", notes.len());
    assert!(notes.ends_with('…'));
    assert!(notes.trim_end_matches('…').chars().all(|c| c == 'é'));

    let exact = "x".repeat(NOTES_MAX_BYTES);
    assert_eq!(sanitize_notes(&exact).unwrap(), exact);
    let over = "x".repeat(NOTES_MAX_BYTES + 1);
    assert_eq!(sanitize_notes(&over).unwrap().len(), NOTES_MAX_BYTES);
}

#[test]
fn backup_names_are_safe_file_names() {
    assert_eq!(
        backup_file_name("0.4.0"),
        "library.sqlite.before-update-0.4.0.bak"
    );
    assert_eq!(
        backup_file_name("1.2.3-rc.1+build.5"),
        "library.sqlite.before-update-1.2.3-rc.1+build.5.bak"
    );
    for hostile in [
        "../../evil",
        r"..\..\evil",
        "C:\\x",
        "a/b",
        "",
        "..",
        "<>:\"|?*",
    ] {
        let name = backup_file_name(hostile);
        assert!(name.starts_with("library.sqlite.before-update-"), "{name}");
        assert!(name.ends_with(".bak"), "{name}");
        assert!(
            !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*']),
            "{name}"
        );
        assert!(!name.contains("-.") && !name.contains(".."), "{name}");
    }
    assert_eq!(
        backup_file_name(""),
        "library.sqlite.before-update-unknown.bak"
    );
    assert!(backup_file_name(&"9".repeat(500)).len() < 120);
}

#[test]
fn backup_copies_the_open_library_with_the_online_api() {
    let dir = std::env::temp_dir().join(format!("game-lobby-updater-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("library.sqlite");
    let db = crate::db::Db::open(&source).unwrap();
    db::put_settings(
        &db.lock(),
        serde_json::from_value(serde_json::json!({ "posterWidth": 200 })).unwrap(),
    )
    .unwrap();

    let path = backup_database(&db.lock(), &dir, "0.4.0").unwrap();
    assert_eq!(path, dir.join("library.sqlite.before-update-0.4.0.bak"));
    assert!(!dir
        .join("library.sqlite.before-update-0.4.0.bak.partial")
        .exists());
    let copy = Connection::open(&path).unwrap();
    assert_eq!(db::get_settings(&copy).unwrap().poster_width, 200);
    drop(copy);
    backup_database(&db.lock(), &dir, "0.4.0").unwrap();
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn automatic_checks_run_at_most_daily() {
    let day = AUTO_CHECK_INTERVAL_MS;
    let now = 100 * day;
    assert!(should_auto_check(true, None, now));
    assert!(!should_auto_check(false, None, now));
    assert!(!should_auto_check(true, Some(now - day + 1), now));
    assert!(should_auto_check(true, Some(now - day), now));
    assert!(
        should_auto_check(true, Some(now + 60_000), now),
        "clock turned back"
    );
    assert!(!should_auto_check(false, Some(now - 2 * day), now));
}

#[test]
fn last_check_time_round_trips() {
    let db = crate::db::Db::memory().unwrap();
    let conn = db.lock();
    assert_eq!(last_check(&conn), None);
    record_check(&conn, 1_700_000_000_000).unwrap();
    record_check(&conn, 1_700_000_000_123).unwrap();
    assert_eq!(last_check(&conn), Some(1_700_000_000_123));
    assert!(db::get_settings(&conn).unwrap().auto_check_updates);
}

#[test]
fn download_prefix_comes_from_a_github_endpoint() {
    let endpoint = "https://github.com/m72b/GameLobby/releases/latest/download/latest.json";
    assert_eq!(
        download_prefix(endpoint).as_deref(),
        Some("/m72b/GameLobby/releases/download/")
    );
    assert_eq!(
        download_prefix("https://github.com/m72b/GameLobby/releases/latest/download/latest.json")
            .as_deref(),
        Some("/m72b/GameLobby/releases/download/")
    );
    for bad in [
        "http://github.com/m72b/GameLobby/releases/latest/download/latest.json",
        "https://example.com/m72b/GameLobby/latest.json",
        "https://github.com.evil.example/m72b/GameLobby/latest.json",
        "https://user@github.com/m72b/GameLobby/latest.json",
        "https://github.com:444/m72b/GameLobby/latest.json",
        "https://github.com/m72b",
        "not a url",
    ] {
        assert_eq!(download_prefix(bad), None, "{bad}");
    }
}

#[test]
fn installers_are_downloaded_only_from_the_releases_repo() {
    let prefix = "/m72b/GameLobby/releases/download/";
    assert!(download_url_allowed(
        "https://github.com/m72b/GameLobby/releases/download/v0.4.0/GameLobbies_0.4.0_x64-setup.exe",
        prefix
    ));
    for bad in [
        "http://github.com/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "https://evil.example/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "https://github.com.evil.example/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "https://objects.githubusercontent.com/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "https://github.com/m72b/Other/releases/download/v0.4.0/a.exe",
        "https://github.com/someone/GameLobby-releases/releases/download/v0.4.0/a.exe",
        "https://github.com/m72b/GameLobby/archive/v0.4.0.zip",
        "https://github.com/m72b/GameLobby/releases/download/",
        "https://github.com/m72b/GameLobby/releases/download/%2e%2e/%2E%2E/x/a.exe",
        "https://user:pw@github.com/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "https://github.com:8443/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "file:///C:/m72b/GameLobby/releases/download/v0.4.0/a.exe",
        "",
    ] {
        assert!(!download_url_allowed(bad, prefix), "{bad}");
    }
    assert!(!download_url_allowed(
        "https://github.com/m72b/GameLobby/releases/download/../../../Other/releases/download/v1/a.exe",
        prefix
    ));
}

#[test]
fn downloads_over_the_size_limit_are_refused() {
    assert!(!exceeds_limit(0, None));
    assert!(!exceeds_limit(MAX_DOWNLOAD_BYTES, Some(MAX_DOWNLOAD_BYTES)));
    assert!(exceeds_limit(MAX_DOWNLOAD_BYTES + 1, None));
    assert!(
        exceeds_limit(10, Some(MAX_DOWNLOAD_BYTES + 1)),
        "announced size"
    );
    assert_eq!(MAX_DOWNLOAD_BYTES, 300 * 1024 * 1024);
}

#[tokio::test]
async fn the_size_limit_aborts_a_running_download() {
    let notify = tokio::sync::Notify::new();
    notify.notify_one();
    let result = with_size_limit(std::future::pending::<()>(), &notify).await;
    assert_eq!(result, Err(Failure::TooLarge));

    let notify = tokio::sync::Notify::new();
    let transfer = async {
        notify.notify_one();
        std::future::pending::<u8>().await
    };
    assert_eq!(
        with_size_limit(transfer, &notify).await,
        Err(Failure::TooLarge)
    );

    let notify = tokio::sync::Notify::new();
    assert_eq!(with_size_limit(async { 7 }, &notify).await, Ok(7));
}

#[test]
fn manual_checks_are_at_most_every_ten_seconds() {
    let start = Instant::now();
    assert!(recent_check(None, start).is_none());
    let found = UpdateInfo {
        available: true,
        current_version: "0.3.0".into(),
        version: Some("0.4.0".into()),
        date: None,
        notes: None,
    };
    let last = (start, Some(found.clone()));
    assert_eq!(
        recent_check(Some(&last), start + Duration::from_secs(3)),
        Some(Ok(found))
    );
    assert!(recent_check(Some(&last), start + MANUAL_CHECK_INTERVAL).is_none());
    let failed = (start, None);
    assert_eq!(
        recent_check(Some(&failed), start + Duration::from_secs(1)),
        Some(Err(TOO_SOON.to_string()))
    );
    assert!(recent_check(Some(&failed), start + Duration::from_secs(11)).is_none());
    assert_eq!(MANUAL_CHECK_INTERVAL, Duration::from_secs(10));
}

#[test]
fn only_the_newest_three_update_backups_are_kept() {
    let dir = std::env::temp_dir().join(format!("game-lobby-prune-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let make = |name: &str, age_days: u64| {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).unwrap();
        file.set_modified(base - Duration::from_secs(age_days * 86_400))
            .unwrap();
        path
    };
    let newest = [
        make("library.sqlite.before-update-0.9.0.bak", 0),
        make("library.sqlite.before-update-0.8.0.bak", 1),
        make("library.sqlite.before-update-0.7.0.bak", 2),
    ];
    let older = [
        make("library.sqlite.before-update-0.6.0.bak", 3),
        make("library.sqlite.before-update-0.5.0.bak", 4),
    ];
    let others = [
        make("library.sqlite", 30),
        make("library.sqlite.pre-title-migration-1.bak", 30),
        make("library.sqlite.before-update-0.1.0.bak.partial", 30),
        make("xlibrary.sqlite.before-update-0.1.0.bak", 30),
        make("library.sqlite.before-update-0.1.0.bak.txt", 30),
    ];
    std::fs::create_dir(dir.join("library.sqlite.before-update-dir.bak")).unwrap();

    let mut removed = prune_backups(&dir, BACKUPS_KEPT).unwrap();
    removed.sort();
    let mut expected = older.to_vec();
    expected.sort();
    assert_eq!(removed, expected);
    for path in newest.iter().chain(others.iter()) {
        assert!(path.exists(), "{}", path.display());
    }
    assert!(dir.join("library.sqlite.before-update-dir.bak").is_dir());
    assert!(prune_backups(&dir, BACKUPS_KEPT).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn progress_events_are_throttled() {
    let start = Instant::now();
    assert!(progress_due(None, start));
    assert!(!progress_due(
        Some(start),
        start + Duration::from_millis(10)
    ));
    assert!(progress_due(Some(start), start + PROGRESS_INTERVAL));
}

#[test]
fn errors_are_friendly_and_signature_failures_are_explicit() {
    for error in [
        UpdaterError::MissingSignedVersion,
        UpdaterError::SignedVersionMismatch {
            signed: "0.3.0".into(),
            announced: "9.9.9".into(),
        },
        UpdaterError::SignatureUtf8("x".into()),
    ] {
        let message = describe(&error).message();
        assert!(
            message.contains("rejected because its signature didn't match"),
            "{message}"
        );
    }
    assert_eq!(describe(&UpdaterError::ReleaseNotFound), Failure::NoRelease);
    assert_eq!(
        describe(&UpdaterError::Network(
            "Download request failed with status: 404".into()
        )),
        Failure::Download
    );
    assert_eq!(
        describe(&UpdaterError::TargetNotFound("windows-x86_64".into())),
        Failure::NoWindowsBuild
    );
    assert!(Failure::NoRelease.reached_server());
    assert!(!Failure::Offline.reached_server());
    assert!(!Failure::TimedOut.reached_server());
    for failure in [
        Failure::Offline,
        Failure::TimedOut,
        Failure::NoRelease,
        Failure::BadSignature,
        Failure::BadManifest,
        Failure::NoWindowsBuild,
        Failure::Download,
        Failure::UntrustedLocation,
        Failure::TooLarge,
    ] {
        assert!(!failure.message().contains("http"), "{failure:?}");
    }
    assert!(Failure::UntrustedLocation
        .message()
        .contains("rejected because it would be downloaded from an unexpected location"));
    assert!(Failure::TooLarge.message().contains("larger than 300 MB"));
}

#[test]
fn update_info_serializes_for_the_renderer() {
    let info = UpdateInfo {
        available: false,
        current_version: "0.3.0".into(),
        version: None,
        date: None,
        notes: None,
    };
    assert_eq!(
        serde_json::to_value(&info).unwrap(),
        serde_json::json!({ "available": false, "currentVersion": "0.3.0" })
    );
    let info = UpdateInfo {
        available: true,
        version: Some("0.4.0".into()),
        date: Some(1),
        notes: Some("n".into()),
        ..info
    };
    let value = serde_json::to_value(&info).unwrap();
    assert_eq!(value["version"], "0.4.0");
    assert_eq!(value["date"], 1);
    assert_eq!(value["notes"], "n");
}

fn json_file(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn updater_config_points_at_the_public_releases_repo() {
    let config = json_file("tauri.conf.json");
    let updater = &config["plugins"]["updater"];
    let endpoints = updater["endpoints"].as_array().expect("endpoints");
    let endpoints: Vec<&str> = endpoints.iter().map(|e| e.as_str().unwrap()).collect();
    assert_eq!(
        endpoints,
        [
            concat!(
                "https://github.com/",
                github_repo!(),
                "/releases/latest/download/latest.json"
            ),
            concat!(
                "https://github.com/",
                legacy_github_repo!(),
                "/releases/latest/download/latest.json"
            ),
        ]
    );
    for endpoint in &endpoints {
        let url = url::Url::parse(endpoint).unwrap();
        assert_eq!(url.scheme(), "https", "{url}");
        assert_eq!(url.host_str(), Some("github.com"), "{url}");
        assert!(url.query().is_none() && url.username().is_empty(), "{url}");
    }
    assert_eq!(
        download_prefixes(endpoints.iter().copied()),
        [
            concat!("/", github_repo!(), "/releases/download/"),
            concat!("/", legacy_github_repo!(), "/releases/download/"),
        ]
    );
    let workflow = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows/release.yml"),
    )
    .unwrap();
    let env_value = |name: &str| {
        workflow
            .lines()
            .find_map(|line| line.trim().strip_prefix(name))
            .unwrap_or_else(|| panic!("{name} in release.yml"))
            .trim()
            .to_string()
    };
    assert_eq!(env_value("RELEASE_REPO:"), github_repo!());
    assert_eq!(env_value("DOWNLOAD_REPO:"), legacy_github_repo!());
    let pubkey = updater["pubkey"].as_str().expect("pubkey");
    use base64::Engine;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(pubkey)
        .expect("pubkey is base64");
    let text = String::from_utf8(decoded).unwrap();
    assert!(
        text.starts_with("untrusted comment: minisign public key"),
        "{text}"
    );
    assert!(
        !text.to_lowercase().contains("secret"),
        "a private key was configured"
    );
    assert_eq!(updater["windows"]["installMode"], "passive");
    assert_eq!(updater["requireSignedVersion"], true);
    assert_ne!(updater["allowDowngrades"], true);
    assert_ne!(updater["dangerousInsecureTransportProtocol"], true);
    assert_ne!(updater["dangerousAcceptInvalidCerts"], true);
    assert_ne!(updater["dangerousAcceptInvalidHostnames"], true);
    assert!(
        config["bundle"].get("createUpdaterArtifacts").is_none(),
        "createUpdaterArtifacts belongs in tauri.release.conf.json only"
    );
    let release = json_file("tauri.release.conf.json");
    assert_eq!(release["bundle"]["createUpdaterArtifacts"], true);
}

#[test]
fn webviews_have_no_updater_or_process_permissions() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let mut files = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        files += 1;
        let config: Value = serde_json::from_str(&text).unwrap();
        for permission in config["permissions"].as_array().into_iter().flatten() {
            let id = match permission {
                Value::String(id) => id.as_str(),
                other => other["identifier"].as_str().unwrap_or_default(),
            };
            assert!(
                !id.starts_with("updater:") && !id.starts_with("process:"),
                "{} grants {id}",
                path.display()
            );
        }
        assert!(!text.contains("updater:") && !text.contains("process:"));
    }
    assert!(files > 0);
}

#[test]
fn the_renamed_installer_keeps_the_identifier_and_moves_the_old_install() {
    let config = json_file("tauri.conf.json");
    assert_eq!(config["productName"], "GameLobbies");
    assert_eq!(config["mainBinaryName"], "GameLobbies");
    assert_eq!(config["identifier"], "app.gamelobby.desktop");
    let nsis = &config["bundle"]["windows"]["nsis"];
    assert_eq!(nsis["installMode"], "currentUser");
    assert_eq!(nsis["installerHooks"], "installer/hooks.nsh");

    let hooks =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/hooks.nsh"))
            .unwrap();
    let code: String = hooks
        .lines()
        .filter(|l| !l.trim_start().starts_with(';'))
        .collect::<Vec<_>>()
        .join("\n");
    let lower = code.to_lowercase();
    assert!(code.contains("!macro NSIS_HOOK_PREINSTALL"));
    assert!(code.contains("!macro NSIS_HOOK_POSTINSTALL"));
    assert!(code.contains(r#"!define GL_OLD_PRODUCTNAME "Game Lobby""#));
    assert!(code.contains(r#"!define GL_OLD_PUBLISHER "gamelobby""#));
    assert!(code.contains(
        r#"!define GL_OLD_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Game Lobby""#
    ));
    assert!(!lower.contains("hklm") && !lower.contains("shctx"));
    assert!(code.contains(r#"ExecWait '"$GlOldDir\uninstall.exe" /S /UPDATE _?=$GlOldDir' $R3"#));
    assert!(!lower.contains("rmdir /r"), "recursive delete in hooks.nsh");
    assert!(!lower.contains("$appdata") && !lower.contains("bundleid"));
    assert!(!lower.contains("$localappdata"));
    assert_eq!(code.matches("!insertmacro IsShortcutTarget").count(), 2);
    assert_eq!(code.matches("Delete \"$SMPROGRAMS\\").count(), 1);
    assert_eq!(code.matches("Delete \"$DESKTOP\\").count(), 1);
    assert_eq!(crate::autostart::OLD_VALUE_NAME, "Game Lobby");
    assert!(code.contains(&format!(
        r#"'"$INSTDIR\${{MAINBINARYNAME}}.exe" {}'"#,
        crate::autostart::FLAG
    )));
}

#[test]
fn manifest_urls_under_the_old_name_pass_old_and_new_clients() {
    let url = concat!(
        "https://github.com/",
        legacy_github_repo!(),
        "/releases/download/v1.0.0/GameLobbies_1.0.0_x64-setup.exe"
    );
    let old_prefix =
        download_prefix("https://github.com/m72b/GameLobby/releases/latest/download/latest.json")
            .unwrap();
    assert!(download_url_allowed(url, &old_prefix));
    let config = json_file("tauri.conf.json");
    let endpoints = config["plugins"]["updater"]["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap());
    let prefixes = download_prefixes(endpoints);
    assert!(prefixes.iter().any(|p| download_url_allowed(url, p)));
    let renamed = concat!(
        "https://github.com/",
        github_repo!(),
        "/releases/download/v1.0.0/GameLobbies_1.0.0_x64-setup.exe"
    );
    assert!(!download_url_allowed(renamed, &old_prefix));
    assert!(prefixes.iter().any(|p| download_url_allowed(renamed, p)));
    let lookalike = "https://github.com/m72b/GameLobbyEvil/releases/download/v1/a.exe";
    assert!(!download_url_allowed(lookalike, &old_prefix));
    assert!(!prefixes.iter().any(|p| download_url_allowed(lookalike, p)));
    assert_eq!(
        download_prefixes([
            "https://github.com/a/b/releases/latest/download/latest.json",
            "https://example.com/a/b/latest.json",
            "https://github.com/a/b/releases/latest/download/other.json",
        ]),
        ["/a/b/releases/download/"]
    );
}
