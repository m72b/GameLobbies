use super::*;
use crate::types::GamePatch;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("game-lobby-shots-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn library(ids: &[&str]) -> Db {
    let db = Db::memory().unwrap();
    for id in ids {
        db::save_game(
            &db.lock(),
            &GamePatch {
                title: Some(format!("Game {id}")),
                store: Some("Custom".into()),
                ..GamePatch::new(*id)
            },
        )
        .unwrap();
    }
    db
}

fn encode(width: u32, height: u32, seed: u8, format: image::ImageFormat) -> Vec<u8> {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, seed])
    }));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), format)
        .unwrap();
    out
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn files_in(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for dir in std::fs::read_dir(root).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(dir.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            out.push(format!(
                "{}/{}",
                dir.file_name().to_string_lossy(),
                file.file_name().to_string_lossy()
            ));
        }
    }
    out.sort();
    out
}

#[test]
fn pictures_are_added_deduplicated_listed_and_removed() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["g1", "g2"]);
    let a = write(&src.0, "a.png", &encode(40, 20, 1, image::ImageFormat::Png));
    let b = write(
        &src.0,
        "b.jpg",
        &encode(30, 30, 2, image::ImageFormat::Jpeg),
    );
    let original_a = std::fs::read(&a).unwrap();

    let r = add_files(&db, &root.0, "g1", &[a.clone(), b.clone()], "user").unwrap();
    assert_eq!((r.added, r.duplicates, r.errors.len()), (2, 0, 0));
    assert_eq!(r.screenshots.len(), 2);
    assert!(r.screenshots[0].src.ends_with(".jpg"));
    assert_eq!((r.screenshots[1].width, r.screenshots[1].height), (40, 20));
    assert!(r
        .screenshots
        .iter()
        .all(|s| s.src.starts_with(SHOT_PREFIX) && s.source == "user"));
    let dir = dir_for("g1");
    assert!(r
        .screenshots
        .iter()
        .all(|s| s.src.starts_with(&format!("{SHOT_PREFIX}{dir}/"))));
    assert_eq!(std::fs::read(&a).unwrap(), original_a);

    let copy = write(&src.0, "copy of a.png", &original_a);
    let r = add_files(&db, &root.0, "g1", &[copy], "user").unwrap();
    assert_eq!((r.added, r.duplicates), (0, 1));
    let r = add_files(&db, &root.0, "g2", std::slice::from_ref(&a), "user").unwrap();
    assert_eq!(r.added, 1);
    assert_eq!(files_in(&root.0).len(), 3);

    let first = list(&db.lock(), &root.0, "g1").unwrap()[0].clone();
    assert_eq!(
        remove(&db.lock(), &first.id).unwrap().as_deref(),
        Some("g1")
    );
    assert_eq!(remove(&db.lock(), &first.id).unwrap(), None);
    assert_eq!(sweep_files(&db.lock(), &root.0).unwrap(), 1);
    assert_eq!(list(&db.lock(), &root.0, "g1").unwrap().len(), 1);
    assert_eq!(files_in(&root.0).len(), 2);
    assert!(a.exists() && b.exists(), "originals are never removed");
}

#[test]
fn missing_files_are_flagged_and_restored_by_adding_again() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["g1"]);
    let a = write(&src.0, "a.png", &encode(8, 4, 1, image::ImageFormat::Png));
    let b = write(&src.0, "b.png", &encode(8, 4, 2, image::ImageFormat::Png));
    add_files(&db, &root.0, "g1", &[a.clone(), b.clone()], "steam").unwrap();
    let listed = list(&db.lock(), &root.0, "g1").unwrap();
    assert!(listed.iter().all(|s| !s.missing));
    let gone = listed
        .iter()
        .find(|s| {
            s.src
                .contains(&prepare(std::fs::read(&a).unwrap()).unwrap().hash)
        })
        .unwrap()
        .clone();
    let (dir, file) = valid_relative(&gone.src[SHOT_PREFIX.len()..]).unwrap();
    std::fs::remove_file(root.0.join(dir).join(file)).unwrap();
    let listed = list(&db.lock(), &root.0, "g1").unwrap();
    assert_eq!(listed.len(), 2, "the row is kept, not deleted");
    assert_eq!(
        listed
            .iter()
            .filter(|s| s.missing)
            .map(|s| s.id.clone())
            .collect::<Vec<_>>(),
        vec![gone.id.clone()]
    );
    let r = add_files(&db, &root.0, "g1", &[a.clone(), b.clone()], "steam").unwrap();
    assert_eq!((r.added, r.duplicates, r.restored), (0, 1, 1));
    assert!(r.screenshots.iter().all(|s| !s.missing));
    assert_eq!(
        std::fs::read(root.0.join(dir).join(file)).unwrap(),
        std::fs::read(&a).unwrap()
    );
    assert!(r.screenshots.iter().any(|s| s.id == gone.id));
}

#[test]
fn bmp_becomes_png_and_gif_webp_are_kept() {
    let bmp = encode(12, 7, 3, image::ImageFormat::Bmp);
    assert!(bmp.starts_with(b"BM"));
    let p = prepare(bmp.clone()).unwrap();
    assert_eq!((p.ext, p.width, p.height), ("png", 12, 7));
    assert!(p.bytes.starts_with(b"\x89PNG"));
    assert_eq!(p.hash, hex(&Sha256::digest(&bmp))[..32]);
    let webp = encode(9, 5, 4, image::ImageFormat::WebP);
    let p = prepare(webp.clone()).unwrap();
    assert_eq!(
        (p.ext, p.width, p.height, p.bytes == webp),
        ("webp", 9, 5, true)
    );
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[0x40, 0x01, 0xF0, 0x00, 0, 0, 0]);
    let p = prepare(gif).unwrap();
    assert_eq!((p.ext, p.width, p.height), ("gif", 320, 240));
}

#[test]
fn non_images_oversize_files_and_links_are_refused() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["g1"]);
    let text = write(&src.0, "notes.png", b"hello, not an image at all");
    let html = write(&src.0, "x.jpg", b"<html><script>alert(1)</script></html>");
    let truncated = write(&src.0, "t.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    let missing = src.0.join("missing.png");
    let r = add_files(
        &db,
        &root.0,
        "g1",
        &[text, html, truncated, missing],
        "user",
    )
    .unwrap();
    assert_eq!((r.added, r.errors.len()), (0, 4));
    assert!(files_in(&root.0).is_empty());
    let big = write(&src.0, "big.png", &encode(8, 8, 1, image::ImageFormat::Png));
    assert!(read_source(&big, 10)
        .unwrap_err()
        .to_string()
        .contains("larger"));
    assert!(add_files(&db, &root.0, "ghost", &[big], "user").is_err());
    assert!(read_source(&src.0, MAX_SCREENSHOT_BYTES).is_err());
}

#[cfg(windows)]
#[test]
fn symlinked_sources_are_refused_when_links_can_be_made() {
    let src = TempDir::new();
    let real = write(
        &src.0,
        "real.png",
        &encode(4, 4, 1, image::ImageFormat::Png),
    );
    let link = src.0.join("link.png");
    if std::os::windows::fs::symlink_file(&real, &link).is_ok() {
        assert!(read_source(&link, MAX_SCREENSHOT_BYTES).is_err());
    }
}

#[test]
fn only_exact_names_are_served() {
    let root = Path::new("shots");
    let dir = dir_for("g1");
    let file = format!("{}.png", "a".repeat(32));
    assert_eq!(
        resolve_request(root, &format!("/{dir}/{file}")),
        Some(root.join(&dir).join(&file))
    );
    for bad in [
        format!("/{dir}/../{file}"),
        format!("/../{dir}/{file}"),
        format!("/{dir}%2F..%2F{file}"),
        format!("/{dir}/{file}/x"),
        format!("/{dir}"),
        format!("/{file}"),
        format!("/{dir}/{}.exe", "a".repeat(32)),
        format!("/{dir}/{}.PNG", "a".repeat(32)),
        format!("/{dir}/{}.png", "a".repeat(31)),
        format!("/{}/{file}", "g".repeat(16)),
        "/..%5C..%5Clibrary.sqlite".to_string(),
        "/".to_string(),
        String::new(),
    ] {
        assert_eq!(resolve_request(root, &bad), None, "{bad}");
    }
}

#[test]
fn steam_screenshots_are_found_read_only_and_imported_once() {
    let steam = TempDir::new();
    let root = TempDir::new();
    let shots = steam
        .0
        .join("userdata")
        .join("12345")
        .join("760")
        .join("remote")
        .join("620")
        .join("screenshots");
    std::fs::create_dir_all(shots.join("thumbnails")).unwrap();
    let one = write(
        &shots,
        "20240101_1.jpg",
        &encode(16, 9, 1, image::ImageFormat::Jpeg),
    );
    write(
        &shots,
        "20240102_1.jpg",
        &encode(16, 9, 2, image::ImageFormat::Jpeg),
    );
    write(&shots, "notes.txt", b"x");
    write(
        &shots.join("thumbnails"),
        "20240101_1.jpg",
        &encode(4, 2, 1, image::ImageFormat::Jpeg),
    );
    let other = steam
        .0
        .join("userdata")
        .join("12345")
        .join("760")
        .join("remote")
        .join("440")
        .join("screenshots");
    std::fs::create_dir_all(&other).unwrap();
    write(&other, "x.jpg", &encode(4, 4, 9, image::ImageFormat::Jpeg));
    let anon = steam
        .0
        .join("userdata")
        .join("anonymous")
        .join("760")
        .join("remote")
        .join("620")
        .join("screenshots");
    std::fs::create_dir_all(&anon).unwrap();
    write(&anon, "y.jpg", &encode(4, 4, 8, image::ImageFormat::Jpeg));

    let found = steam_screenshot_files(std::slice::from_ref(&steam.0), "620");
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|p| p.parent() == Some(shots.as_path())));
    assert!(steam_screenshot_files(std::slice::from_ref(&steam.0), "62/../440").is_empty());
    assert!(steam_screenshot_files(std::slice::from_ref(&steam.0), "").is_empty());

    let db = library(&["g1"]);
    let before = std::fs::read(&one).unwrap();
    let r = add_files(&db, &root.0, "g1", &found, "steam").unwrap();
    assert_eq!(r.added, 2);
    assert!(r.screenshots.iter().all(|s| s.source == "steam"));
    let r = add_files(&db, &root.0, "g1", &found, "steam").unwrap();
    assert_eq!((r.added, r.duplicates), (0, 2));
    assert_eq!(
        std::fs::read(&one).unwrap(),
        before,
        "Steam's files are only read"
    );
    assert_eq!(
        std::fs::read_dir(&shots).unwrap().count(),
        4,
        "nothing written into Steam's folder"
    );
}

#[test]
fn deleting_and_merging_games_keep_files_consistent() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["keep", "dupe", "gone"]);
    let shared = write(
        &src.0,
        "shared.png",
        &encode(5, 5, 1, image::ImageFormat::Png),
    );
    let only = write(
        &src.0,
        "only.png",
        &encode(6, 6, 2, image::ImageFormat::Png),
    );
    add_files(&db, &root.0, "keep", std::slice::from_ref(&shared), "user").unwrap();
    add_files(
        &db,
        &root.0,
        "dupe",
        &[shared.clone(), only.clone()],
        "user",
    )
    .unwrap();
    add_files(&db, &root.0, "gone", std::slice::from_ref(&only), "user").unwrap();
    assert_eq!(files_in(&root.0).len(), 4);

    db::merge_games(&mut db.lock(), "keep", "dupe").unwrap();
    let kept = list(&db.lock(), &root.0, "keep").unwrap();
    assert_eq!(kept.len(), 2, "the duplicate picture is kept once");
    assert_eq!(list(&db.lock(), &root.0, "dupe").unwrap().len(), 1);
    sweep_files(&db.lock(), &root.0).unwrap();
    for shot in &kept {
        let (dir, file) = valid_relative(&shot.src[SHOT_PREFIX.len()..]).unwrap();
        assert!(root.0.join(dir).join(file).is_file());
    }
    assert_eq!(files_in(&root.0).len(), 4);

    db::remove_game(&db.lock(), "gone").unwrap();
    assert!(list(&db.lock(), &root.0, "gone").unwrap().is_empty());
    assert_eq!(sweep_files(&db.lock(), &root.0).unwrap(), 1);
    assert_eq!(files_in(&root.0).len(), 3);
    db::remove_game(&db.lock(), "keep").unwrap();
    assert!(list(&db.lock(), &root.0, "dupe").unwrap().is_empty());
    assert_eq!(sweep_files(&db.lock(), &root.0).unwrap(), 3);
    assert_eq!(files_in(&root.0).len(), 0);
}

#[test]
fn games_with_screenshots_survive_scans() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = Db::memory().unwrap();
    let route = crate::types::GameRoute {
        source_id: "steam".into(),
        store: "Steam".into(),
        app_id: Some("1".into()),
        launch_target: "steam://run/1".into(),
        installed: Some(true),
        install_states: Some([("steam-installed".to_string(), true)].into()),
        ..Default::default()
    };
    let game = crate::types::Game {
        id: "steam:1".into(),
        title: "One".into(),
        store: "Steam".into(),
        routes: vec![route.clone()],
        ..Default::default()
    };
    db::upsert_imported_games(&mut db.lock(), &[game]).unwrap();
    let shot = write(&src.0, "s.png", &encode(5, 5, 1, image::ImageFormat::Png));
    add_files(&db, &root.0, "steam:1", &[shot], "user").unwrap();
    let other = crate::types::Game {
        id: "steam:2".into(),
        title: "Two".into(),
        store: "Steam".into(),
        routes: vec![crate::types::GameRoute {
            app_id: Some("2".into()),
            launch_target: "steam://run/2".into(),
            ..route
        }],
        ..Default::default()
    };
    db::reconcile_installed_source(&mut db.lock(), "steam-installed", &[other]).unwrap();
    assert!(db::get_game(&db.lock(), "steam:1").unwrap().is_some());
}

fn set_modified(path: &Path, secs: u64) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

fn taken(db: &Db, root: &Path, game: &str) -> Vec<Option<i64>> {
    let mut shots = list(&db.lock(), root, game).unwrap();
    shots.sort_by_key(|s| s.added_at);
    shots.into_iter().map(|s| s.taken_at).collect()
}

#[test]
fn the_date_taken_comes_from_the_name_then_the_modified_time_never_from_our_copy() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["g1"]);
    let named = write(
        &src.0,
        "20240131123456_1.png",
        &encode(8, 4, 1, image::ImageFormat::Png),
    );
    set_modified(&named, 1_600_000_000);
    let plain = write(
        &src.0,
        "plain.png",
        &encode(8, 4, 2, image::ImageFormat::Png),
    );
    set_modified(&plain, 1_600_000_000);
    let future = write(
        &src.0,
        "future.png",
        &encode(8, 4, 3, image::ImageFormat::Png),
    );
    set_modified(&future, 4_000_000_000);
    let ancient = write(
        &src.0,
        "ancient.png",
        &encode(8, 4, 4, image::ImageFormat::Png),
    );
    set_modified(&ancient, 300_000_000);
    let r = add_files(&db, &root.0, "g1", &[named, plain, future, ancient], "user").unwrap();
    assert_eq!(r.added, 4);
    let by_added = taken(&db, &root.0, "g1");
    let name_time = crate::taken::from_name("20240131123456_1.png", now_ms());
    assert!(name_time.is_some());
    assert_eq!(by_added, [name_time, Some(1_600_000_000_000), None, None]);
    for s in &r.screenshots {
        assert_ne!(s.taken_at, Some(s.added_at));
    }
    let json = serde_json::to_value(&r.screenshots).unwrap();
    let values: Vec<_> = json
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["takenAt"].clone())
        .collect();
    assert!(values.iter().any(|v| v.is_null()));
    assert!(values.iter().any(|v| v.as_i64() == Some(1_600_000_000_000)));
}

#[test]
fn adding_a_picture_again_fills_a_missing_date_and_never_overwrites_one() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["g1"]);
    let bytes = encode(8, 4, 1, image::ImageFormat::Png);
    let first = write(&src.0, "first.png", &bytes);
    set_modified(&first, 1_600_000_000);
    add_files(&db, &root.0, "g1", &[first], "user").unwrap();
    assert_eq!(taken(&db, &root.0, "g1"), [Some(1_600_000_000_000)]);
    let named = write(&src.0, "20240131123456.png", &bytes);
    let r = add_files(&db, &root.0, "g1", std::slice::from_ref(&named), "user").unwrap();
    assert_eq!(r.duplicates, 1);
    assert_eq!(taken(&db, &root.0, "g1"), [Some(1_600_000_000_000)]);
    db.lock()
        .execute("UPDATE game_screenshots SET takenAt=NULL", [])
        .unwrap();
    add_files(&db, &root.0, "g1", std::slice::from_ref(&named), "user").unwrap();
    assert_eq!(
        taken(&db, &root.0, "g1"),
        [crate::taken::from_name("20240131123456.png", now_ms())]
    );
    db.lock()
        .execute("UPDATE game_screenshots SET takenAt=NULL", [])
        .unwrap();
    for f in files_in(&root.0) {
        std::fs::remove_file(root.0.join(f)).unwrap();
    }
    let r = add_files(&db, &root.0, "g1", &[named], "user").unwrap();
    assert_eq!(r.restored, 1);
    assert!(taken(&db, &root.0, "g1")[0].is_some());
}

#[test]
fn earlier_libraries_get_the_column_and_dates_from_names_without_touching_disk() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE game_screenshots(id TEXT PRIMARY KEY,gameId TEXT NOT NULL,file TEXT NOT NULL,hash TEXT NOT NULL,width INTEGER NOT NULL,height INTEGER NOT NULL,addedAt INTEGER NOT NULL,source TEXT NOT NULL DEFAULT 'user',originalPath TEXT,UNIQUE(gameId,hash));
             INSERT INTO game_screenshots(id,gameId,file,hash,width,height,addedAt,source,originalPath) VALUES
              ('a','g','d/a.png','ha',1,1,5,'steam','\\\\offline-nas\\share\\Steam\\570\\screenshots\\20240131123456_1.jpg'),
              ('b','g','d/b.png','hb',1,1,6,'user','Z:\\Pictures\\holiday.png'),
              ('c','g','d/c.png','hc',1,1,7,'user',NULL);",
    )
    .unwrap();
    migrate(&conn).unwrap();
    let read = |id: &str| -> (Option<i64>, i64, String) {
        conn.query_row(
            "SELECT takenAt,addedAt,file FROM game_screenshots WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    let want = crate::taken::from_name("20240131123456_1.jpg", now_ms());
    assert!(want.is_some());
    assert_eq!(read("a"), (want, 5, "d/a.png".to_string()));
    assert_eq!(read("b"), (None, 6, "d/b.png".to_string()));
    assert_eq!(read("c"), (None, 7, "d/c.png".to_string()));
    conn.execute("UPDATE game_screenshots SET takenAt=42 WHERE id='a'", [])
        .unwrap();
    migrate(&conn).unwrap();
    assert_eq!(read("a").0, Some(42));
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM game_screenshots", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 3);
}

#[test]
fn the_date_taken_follows_the_row_when_games_are_linked_or_removed() {
    let src = TempDir::new();
    let root = TempDir::new();
    let db = library(&["keep", "other"]);
    let p = write(
        &src.0,
        "20240131123456_1.png",
        &encode(6, 6, 1, image::ImageFormat::Png),
    );
    add_files(&db, &root.0, "other", &[p], "user").unwrap();
    let before = taken(&db, &root.0, "other");
    assert!(before[0].is_some());
    db::merge_games(&mut db.lock(), "keep", "other").unwrap();
    assert_eq!(taken(&db, &root.0, "keep"), before);
    db::remove_game(&db.lock(), "keep").unwrap();
    assert!(taken(&db, &root.0, "keep").is_empty());
}
#[test]
fn the_cover_cache_sweep_leaves_screenshots_alone() {
    let data = TempDir::new();
    let covers = data.0.join("covers");
    let shots = data.0.join("screenshots");
    std::fs::create_dir_all(&covers).unwrap();
    let src = TempDir::new();
    let db = library(&["g1"]);
    let shot = write(&src.0, "s.png", &encode(5, 5, 1, image::ImageFormat::Png));
    add_files(&db, &shots, "g1", &[shot], "user").unwrap();
    crate::covercache::sweep(&db.lock(), &covers).unwrap();
    crate::covercache::sweep_files(&db.lock(), &covers).unwrap();
    assert_eq!(files_in(&shots).len(), 1);
    let dir = shots.join(dir_for("g1"));
    write(&dir, "keep-me.png", b"x");
    write(&shots, "README.txt", b"x");
    assert_eq!(sweep_files(&db.lock(), &shots).unwrap(), 0);
    assert!(dir.join("keep-me.png").exists() && shots.join("README.txt").exists());
}
