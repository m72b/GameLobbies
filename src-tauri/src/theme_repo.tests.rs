use super::*;

fn index() -> Url {
    Url::parse(DEFAULT_INDEX_URL).unwrap()
}

#[test]
fn the_default_index_url_is_accepted() {
    assert_eq!(index_url(DEFAULT_INDEX_URL).unwrap(), index());
    assert!(index_url("  https://themes.example.org/repo/index.json ").is_ok());
}

#[test]
fn index_urls_must_be_https_on_a_public_name() {
    for bad in [
        "http://themes.example.org/index.json",
        "https://user:pw@themes.example.org/index.json",
        "https://127.0.0.1/index.json",
        "https://192.168.1.5/index.json",
        "https://[::1]/index.json",
        "https://localhost/index.json",
        "https://themes/index.json",
        "https://printer.local/index.json",
        "https://nas.internal/index.json",
        "https://themes.example.org:8443/index.json",
        "https://themes.example.org/index.json?token=1",
        "https://themes.example.org/index.json#top",
        "ftp://themes.example.org/index.json",
        "file:///C:/themes/index.json",
        "not a url",
        "",
    ] {
        assert!(index_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn theme_files_resolve_only_inside_the_index_folder() {
    let ok = entry_url(&index(), "ember.json").unwrap();
    assert_eq!(
        ok.as_str(),
        "https://raw.githubusercontent.com/m72b/GameLobbies/main/themes/ember.json"
    );
    assert_eq!(
        entry_url(&index(), "Style.CSS").unwrap().path(),
        "/m72b/GameLobbies/main/themes/Style.CSS"
    );
    for bad in [
        "../secret.json",
        "..%2Fsecret.json",
        "sub/ember.json",
        "sub\\ember.json",
        "/ember.json",
        "//evil.example/ember.json",
        "https://evil.example/ember.json",
        "ember.json?x=1",
        "ember.json#x",
        "ember.txt",
        "ember",
        "a..b.json",
        ".hidden.json",
        "",
        "ember json.json",
    ] {
        assert!(entry_url(&index(), bad).is_err(), "{bad}");
    }
}

#[test]
fn an_index_of_the_repo_folder_lists_its_themes() {
    let entries = parse_index(&index(), include_str!("../../themes/index.json")).unwrap();
    assert!(entries.len() >= 5);
    assert!(entries.iter().all(|e| e
        .url
        .as_str()
        .starts_with("https://raw.githubusercontent.com/m72b/GameLobbies/main/themes/")));
    assert!(entries.iter().all(|e| !e.name.is_empty()));
}

#[test]
fn every_listed_theme_file_is_a_valid_theme_with_readable_colours() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../themes");
    let entries = parse_index(&index(), include_str!("../../themes/index.json")).unwrap();
    for entry in entries {
        let body = std::fs::read_to_string(dir.join(&entry.file))
            .unwrap_or_else(|e| panic!("{} is listed but missing: {e}", entry.file));
        let theme = parse_theme(entry.url.path(), &body).unwrap();
        assert_eq!(theme.name, entry.name, "{}", entry.file);
        let raw: Value = serde_json::from_str(&body).unwrap();
        for key in ["bg", "surface", "surface2", "accent", "text", "muted"] {
            assert!(raw[key].is_string(), "{} lacks {key}", entry.file);
        }
        assert!(contrast(&theme.text, &theme.bg) >= 7.0, "{}", entry.file);
        assert!(contrast(&theme.muted, &theme.bg) >= 4.5, "{}", entry.file);
        assert!(
            contrast(&theme.muted, &theme.surface2) >= 4.5,
            "{}",
            entry.file
        );
        assert!(contrast("#0f1410", &theme.accent) >= 4.5, "{}", entry.file);
    }
}

fn contrast(a: &str, b: &str) -> f64 {
    fn luminance(hex: &str) -> f64 {
        let channel = |i: usize| {
            let v = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
    }
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn parse_index_cleans_text_and_skips_bad_entries() {
    let body = serde_json::json!({
        "version": 1,
        "unknown": "ignored",
        "themes": [
            { "name": "  Good\u{202e}Theme\n", "author": "Me", "description": "Short.", "file": "good.json" },
            { "name": "Duplicate", "file": "GOOD.json" },
            { "name": "Escapes", "file": "../x.json" },
            { "name": "Elsewhere", "file": "https://evil.example/t.json" },
            { "name": "", "file": "noname.json" },
            { "file": "nameless.json" },
            { "name": "No file" },
            { "name": "Stylesheet", "file": "plain.css" },
            "text",
            7,
            { "name": "x".repeat(200), "description": "d".repeat(900), "file": "long.json" }
        ]
    })
    .to_string();
    let entries = parse_index(&index(), &body).unwrap();
    let files: Vec<&str> = entries.iter().map(|e| e.file.as_str()).collect();
    assert_eq!(files, ["good.json", "plain.css", "long.json"]);
    assert_eq!(entries[0].name, "GoodTheme");
    assert_eq!(entries[0].author, "Me");
    assert_eq!(entries[1].author, "");
    assert_eq!(entries[2].name.chars().count(), 60);
    assert_eq!(entries[2].description.chars().count(), 200);
}

#[test]
fn parse_index_checks_version_and_shape() {
    for bad in [
        "not json",
        "[]",
        "{}",
        r#"{"themes":[]}"#,
        r#"{"version":"1","themes":[]}"#,
        r#"{"version":0,"themes":[]}"#,
        r#"{"version":1}"#,
        r#"{"version":1,"themes":{}}"#,
    ] {
        assert!(parse_index(&index(), bad).is_err(), "{bad}");
    }
    let newer = parse_index(&index(), r#"{"version":2,"themes":[]}"#).unwrap_err();
    assert!(newer.to_string().contains("newer"));
    assert!(parse_index(&index(), r#"{"version":1,"themes":[]}"#)
        .unwrap()
        .is_empty());
}

#[test]
fn parse_index_keeps_at_most_forty_themes() {
    let themes: Vec<Value> = (0..100)
        .map(|i| serde_json::json!({ "name": format!("T{i}"), "file": format!("t{i}.json") }))
        .collect();
    let body = serde_json::json!({ "version": 1, "themes": themes }).to_string();
    assert_eq!(parse_index(&index(), &body).unwrap().len(), MAX_ENTRIES);
}

#[tokio::test]
async fn listing_and_loading_refuse_unsafe_index_urls_before_any_request() {
    assert!(list(Some("http://themes.example.org/index.json"))
        .await
        .is_err());
    assert!(list(Some("https://127.0.0.1/index.json")).await.is_err());
    assert!(load("https://localhost/index.json", "ember.json")
        .await
        .is_err());
}
