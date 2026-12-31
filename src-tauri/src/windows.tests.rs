use super::*;

#[test]
fn only_the_main_page_is_an_app_page() {
    let page = |u: &str| is_app_page(&Url::parse(u).unwrap());
    assert!(page("http://tauri.localhost/index.html"));
    assert!(page("http://tauri.localhost/"));
    assert!(!page("http://tauri.localhost/settings.html"));
    assert!(!page("https://example.com/index.html"));
}

#[test]
fn the_prototype_freeze_runs_first_in_the_main_window_only() {
    let html = include_str!("../../src/renderer/index.html");
    let freeze = html
        .find(r#"<script src="/freeze-prototype.js"></script>"#)
        .unwrap();
    assert!(freeze < html.find("<script type=\"module\"").unwrap());
    assert!(freeze < html.find("</head>").unwrap());
    let script = include_str!("../../src/renderer/public/freeze-prototype.js");
    assert!(script
        .lines()
        .any(|l| l.trim() == "Object.freeze(Object.prototype)"));
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(config["app"]["security"]["freezePrototype"], false);
    let csp = config["app"]["security"]["csp"].as_str().unwrap();
    assert!(csp.contains("script-src 'self';"));
}

#[test]
fn only_the_main_window_is_trusted() {
    assert!(is_main_label("main"));
    for label in ["signin-steam", "signin-gog", "Main", "main ", ""] {
        assert!(!is_main_label(label), "{label}");
    }
    assert_eq!(forbidden_response().status(), 403);
}

#[test]
fn windows_are_brought_to_the_front_without_tao_set_focus() {
    let sources = [
        ("windows.rs", include_str!("windows.rs")),
        ("tray.rs", include_str!("tray.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("commands.rs", include_str!("commands.rs")),
        ("updater.rs", include_str!("updater.rs")),
        ("accounts/signin.rs", include_str!("accounts/signin.rs")),
    ];
    let call = concat!(".set_", "focus()");
    for (name, source) in sources {
        let code = source.split("#[cfg(test)]").next().unwrap();
        let calls = code.matches(call).count();
        let allowed = if name == "windows.rs" { 1 } else { 0 };
        assert_eq!(calls, allowed, "{name}");
    }
    let helper = &include_str!("windows.rs")[include_str!("windows.rs")
        .find("pub fn bring_to_front")
        .unwrap()..];
    let windows_branch = &helper[..helper.find("#[cfg(not(windows))]").unwrap()];
    assert!(!windows_branch.contains(call));
    assert!(!include_str!("windows.rs").contains(concat!("Send", "Input")));
}

#[test]
fn settings_sections_include_the_api_keys_tab() {
    assert!(SETTINGS_SECTIONS.contains(&"api-keys"));
    assert!(SETTINGS_SECTIONS.contains(&"accounts"));
    assert!(!SETTINGS_SECTIONS.contains(&"libraries"));
}

#[test]
fn wikimedia_credit_links_open_only_on_their_exact_hosts() {
    let ok = |u: &str| is_allowed_external(&Url::parse(u).unwrap());
    assert!(ok("https://en.wikipedia.org/wiki/Half-Life_2"));
    assert!(ok("https://www.wikidata.org/wiki/Q193581"));
    assert!(ok(
        "https://commons.wikimedia.org/wiki/File:Half-Life_2_text_logo.svg"
    ));
    assert!(ok("https://creativecommons.org/licenses/by-sa/4.0/"));
    for bad in [
        "http://en.wikipedia.org/wiki/Doom",
        "https://de.wikipedia.org/wiki/Doom",
        "https://en.wikipedia.org.evil.example/wiki/Doom",
        "https://upload.wikimedia.org/wikipedia/commons/a/ab/X.png",
        "https://query.wikidata.org/sparql?query=x",
        "https://user@commons.wikimedia.org/wiki/File:X.png",
    ] {
        assert!(!ok(bad), "{bad}");
    }
}

#[test]
fn only_the_user_guide_opens_on_github() {
    let ok = |u: &str| is_allowed_external(&Url::parse(u).unwrap());
    assert!(ok(USER_GUIDE));
    assert_eq!(
        USER_GUIDE,
        "https://github.com/m72b/GameLobbies/blob/main/docs/USER-GUIDE.md"
    );
    assert!(ok(&format!("{USER_GUIDE}#launch-options-on-a-launcher")));
    let routes = include_str!("../../src/shared/routes.ts");
    assert!(routes.contains(&format!("'{USER_GUIDE}#launch-options'")));
    assert!(ok(
        "https://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md#launch-options"
    ));
    assert!(ok("https://www.steamgriddb.com/profile/preferences/api"));
    for bad in [
        "https://github.com/m72b/GameLobbies",
        "https://github.com/m72b/GameLobbies/blob/main/docs/USER-GUIDE.md?x=1",
        "https://github.com/m72b/GameLobbies/blob/main/README.md",
        "https://github.com/m72b/GameLobby",
        "https://github.com/evil/repo/blob/main/docs/USER-GUIDE.md",
        "https://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md?x=1",
        "https://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md/../../x",
        "http://github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
        "https://user@github.com/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
        "https://github.com:444/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
        "https://github.com.evil.example/m72b/GameLobby/blob/main/docs/USER-GUIDE.md",
        "https://raw.githubusercontent.com/m72b/GameLobby/main/docs/USER-GUIDE.md",
    ] {
        assert!(!ok(bad), "{bad}");
    }
}

#[test]
fn retroachievements_pages_open_in_the_browser() {
    let ok = |u: &str| is_allowed_external(&Url::parse(u).unwrap());
    assert!(ok("https://retroachievements.org/game/1"));
    assert!(ok("https://retroachievements.org/controlpanel.php"));
    assert!(ok(
        "https://api-docs.retroachievements.org/getting-started.html"
    ));
    for bad in [
        "http://retroachievements.org/game/1",
        "https://media.retroachievements.org/Badge/1.png",
        "https://retroachievements.org.evil.example/game/1",
    ] {
        assert!(!ok(bad), "{bad}");
    }
}
