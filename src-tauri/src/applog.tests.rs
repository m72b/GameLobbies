use super::*;

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gl-log-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn rotation_settings_are_about_one_megabyte_by_three_files() {
    assert_eq!(MAX_BYTES, 1_000_000);
    assert_eq!(MAX_FILES, 3);
    assert_eq!(
        file_path(Path::new("logs"), 0),
        Path::new("logs").join("game-lobby.log")
    );
    assert_eq!(
        file_path(Path::new("logs"), 2),
        Path::new("logs").join("game-lobby.log.2")
    );
    assert_eq!(log_dir(Path::new("data")), Path::new("data").join("logs"));
}

#[test]
fn the_log_rotates_by_size_and_keeps_only_the_newest_files() {
    let dir = temp_dir();
    let mut log = RotatingFile::open(&dir, 100, 3).unwrap();
    for i in 0..40 {
        log.write_line(&format!("line {i:02} {}", "x".repeat(20)))
            .unwrap();
    }
    assert_eq!(
        names(&dir),
        ["game-lobby.log", "game-lobby.log.1", "game-lobby.log.2"]
    );
    for n in 0..3 {
        let len = fs::metadata(file_path(&dir, n)).unwrap().len();
        assert!(len <= 100, "file {n} is {len} bytes");
    }
    let live = fs::read_to_string(file_path(&dir, 0)).unwrap();
    assert!(live.contains("line 39"));
    let all: String = (0..3)
        .map(|n| fs::read_to_string(file_path(&dir, n)).unwrap())
        .collect();
    assert!(!all.contains("line 00"));
    assert!(all.contains("line 35"));
    drop(log);
    let mut log = RotatingFile::open(&dir, 100, 3).unwrap();
    log.write_line("after restart").unwrap();
    assert!(fs::read_to_string(file_path(&dir, 0))
        .unwrap()
        .contains("after restart"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_single_file_setting_never_keeps_old_files() {
    let dir = temp_dir();
    let mut log = RotatingFile::open(&dir, 50, 1).unwrap();
    for i in 0..10 {
        log.write_line(&format!("line {i} {}", "y".repeat(30)))
            .unwrap();
    }
    assert_eq!(names(&dir), ["game-lobby.log"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tail_reads_across_rotated_files_in_order() {
    let dir = temp_dir();
    let mut log = RotatingFile::open(&log_dir(&dir), 100, 3).unwrap();
    for i in 0..12 {
        log.write_line(&format!("entry {i:02}")).unwrap();
    }
    let tail = tail_lines(&dir, 5);
    assert_eq!(
        tail,
        ["entry 07", "entry 08", "entry 09", "entry 10", "entry 11"]
    );
    assert!(tail_lines(&dir, 1000).len() <= 12);
    assert!(tail_lines(&dir.join("missing"), 10).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sinks_redact_collapse_repeats_and_keep_entries_on_one_line_each() {
    let dir = temp_dir();
    let mut sink = Sink {
        file: RotatingFile::open(&dir, MAX_BYTES, MAX_FILES).unwrap(),
        last: None,
        repeats: 0,
    };
    sink.emit(
        log::Level::Warn,
        "game_lobby_lib::x",
        "request failed: client_secret=abcdefghij0123456789abcdefghij",
    );
    for _ in 0..3 {
        sink.emit(log::Level::Warn, "game_lobby_lib::x", "poll failed");
    }
    sink.emit(
        log::Level::Info,
        "game_lobby_lib::x",
        "line one\nFAKE entry",
    );
    sink.flush_repeats();
    let text = fs::read_to_string(file_path(&dir, 0)).unwrap();
    assert!(!text.contains("abcdefghij0123456789abcdefghij"));
    assert!(text.contains("client_secret=[redacted]"));
    assert_eq!(text.matches("poll failed").count(), 1);
    assert!(text.contains("repeated 2 more times"));
    assert!(text.contains("\n    FAKE entry"));
    assert!(text
        .lines()
        .all(|l| l.starts_with("20") || l.starts_with("    ")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dependencies_log_only_warnings_and_our_crate_logs_info() {
    use log::{Level, LevelFilter};
    let max = LevelFilter::Info;
    assert!(level_allowed("game_lobby_lib::db", Level::Info, max));
    assert!(!level_allowed("game_lobby_lib::db", Level::Debug, max));
    assert!(!level_allowed("reqwest::connect", Level::Info, max));
    assert!(level_allowed("hyper::client", Level::Warn, max));
    assert!(level_allowed("panic", Level::Error, max));
}

#[test]
fn timestamps_are_utc_iso() {
    assert_eq!(format_utc(0, 0), "1970-01-01T00:00:00.000Z");
    assert_eq!(format_utc(951_782_400, 5), "2000-02-29T00:00:00.005Z");
    assert_eq!(format_utc(1_794_141_296, 789), "2026-11-08T12:34:56.789Z");
}
