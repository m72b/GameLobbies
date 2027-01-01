use super::*;
use crate::db::{self, Db};
use crate::types::GamePatch;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("game-lobby-repair-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const GAMES: usize = 30;
const COVERS: usize = 600;

fn png(seed: u8) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(4 + seed as u32, 3, image::Rgb([seed, 1, 2]));
    let mut out = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn library(dir: &Path) -> PathBuf {
    let file = dir.join("library.sqlite");
    let shots = dir.join("screenshots");
    let db = Db::open(&file).unwrap();
    let conn = db.lock();
    for i in 0..GAMES {
        db::save_game(
            &conn,
            &GamePatch {
                title: Some(format!("Game {i}")),
                store: Some("Custom".into()),
                ..GamePatch::new(format!("custom:{i}"))
            },
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_metadata(gameId,igdbId,json,fetchedAt,source) VALUES(?,?,?,?,'manual')",
            rusqlite::params![format!("custom:{i}"), i as i64, "{\"name\":\"x\"}", 1],
        )
        .unwrap();
    }
    for i in 0..COVERS {
        conn.execute(
            "INSERT INTO cover_cache(url,file,fetchedAt) VALUES(?,?,?)",
            rusqlite::params![
                format!("https://images.igdb.com/igdb/image/upload/t_original/{i:08}.jpg"),
                format!("cache-{i:016x}-{i:012x}.jpg"),
                i as i64
            ],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO achievement_cache(provider,externalId,definitions,definitionsAt) VALUES('steam','570','[]',1)",
        [],
    )
    .unwrap();
    for seed in 0..3u8 {
        let picture = crate::screenshots::prepare(png(seed)).unwrap();
        crate::screenshots::store(
            &conn, &shots, "custom:1", &picture, "user", None, 1000, None,
        )
        .unwrap();
    }
    drop(conn);
    drop(db);
    file
}

fn page_size(file: &Path) -> usize {
    let bytes = std::fs::read(file).unwrap();
    match u16::from_be_bytes([bytes[16], bytes[17]]) {
        1 => 65536,
        n => n as usize,
    }
}

fn root(file: &Path, name: &str) -> u32 {
    let conn = open_source(file, false).unwrap();
    conn.query_row(
        "SELECT rootpage FROM sqlite_master WHERE name=?",
        [name],
        |r| r.get(0),
    )
    .unwrap()
}

fn smash(file: &Path, page: u32) {
    let size = page_size(file);
    let mut bytes = std::fs::read(file).unwrap();
    let start = (page as usize - 1) * size;
    bytes[start..start + size].fill(0xA5);
    std::fs::write(file, bytes).unwrap();
}

fn first_child(file: &Path, page: u32) -> u32 {
    let size = page_size(file);
    let bytes = std::fs::read(file).unwrap();
    let p = &bytes[(page as usize - 1) * size..page as usize * size];
    assert_eq!(p[0], 5, "page {page} is not an interior table page");
    let cell = u16::from_be_bytes([p[12], p[13]]) as usize;
    u32::from_be_bytes([p[cell], p[cell + 1], p[cell + 2], p[cell + 3]])
}

fn corrupt(file: &Path) {
    let leaf = first_child(file, root(file, "cover_cache"));
    let shots = root(file, "game_screenshots");
    smash(file, leaf);
    smash(file, shots);
}

fn count(file: &Path, table: &str) -> i64 {
    let conn = open_source(file, false).unwrap();
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn sha(file: &Path) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(std::fs::read(file).unwrap()))
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn quick_check_tells_healthy_from_damaged() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    assert!(quick_check(&open_source(&file, false).unwrap()).is_empty());
    corrupt(&file);
    assert!(!quick_check(&open_source(&file, false).unwrap()).is_empty());
}

#[test]
fn repair_salvages_rows_and_rebuilds_screenshots_from_files() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    let added = count(&file, "game_added");
    corrupt(&file);
    let before = sha(&file);
    let dest = dir.0.join("repaired.sqlite");
    let report = repair_library(
        &file,
        &dest,
        &RepairOptions {
            screenshots_dir: Some(dir.0.join("screenshots")),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(report.healthy(), "{:?}", report.integrity);
    assert!(!report.source_findings.is_empty());
    assert_eq!(sha(&file), before, "the source is never written");
    assert_eq!(count(&dest, "games"), GAMES as i64);
    assert_eq!(count(&dest, "game_metadata"), GAMES as i64);
    assert_eq!(count(&dest, "achievement_cache"), 1);
    let covers = report.table("cover_cache").unwrap();
    assert!(covers.damaged);
    assert!(covers.copied > 0 && covers.copied < COVERS, "{covers:?}");
    assert!(covers.unreadable > 0, "{covers:?}");
    assert_eq!(count(&dest, "cover_cache"), covers.copied as i64);
    let games = report.table("games").unwrap();
    assert_eq!(games.copied, GAMES);
    assert!(!games.damaged);
    let shots = report.table("game_screenshots").unwrap();
    assert_eq!(shots.from_files, 3, "{shots:?}");
    let conn = open_source(&dest, false).unwrap();
    let ids: Vec<String> = conn
        .prepare("SELECT DISTINCT gameId FROM game_screenshots")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(ids, vec!["custom:1".to_string()]);
    let (w, h): (i64, i64) = conn
        .query_row(
            "SELECT min(width),min(height) FROM game_screenshots",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((w, h), (4, 3));
    assert_eq!(count(&dest, "game_added"), added);
    assert!(!report.summary().is_empty());
}

#[test]
fn repair_merges_screenshot_rows_from_a_known_good_backup() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    let good = dir.0.join("good.sqlite");
    backup_to(&open_source(&file, false).unwrap(), &good).unwrap();
    let ids = |f: &Path| -> Vec<String> {
        open_source(f, false)
            .unwrap()
            .prepare("SELECT id FROM game_screenshots ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let original = ids(&file);
    corrupt(&file);
    let dest = dir.0.join("repaired.sqlite");
    let report = repair_library(
        &file,
        &dest,
        &RepairOptions {
            screenshots_dir: Some(dir.0.join("screenshots")),
            known_good: Some(good),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(report.healthy());
    let shots = report.table("game_screenshots").unwrap();
    assert_eq!((shots.from_backup, shots.from_files), (3, 0));
    assert_eq!(ids(&dest), original, "the backup keeps the original ids");
}

#[test]
fn a_finish_entry_survives_the_loss_of_its_session() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    {
        let conn = rusqlite::Connection::open(&file).unwrap();
        conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        conn.execute(
            "INSERT INTO game_completions(gameId,outcome,date,sessionId,createdAt) VALUES('custom:1','completed','2026-11-03',77,5)",
            [],
        )
        .unwrap();
    }
    let dest = dir.0.join("repaired.sqlite");
    let report = repair_library(&file, &dest, &RepairOptions::default()).unwrap();
    assert!(report.healthy());
    let conn = rusqlite::Connection::open(&dest).unwrap();
    let kept: (String, Option<i64>) = conn
        .query_row("SELECT date,sessionId FROM game_completions", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(kept, ("2026-11-03".into(), None));
}

#[test]
fn caches_can_be_dropped() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    corrupt(&file);
    let dest = dir.0.join("repaired.sqlite");
    let report = repair_library(
        &file,
        &dest,
        &RepairOptions {
            drop_caches: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(report.healthy());
    assert!(report.table("cover_cache").unwrap().dropped);
    assert_eq!(count(&dest, "cover_cache"), 0);
    assert_eq!(count(&dest, "game_metadata"), 0);
    assert_eq!(count(&dest, "achievement_cache"), 0);
    assert_eq!(count(&dest, "games"), GAMES as i64);
}

#[test]
fn the_date_taken_survives_a_repair_and_a_known_good_copy_without_it_still_merges() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    let taken = |f: &Path| -> Vec<Option<i64>> {
        open_source(f, false)
            .unwrap()
            .prepare("SELECT takenAt FROM game_screenshots ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute("UPDATE game_screenshots SET takenAt=77", [])
        .unwrap();
    let healthy = dir.0.join("healthy.sqlite");
    repair_library(&file, &healthy, &RepairOptions::default()).unwrap();
    assert_eq!(taken(&healthy), vec![Some(77); 3]);
    let good = dir.0.join("good.sqlite");
    backup_to(&open_source(&file, false).unwrap(), &good).unwrap();
    rusqlite::Connection::open(&good)
        .unwrap()
        .execute_batch("ALTER TABLE game_screenshots DROP COLUMN takenAt;")
        .unwrap();
    corrupt(&file);
    let dest = dir.0.join("repaired.sqlite");
    let report = repair_library(
        &file,
        &dest,
        &RepairOptions {
            screenshots_dir: Some(dir.0.join("screenshots")),
            known_good: Some(good),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(report.healthy());
    assert_eq!(report.table("game_screenshots").unwrap().from_backup, 3);
    assert_eq!(taken(&dest), vec![None; 3]);
}

#[test]
fn a_damaged_library_is_repaired_and_swapped_in_at_start_up() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    corrupt(&file);
    let (db, notice) = Db::open_checked(&file, Some(&dir.0.join("screenshots"))).unwrap();
    let notice = notice.expect("a notice");
    assert!(notice.replaced, "{notice:?}");
    assert!(notice.message().contains("repaired automatically"));
    let copy = notice.damaged_copy.clone().unwrap();
    let raw = notice.damaged_raw.clone().unwrap();
    assert!(copy.is_file() && raw.is_file());
    assert!(copy
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("library.sqlite.damaged-"));
    assert!(!quick_check(&open_source(&copy, false).unwrap()).is_empty());
    assert!(!quick_check(&open_source(&raw, false).unwrap()).is_empty());
    let conn = db.lock();
    assert!(integrity_check(&conn).is_empty());
    let games: i64 = conn
        .query_row("SELECT count(*) FROM games", [], |r| r.get(0))
        .unwrap();
    assert_eq!(games, GAMES as i64);
    let shots: i64 = conn
        .query_row("SELECT count(*) FROM game_screenshots", [], |r| r.get(0))
        .unwrap();
    assert_eq!(shots, 3);
    drop(conn);
    drop(db);
    assert!(!listing(&dir.0).iter().any(|n| n.contains("repaired-")));
    assert!(Db::open_checked(&file, None).unwrap().1.is_none());
}

#[test]
fn a_healthy_library_is_left_alone() {
    let dir = TempDir::new();
    let file = library(&dir.0);
    let before = sha(&file);
    let files = listing(&dir.0);
    let (conn, notice) = open_or_repair(&file, None).unwrap();
    assert!(notice.is_none());
    drop(conn);
    assert_eq!(sha(&file), before);
    assert_eq!(listing(&dir.0), files);
    let (db, notice) = Db::open_checked(&file, None).unwrap();
    assert!(notice.is_none());
    drop(db);
    assert!(listing(&dir.0)
        .iter()
        .all(|n| !n.contains("damaged") && !n.contains("repaired")));
}

#[test]
fn backups_include_what_is_still_in_the_wal() {
    let dir = TempDir::new();
    let file = dir.0.join("library.sqlite");
    let conn = Connection::open(&file).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    conn.execute_batch("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES(1),(2),(3);")
        .unwrap();
    let copied = dir.0.join("copied.sqlite");
    std::fs::copy(&file, &copied).unwrap();
    let plain = Connection::open(&copied).unwrap();
    assert!(plain
        .query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
        .is_err());
    let backup = dir.0.join("backup.sqlite");
    backup_to(&conn, &backup).unwrap();
    assert_eq!(count(&backup, "t"), 3);
    assert!(backup_to(&conn, &backup).is_err(), "never overwrites");
}

#[test]
fn ignoring_the_wal_reads_the_main_file_alone() {
    let dir = TempDir::new();
    let file = dir.0.join("library.sqlite");
    let conn = Connection::open(&file).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES(1);")
        .unwrap();
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    conn.execute("INSERT INTO t VALUES(2)", []).unwrap();
    assert_eq!(count(&file, "t"), 2);
    let main_only = open_source(&file, true).unwrap();
    let n: i64 = main_only
        .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn the_electron_library_is_copied_through_the_backup_api() {
    let dir = TempDir::new();
    let old = dir.0.join("old");
    std::fs::create_dir_all(&old).unwrap();
    let conn = Connection::open(old.join("library.sqlite")).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    conn.execute_batch("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES(1),(2);")
        .unwrap();
    let new = dir.0.join("new");
    assert!(db::copy_library_from(&old, &new).unwrap());
    assert_eq!(listing(&new), vec!["library.sqlite".to_string()]);
    assert_eq!(count(&new.join("library.sqlite"), "t"), 2);
    assert!(
        !db::copy_library_from(&old, &new).unwrap(),
        "only when missing"
    );
}

#[test]
fn file_uris_escape_special_characters() {
    assert_eq!(
        file_uri(Path::new(r"C:\a b\x?#%.sqlite"), "mode=ro"),
        "file:///C:/a b/x%3f%23%25.sqlite?mode=ro"
    );
    assert_eq!(file_uri(Path::new("/tmp/x"), ""), "file:///tmp/x");
}

#[test]
#[ignore]
fn repair_a_copy() {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let source = var("GL_REPAIR_SOURCE").expect("GL_REPAIR_SOURCE");
    let dest = var("GL_REPAIR_DEST").expect("GL_REPAIR_DEST");
    let options = RepairOptions {
        ignore_wal: std::env::var("GL_REPAIR_IGNORE_WAL").is_ok_and(|v| v == "1"),
        drop_caches: std::env::var("GL_REPAIR_DROP_CACHES").is_ok_and(|v| v == "1"),
        screenshots_dir: var("GL_REPAIR_SHOTS"),
        known_good: var("GL_REPAIR_GOOD"),
    };
    let report = repair_library(&source, &dest, &options).unwrap();
    println!("source findings: {}", report.source_findings.len());
    for t in &report.tables {
        println!("{t:?}");
    }
    println!("integrity: {:?}", report.integrity);
}

#[test]
fn a_salvaged_retroachievements_choice_needs_a_known_game_or_linked_entry() {
    use rusqlite::types::Value as V;
    let names: Vec<String> = ["gameId", "status", "candidates"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let row = |game: &str, status: &str, candidates: &str| {
        vec![
            V::Text(game.into()),
            V::Text(status.into()),
            V::Text(candidates.into()),
        ]
    };
    let known: HashSet<String> = ["a".to_string(), "parked".to_string()].into();
    assert!(plausible(
        "retro_match",
        &names,
        &row("a", "matched", "[]"),
        &known
    ));
    assert!(plausible(
        "retro_match",
        &names,
        &row("parked", "removed", "[]"),
        &known
    ));
    assert!(!plausible(
        "retro_match",
        &names,
        &row("ghost", "matched", "[]"),
        &known
    ));
    assert!(!plausible(
        "retro_match",
        &names,
        &row("a", "weird", "[]"),
        &known
    ));
    assert!(!plausible(
        "retro_match",
        &names,
        &row("a", "ambiguous", "x"),
        &known
    ));
    for cache in [
        "retro_game_list",
        "retro_game",
        "retro_game_hash",
        "retro_rom_hash",
        "retro_overview",
    ] {
        assert!(CACHE_TABLES.contains(&cache), "{cache}");
    }
    assert!(!CACHE_TABLES.contains(&"retro_match"));
    assert!(!CACHE_TABLES.contains(&"achievement_announced"));
}
