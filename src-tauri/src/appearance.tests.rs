use super::*;
use image::{Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::{json, Map};
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("game-lobby-look-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
    let path = dir.join(name);
    RgbImage::from_pixel(width, height, Rgb([200, 40, 40]))
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    path
}

fn files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn library() -> db::Db {
    db::Db::memory().unwrap()
}

#[test]
fn a_wallpaper_is_copied_and_the_original_is_left_alone() {
    let dir = TempDir::new();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "My picture.PNG", 64, 32);
    let before = std::fs::read(&source).unwrap();
    let name = import_wallpaper(&covers, &source).unwrap();
    assert!(wallpaper_name_ok(&name), "{name}");
    assert_eq!(files(&covers), std::slice::from_ref(&name));
    assert_eq!(std::fs::read(&source).unwrap(), before);
    let copy = image::open(covers.join(&name)).unwrap();
    assert_eq!((copy.width(), copy.height()), (64, 32));
}

#[test]
fn a_large_wallpaper_is_scaled_down_and_keeps_its_shape() {
    let dir = TempDir::new();
    let covers = dir.path().join("covers");
    let name = import_wallpaper(&covers, &png(dir.path(), "wide.png", 7680, 1080)).unwrap();
    let copy = image::open(covers.join(name)).unwrap();
    assert_eq!((copy.width(), copy.height()), (3840, 540));
}

#[test]
fn see_through_pictures_stay_see_through() {
    let dir = TempDir::new();
    let path = dir.path().join("glass.png");
    RgbaImage::from_pixel(8, 8, Rgba([1, 2, 3, 90]))
        .save(&path)
        .unwrap();
    let name = import_wallpaper(dir.path(), &path).unwrap();
    assert!(name.ends_with(".png"));
}

#[test]
fn files_that_are_not_usable_pictures_are_refused_and_leave_nothing_behind() {
    let dir = TempDir::new();
    let covers = dir.path().join("covers");
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let real = std::fs::read(png(dir.path(), "real.png", 16, 16)).unwrap();
    for source in [
        write("program.png", b"MZ\x90\x00 not a picture"),
        write("page.jpg", b"<html></html>"),
        write("cut.png", &real[..40]),
        write("picture.gif", b"GIF89a\x01\x00\x01\x00\x00\x00\x00;"),
        write("picture.exe", &real),
        dir.path().join("missing.png"),
        dir.path().to_path_buf(),
    ] {
        assert!(import_wallpaper(&covers, &source).is_err(), "{source:?}");
    }
    assert!(files(&covers).is_empty());
}

#[test]
fn oversized_files_and_pictures_are_refused() {
    let dir = TempDir::new();
    let covers = dir.path().join("covers");
    let big = dir.path().join("big.png");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    let error = import_wallpaper(&covers, &big).unwrap_err().to_string();
    assert!(error.contains("20 MB"), "{error}");
    let long = png(dir.path(), "long.png", MAX_SOURCE_DIMENSION + 1, 1);
    assert!(import_wallpaper(&covers, &long).is_err());
    assert!(files(&covers).is_empty());
}

#[test]
fn only_wallpaper_names_are_accepted() {
    let id = "0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11";
    assert!(wallpaper_name_ok(&format!("wallpaper-{id}.jpg")));
    for bad in [
        String::new(),
        format!("wallpaper-{id}.gif"),
        format!("wallpaper-{id}.jpg\n"),
        format!("..\\wallpaper-{id}.jpg"),
        format!("covers/wallpaper-{id}.jpg"),
        format!("cover-{id}.jpg"),
        "wallpaper-1.jpg".into(),
    ] {
        assert!(!wallpaper_name_ok(&bad), "{bad:?}");
    }
}

#[test]
fn choosing_again_replaces_the_old_copy_and_removing_goes_back_to_the_theme() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let source = png(dir.path(), "a.png", 16, 16);
    let covers = dir.path().join("covers");
    let first = import_wallpaper(&covers, &source).unwrap();
    use_wallpaper(&conn, &covers, &first).unwrap();
    let second = import_wallpaper(&covers, &source).unwrap();
    let saved = use_wallpaper(&conn, &covers, &second).unwrap();
    assert_eq!(saved.background.kind, "image");
    assert_eq!(saved.background.image, second);
    assert_eq!(files(&covers), [second]);
    let removed = remove_wallpaper(&conn, &covers).unwrap();
    assert_eq!(removed.background.kind, "theme");
    assert_eq!(removed.background.image, "");
    assert!(files(&covers).is_empty());
}

#[test]
fn a_setting_that_cannot_be_saved_keeps_the_old_wallpaper() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let first = import_wallpaper(&covers, &source).unwrap();
    use_wallpaper(&conn, &covers, &first).unwrap();
    conn.execute_batch("PRAGMA query_only=1").unwrap();
    let second = import_wallpaper(&covers, &source).unwrap();
    assert!(use_wallpaper(&conn, &covers, &second).is_err());
    conn.execute_batch("PRAGMA query_only=0").unwrap();
    assert_eq!(files(&covers), std::slice::from_ref(&first));
    assert_eq!(db::get_settings(&conn).unwrap().background.image, first);
}

#[test]
fn a_restored_backup_keeps_the_wallpaper_of_this_pc() {
    let dir = TempDir::new();
    let db = library();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let name = import_wallpaper(&covers, &source).unwrap();
    let mut conn = db.lock();
    let mut settings = use_wallpaper(&conn, &covers, &name).unwrap();
    settings.background.image = "wallpaper-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.jpg".into();
    settings.background.dim = 70;
    let backup =
        crate::validation::backup(&serde_json::json!({ "games": [], "settings": settings }))
            .unwrap();
    db::restore_backup(&mut conn, &backup).unwrap();
    let background = db::get_settings(&conn).unwrap().background;
    assert_eq!((background.image, background.dim), (name, 70));
}

#[test]
fn a_logo_is_a_fresh_smaller_copy_with_its_own_name() {
    let dir = TempDir::new();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "My logo.PNG", 3000, 1500);
    let before = std::fs::read(&source).unwrap();
    let name = import_logo(&covers, &source).unwrap();
    assert!(logo_name_ok(&name) && !wallpaper_name_ok(&name), "{name}");
    assert_eq!(files(&covers), std::slice::from_ref(&name));
    assert_eq!(std::fs::read(&source).unwrap(), before);
    let copy = image::open(covers.join(&name)).unwrap();
    assert_eq!((copy.width(), copy.height()), (1024, 512));
    let small = import_logo(&covers, &png(dir.path(), "small.png", 40, 30)).unwrap();
    let copy = image::open(covers.join(small)).unwrap();
    assert_eq!((copy.width(), copy.height()), (40, 30));
}

#[test]
fn a_failed_logo_import_leaves_everything_as_it_was() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let covers = dir.path().join("covers");
    let first = import_logo(&covers, &png(dir.path(), "a.png", 16, 16)).unwrap();
    let before = use_logo(&conn, &covers, &first).unwrap();
    let bad = dir.path().join("program.png");
    std::fs::write(&bad, b"MZ\x90\x00 not a picture").unwrap();
    for source in [bad, dir.path().join("missing.png")] {
        assert!(import_logo(&covers, &source).is_err());
    }
    let big = dir.path().join("big.png");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert!(import_logo(&covers, &big).is_err());
    assert_eq!(files(&covers), std::slice::from_ref(&first));
    assert_eq!(db::get_settings(&conn).unwrap().logo, before.logo);
}

#[test]
fn only_logo_names_are_accepted() {
    let id = "0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11";
    assert!(logo_name_ok(&format!("logo-{id}.webp")));
    for bad in [
        String::new(),
        format!("wallpaper-{id}.png"),
        format!("logo-{id}.gif"),
        format!("logo-{id}.png\n"),
        format!("x\\logo-{id}.png"),
        format!("covers/logo-{id}.png"),
        format!("logo-{id}.png.exe"),
        "logo-1.png".into(),
    ] {
        assert!(!logo_name_ok(&bad), "{bad:?}");
    }
}

#[test]
fn replacing_and_removing_a_logo_delete_only_the_old_logo_file() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let wallpaper = import_wallpaper(&covers, &source).unwrap();
    use_wallpaper(&conn, &covers, &wallpaper).unwrap();
    let other = covers.join("cache-1234-abcd.jpg");
    std::fs::write(&other, b"x").unwrap();
    let first = import_logo(&covers, &source).unwrap();
    use_logo(&conn, &covers, &first).unwrap();
    let second = import_logo(&covers, &source).unwrap();
    let saved = use_logo(&conn, &covers, &second).unwrap();
    assert_eq!(
        (saved.logo.kind.as_str(), saved.logo.image.as_str()),
        ("image", second.as_str())
    );
    let mut expected = vec![
        wallpaper.clone(),
        second.clone(),
        "cache-1234-abcd.jpg".to_string(),
    ];
    expected.sort();
    let mut found = files(&covers);
    found.sort();
    assert_eq!(found, expected);
    let removed = remove_logo(&conn, &covers).unwrap();
    assert_eq!(removed.logo.kind, "accent");
    assert_eq!(removed.logo.image, "");
    assert_eq!(removed.background.image, wallpaper);
    assert!(covers.join(&wallpaper).is_file() && other.is_file());
    assert!(!covers.join(&second).exists());
}

#[test]
fn removing_a_logo_keeps_a_color_choice() {
    let db = library();
    let conn = db.lock();
    let dir = TempDir::new();
    let mut patch = Map::new();
    patch.insert(
        "logo".into(),
        json!({ "kind": "gradient", "color": "#102030", "color2": "#405060", "angle": 10, "image": "" }),
    );
    db::put_settings(&conn, patch).unwrap();
    let removed = remove_logo(&conn, dir.path()).unwrap();
    assert_eq!(removed.logo.kind, "gradient");
    assert_eq!(removed.logo.color, "#102030");
}

#[test]
fn wallpaper_and_logo_never_touch_each_others_file() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let logo = import_logo(&covers, &source).unwrap();
    use_logo(&conn, &covers, &logo).unwrap();
    let wallpaper = import_wallpaper(&covers, &source).unwrap();
    use_wallpaper(&conn, &covers, &wallpaper).unwrap();
    remove_wallpaper(&conn, &covers).unwrap();
    assert_eq!(files(&covers), std::slice::from_ref(&logo));
    let again = import_wallpaper(&covers, &source).unwrap();
    use_wallpaper(&conn, &covers, &again).unwrap();
    remove_logo(&conn, &covers).unwrap();
    assert_eq!(files(&covers), std::slice::from_ref(&again));
    delete_picture(&covers, &again, Picture::Logo);
    delete_picture(
        &covers,
        "logo-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.png",
        Picture::Wallpaper,
    );
    assert_eq!(files(&covers), std::slice::from_ref(&again));
}

#[test]
fn a_setting_that_cannot_be_saved_keeps_the_old_logo() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let first = import_logo(&covers, &source).unwrap();
    use_logo(&conn, &covers, &first).unwrap();
    conn.execute_batch("PRAGMA query_only=1").unwrap();
    let second = import_logo(&covers, &source).unwrap();
    assert!(use_logo(&conn, &covers, &second).is_err());
    conn.execute_batch("PRAGMA query_only=0").unwrap();
    assert_eq!(files(&covers), std::slice::from_ref(&first));
    assert_eq!(db::get_settings(&conn).unwrap().logo.image, first);
}

#[test]
fn a_saved_or_restored_setting_cannot_change_the_logo_file() {
    let dir = TempDir::new();
    let db = library();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let name = import_logo(&covers, &source).unwrap();
    let mut conn = db.lock();
    let mut settings = use_logo(&conn, &covers, &name).unwrap();
    settings.logo.image = "logo-0b6c3a52-6d0e-4f0c-9c55-0f6f2d8f2a11.jpg".into();
    settings.logo.angle = 200;
    let mut patch = crate::validation::settings_patch(&json!({ "logo": settings.logo })).unwrap();
    keep_pictures(&conn, &mut patch).unwrap();
    let saved = db::put_settings(&conn, patch).unwrap();
    assert_eq!(
        (saved.logo.image.as_str(), saved.logo.angle),
        (name.as_str(), 200)
    );
    settings.logo.angle = 70;
    let backup = crate::validation::backup(&json!({ "games": [], "settings": settings })).unwrap();
    db::restore_backup(&mut conn, &backup).unwrap();
    let logo = db::get_settings(&conn).unwrap().logo;
    assert_eq!((logo.image, logo.angle), (name, 70));
}

#[test]
fn an_old_backup_without_a_logo_still_restores() {
    let dir = TempDir::new();
    let db = library();
    let covers = dir.path().join("covers");
    let name = import_logo(&covers, &png(dir.path(), "a.png", 16, 16)).unwrap();
    let mut conn = db.lock();
    use_logo(&conn, &covers, &name).unwrap();
    let mut old = serde_json::to_value(Settings::default()).unwrap();
    old.as_object_mut().unwrap().remove("logo");
    let backup = crate::validation::backup(&json!({ "games": [], "settings": old })).unwrap();
    db::restore_backup(&mut conn, &backup).unwrap();
    let logo = db::get_settings(&conn).unwrap().logo;
    assert_eq!(logo.kind, "accent");
    assert_eq!(logo.image, name);
}

#[test]
fn the_cover_clean_up_leaves_wallpaper_and_logo_files_alone() {
    let dir = TempDir::new();
    let db = library();
    let conn = db.lock();
    let covers = dir.path().join("covers");
    let source = png(dir.path(), "a.png", 16, 16);
    let logo = import_logo(&covers, &source).unwrap();
    let wallpaper = import_wallpaper(&covers, &source).unwrap();
    for name in [&logo, &wallpaper] {
        let file = std::fs::File::options()
            .write(true)
            .open(covers.join(name))
            .unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
    }
    crate::covercache::sweep_files(&conn, &covers).unwrap();
    crate::covercache::sweep(&conn, &covers).unwrap();
    let mut found = files(&covers);
    found.sort();
    let mut expected = vec![logo, wallpaper];
    expected.sort();
    assert_eq!(found, expected);
}
