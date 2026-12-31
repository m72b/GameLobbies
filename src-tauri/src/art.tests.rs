use super::*;
use crate::types::GameRoute;

fn game(routes: Vec<GameRoute>) -> Game {
    Game {
        id: "g".into(),
        title: "Portal".into(),
        store: "Steam".into(),
        routes,
        ..Default::default()
    }
}

fn route(source: &str, app_id: &str) -> GameRoute {
    GameRoute {
        source_id: source.into(),
        store: "Steam".into(),
        app_id: Some(app_id.into()),
        launch_target: "x".into(),
        ..Default::default()
    }
}

#[test]
fn steam_candidates_come_first_then_steamgriddb_without_duplicates() {
    let sgdb = (
        vec![
            "https://cdn2.steamgriddb.com/hero/1.png".to_string(),
            "https://cdn2.steamgriddb.com/hero/1.png".to_string(),
            "https://cdn2.steamgriddb.com/hero/2.png".to_string(),
        ],
        vec!["https://cdn2.steamgriddb.com/logo/1.png".to_string()],
    );
    let art = combine(
        &game(vec![route("epic", "abc"), route("steam", "400")]),
        Some(sgdb.clone()),
    );
    assert_eq!(
        art.hero,
        [
            "https://cdn.akamai.steamstatic.com/steam/apps/400/library_hero_2x.jpg",
            "https://cdn.akamai.steamstatic.com/steam/apps/400/library_hero.jpg",
            "https://cdn2.steamgriddb.com/hero/1.png",
            "https://cdn2.steamgriddb.com/hero/2.png"
        ]
    );
    assert_eq!(
        art.logo,
        [
            "https://cdn.akamai.steamstatic.com/steam/apps/400/logo.png",
            "https://cdn2.steamgriddb.com/logo/1.png"
        ]
    );
    let art = combine(&game(vec![route("steam", "4/../x")]), Some(sgdb));
    assert_eq!(art.hero.len(), 2);
    assert_eq!(art.logo, ["https://cdn2.steamgriddb.com/logo/1.png"]);
    assert_eq!(combine(&game(vec![]), None), GameArt::default());
}

#[test]
fn cache_entries_expire_and_follow_the_preferences() {
    let now = 1_000 * ART_TTL_MS;
    let entry = |fetched_at: i64| CachedArt {
        prefs: "k".into(),
        fetched_at,
        ..Default::default()
    };
    assert!(is_fresh(&entry(now), "k", now));
    assert!(is_fresh(&entry(now - ART_TTL_MS + 1), "k", now));
    assert!(!is_fresh(&entry(now - ART_TTL_MS), "k", now));
    assert!(!is_fresh(&entry(now), "other", now));
    assert!(is_fresh(&entry(now + 1000), "k", now));
    assert!(!is_fresh(&entry(now + 2 * FUTURE_SKEW_MS), "k", now));
}

use crate::db::Db;
use crate::types::{GamePageCustom, LogoPosition};
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("game-lobby-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

fn library() -> Db {
    let db = Db::memory().unwrap();
    db::save_game(
        &db.lock(),
        &crate::types::GamePatch::from(&game(vec![route("steam", "400")])),
    )
    .unwrap();
    db
}

#[test]
fn a_custom_choice_goes_first_and_the_rest_stay_as_fallbacks() {
    let g = game(vec![route("steam", "400")]);
    let sgdb = (
        vec![
            "https://cdn2.steamgriddb.com/hero/1.png".to_string(),
            "https://cdn2.steamgriddb.com/hero/2.png".to_string(),
        ],
        vec!["https://cdn2.steamgriddb.com/logo/1.png".to_string()],
    );
    let custom = GamePageCustom {
        hero: Some("https://cdn2.steamgriddb.com/hero/2.png".into()),
        logo: Some("lobby-cover://logo-g-1.png".into()),
        logo_position: LogoPosition::Center,
        logo_scale: 1.5,
    };
    let art = with_custom(combine(&g, Some(sgdb.clone())), custom.clone());
    assert_eq!(
        art.hero,
        [
            "https://cdn2.steamgriddb.com/hero/2.png",
            "https://cdn.akamai.steamstatic.com/steam/apps/400/library_hero_2x.jpg",
            "https://cdn.akamai.steamstatic.com/steam/apps/400/library_hero.jpg",
            "https://cdn2.steamgriddb.com/hero/1.png",
        ]
    );
    assert_eq!(
        art.logo,
        [
            "lobby-cover://logo-g-1.png",
            "https://cdn.akamai.steamstatic.com/steam/apps/400/logo.png",
            "https://cdn2.steamgriddb.com/logo/1.png",
        ]
    );
    assert_eq!(art.custom, custom);
    let plain = with_custom(combine(&g, Some(sgdb)), GamePageCustom::default());
    assert_eq!(
        plain.hero[0],
        "https://cdn.akamai.steamstatic.com/steam/apps/400/library_hero_2x.jpg"
    );
    let json = serde_json::to_value(&plain).unwrap();
    assert_eq!(
        json["custom"],
        serde_json::json!({ "logoPosition": "bottom-left", "logoScale": 1.0 })
    );
    let json = serde_json::to_value(&art).unwrap();
    assert_eq!(json["custom"]["logoPosition"], "center");
    assert_eq!(
        json["custom"]["hero"],
        "https://cdn2.steamgriddb.com/hero/2.png"
    );
}

#[test]
fn custom_images_must_be_steamgriddb_urls_or_existing_cover_files() {
    let dir = TempDir::new();
    std::fs::write(dir.0.join("hero-g-1.png"), PNG).unwrap();
    std::fs::create_dir(dir.0.join("folder.png")).unwrap();
    std::fs::write(dir.0.join("secret.txt"), b"x").unwrap();
    let ok = "https://cdn2.steamgriddb.com/hero/a.png";
    assert_eq!(resolve_image_value(ok, &dir.0).unwrap(), ok);
    assert_eq!(
        resolve_image_value(" lobby-cover://hero-g-1.png ", &dir.0).unwrap(),
        "lobby-cover://hero-g-1.png"
    );
    for bad in [
        "https://evil.example/hero.png",
        "http://cdn2.steamgriddb.com/hero/a.png",
        "https://cdn2.steamgriddb.com:444/hero/a.png",
        "https://cdn2.steamgriddb.com/hero/a.webm",
        "https://cdn.akamai.steamstatic.com/steam/apps/400/library_hero.jpg",
        "file:///C:/Windows/win.ini",
        "lobby-cover://missing.png",
        "lobby-cover://folder.png",
        "lobby-cover://secret.txt",
        "lobby-cover://../library.sqlite",
        "lobby-cover://..%2Flibrary.png",
        "lobby-cover://sub/hero-g-1.png",
        "lobby-cover://sub\\hero-g-1.png",
        "lobby-cover://C:hero-g-1.png",
        "lobby-cover://.hidden.png",
        "lobby-cover://a..png",
        "lobby-cover://CON.png",
        "lobby-cover://com1.png",
        "lobby-cover://",
        "",
    ] {
        assert!(
            resolve_image_value(bad, &dir.0).is_err(),
            "{bad} should be rejected"
        );
    }

    let db = library();
    let conn = db.lock();
    let custom = set_image(&conn, &dir.0, "g", Slot::Hero, Some(ok)).unwrap();
    assert_eq!(custom.hero.as_deref(), Some(ok));
    let custom = set_image(
        &conn,
        &dir.0,
        "g",
        Slot::Logo,
        Some("lobby-cover://hero-g-1.png"),
    )
    .unwrap();
    assert_eq!(custom.hero.as_deref(), Some(ok), "the other slot is kept");
    assert_eq!(db::page_custom(&conn, "g").unwrap(), custom);
    assert!(set_image(
        &conn,
        &dir.0,
        "g",
        Slot::Hero,
        Some("https://evil.example/x.png")
    )
    .is_err());
    assert_eq!(
        db::page_custom(&conn, "g").unwrap(),
        custom,
        "a rejected value changes nothing"
    );
    assert!(set_image(&conn, &dir.0, "ghost", Slot::Hero, Some(ok)).is_err());
    assert_eq!(
        db::page_custom(&conn, "ghost").unwrap(),
        GamePageCustom::default()
    );
    set_image(&conn, &dir.0, "g", Slot::Hero, None).unwrap();
    let custom = set_image(&conn, &dir.0, "g", Slot::Logo, None).unwrap();
    assert!(custom.is_default());
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM game_page_custom", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn logo_layout_is_validated() {
    let db = library();
    let conn = db.lock();
    let custom = set_logo_layout(&conn, "g", "top-center", 1.75).unwrap();
    assert_eq!(
        (custom.logo_position, custom.logo_scale),
        (LogoPosition::TopCenter, 1.75)
    );
    for position in ["bottom-left", "top-center", "center", "bottom-center"] {
        assert!(set_logo_layout(&conn, "g", position, 1.0).is_ok());
    }
    assert!(set_logo_layout(&conn, "g", "center", 0.5).is_ok());
    assert!(set_logo_layout(&conn, "g", "center", 2.0).is_ok());
    for (position, scale) in [
        ("left", 1.0),
        ("Center", 1.0),
        ("", 1.0),
        ("center", 0.49),
        ("center", 2.01),
        ("center", f64::NAN),
        ("center", f64::INFINITY),
        ("center", -1.0),
    ] {
        assert!(
            set_logo_layout(&conn, "g", position, scale).is_err(),
            "{position} {scale}"
        );
    }
    let stored = db::page_custom(&conn, "g").unwrap();
    assert_eq!(
        (stored.logo_position, stored.logo_scale),
        (LogoPosition::Center, 2.0)
    );
    assert!(set_logo_layout(&conn, "ghost", "center", 1.0).is_err());
}

#[test]
fn chosen_files_are_checked_and_copied_under_a_safe_new_name() {
    let src = TempDir::new();
    let covers = TempDir::new();
    let covers_dir = covers.0.join("covers");
    let png = src.0.join("Logo Final.PNG");
    std::fs::write(&png, PNG).unwrap();
    let value = import_image_file(&covers_dir, "steam:400/../x", Slot::Logo, &png).unwrap();
    let name = validation::lobby_cover_name(&value).expect("a valid lobby-cover value");
    assert!(
        name.starts_with("logo-steam_400____x-") && name.ends_with(".png"),
        "{name}"
    );
    assert_eq!(std::fs::read(covers_dir.join(name)).unwrap(), PNG);
    assert_eq!(resolve_image_value(&value, &covers_dir).unwrap(), value);

    let jpeg_named_png = src.0.join("photo.png");
    std::fs::write(&jpeg_named_png, [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]).unwrap();
    let value = import_image_file(&covers_dir, "g", Slot::Hero, &jpeg_named_png).unwrap();
    assert!(value.starts_with("lobby-cover://hero-g-") && value.ends_with(".jpg"));

    let gif_src = src.0.join("loop.GIF");
    std::fs::write(&gif_src, b"GIF89a     ;").unwrap();
    let value = import_image_file(&covers_dir, "g", Slot::Hero, &gif_src).unwrap();
    assert!(value.ends_with(".gif"), "{value}");
    assert_eq!(resolve_image_value(&value, &covers_dir).unwrap(), value);

    let long_id = "x".repeat(500);
    let value = import_image_file(&covers_dir, &long_id, Slot::Hero, &png).unwrap();
    assert!(validation::lobby_cover_name(&value).is_some());

    let text = src.0.join("notes.txt");
    std::fs::write(&text, PNG).unwrap();
    let fake = src.0.join("fake.webp");
    std::fs::write(&fake, b"<html>not an image</html>").unwrap();
    let big = src.0.join("big.png");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(MAX_IMAGE_BYTES + 1).unwrap();
    drop(file);
    for (path, message) in [
        (&text, "Choose a PNG"),
        (&fake, "not a supported image"),
        (&big, "smaller than 20 MB"),
        (&src.0.join("missing.png"), "Could not read"),
    ] {
        let e = import_image_file(&covers_dir, "g", Slot::Hero, path).unwrap_err();
        assert!(e.to_string().contains(message), "{e}");
    }
    let dir_named_png = src.0.join("dir.png");
    std::fs::create_dir(&dir_named_png).unwrap();
    assert!(import_image_file(&covers_dir, "g", Slot::Hero, &dir_named_png).is_err());
    assert_eq!(std::fs::read_dir(&covers_dir).unwrap().count(), 4);
}

#[test]
fn every_sniffed_type_is_an_accepted_page_image() {
    let samples: [&[u8]; 5] = [
        PNG,
        &[0xFF, 0xD8, 0xFF, 0xE0],
        b"RIFF\x10\0\0\0WEBPVP8 ",
        b"\0\0\0\x1cftypavif\0\0\0\0",
        b"GIF89a  ",
    ];
    let mut seen = Vec::new();
    for bytes in samples {
        let ext = crate::covercache::sniff(bytes).expect("an image");
        assert!(PAGE_IMAGE_EXTENSIONS.contains(&ext), "{ext}");
        seen.push(ext);
    }
    assert_eq!(seen, ["png", "jpg", "webp", "avif", "gif"]);
    assert_eq!(crate::covercache::sniff(b"<svg xmlns=\"x\"/>"), None);
    assert_eq!(
        crate::covercache::sniff(b"<?xml version=\"1.0\"?><svg/>"),
        None
    );
}

#[test]
fn image_formats_are_recognised_by_content() {
    assert_eq!(sniff_image(PNG), Some("png"));
    assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xDB]), Some("jpg"));
    assert_eq!(sniff_image(b"RIFF\x10\0\0\0WEBPVP8 "), Some("webp"));
    assert_eq!(sniff_image(b"\0\0\0\x1cftypavif\0\0\0\0"), Some("avif"));
    assert_eq!(sniff_image(b"\0\0\0\x1cftypmp42\0\0\0\0"), None);
    assert_eq!(sniff_image(b"GIF89a"), None);
    assert_eq!(crate::covercache::sniff(b"GIF89a  "), Some("gif"));
    assert_eq!(sniff_image(b""), None);
}
