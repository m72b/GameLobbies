use super::*;

const NOW: i64 = 1_800_000_000_000;

fn parts(name: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    parse_name(name).map(|l| (l.year, l.month, l.day, l.hour, l.minute, l.second))
}

#[test]
fn the_common_name_forms_are_understood() {
    let want = Some((2024, 1, 31, 12, 34, 56));
    for name in [
        "20240131123456_1.jpg",
        "20240131123456.png",
        "Screenshot 2024-01-31 123456.png",
        "Screenshot 2024-01-31 12-34-56.png",
        "2024-01-31 12-34-56.png",
        "2024.01.31 - 12.34.56.png",
        "2024_01_31_12_34_56.png",
        "Screenshot_20240131-123456.png",
        "Game 2024-01-31T12:34:56.png",
        "Hades 2024-01-31 12.34.56 (2).jpg",
        "20240131_123456.jpg",
    ] {
        assert_eq!(parts(name), want, "{name}");
    }
}

#[test]
fn names_without_a_real_date_and_time_are_not_timestamps() {
    for name in [
        "20240231123456_1.jpg",
        "20241331123456.jpg",
        "20240131243456.jpg",
        "20240131126056.jpg",
        "20240131123460.jpg",
        "2023-02-29 12-00-00.png",
        "Screenshot 2024-01-31.png",
        "20240131.png",
        "2024-01-31 12-34.png",
        "202401311234567.png",
        "2202401311234567.png",
        "12024-01-31 12-34-56.png",
        "2024-01-31 12-34-567.png",
        "2024-01-31 1234567.png",
        "2024-01-31xx12-34-56.png",
        "2024-01-31----12-34-56.png",
        "1989-12-31 12-00-00.png",
        "photo.png",
        "",
    ] {
        assert_eq!(parts(name), None, "{name}");
    }
    assert_eq!(
        parts("2024-02-29 12-00-00.png"),
        Some((2024, 2, 29, 12, 0, 0))
    );
}

#[test]
fn utc_arithmetic_is_right() {
    let l = |y, mo, d, h, mi, s| Local {
        year: y,
        month: mo,
        day: d,
        hour: h,
        minute: mi,
        second: s,
    };
    assert_eq!(as_utc_ms(&l(1970, 1, 1, 0, 0, 0)), 0);
    assert_eq!(as_utc_ms(&l(1990, 1, 1, 0, 0, 0)), MIN_TAKEN_MS);
    assert_eq!(as_utc_ms(&l(2024, 1, 31, 12, 34, 56)), 1_706_704_496_000);
    assert_eq!(as_utc_ms(&l(2000, 3, 1, 0, 0, 0)), 951_868_800_000);
}

#[test]
fn names_are_converted_with_the_time_zone_and_checked_for_plausibility() {
    let ms = from_name("20240131123456_1.jpg", NOW).unwrap();
    let naive = 1_706_704_496_000;
    assert!((ms - naive).abs() <= 14 * 3_600_000, "{ms}");
    let summer = from_name("20240731123456.jpg", NOW).unwrap();
    let winter_offset = ms - naive;
    let summer_offset = summer - 1_722_429_296_000;
    assert!((winter_offset - summer_offset).abs() <= 3_600_000 * 2);
    #[cfg(not(windows))]
    assert_eq!(ms, naive);
    let far = from_name("20991231235959.jpg", NOW);
    assert_eq!(far, None);
    assert_eq!(from_name("19891231235959.jpg", NOW), None);
    let tomorrow_ok = naive + 3_600_000;
    assert!(from_name("20240131123456.jpg", tomorrow_ok).is_some());
    assert_eq!(
        from_name("20240131123456.jpg", naive - 3 * 86_400_000),
        None
    );
}

#[test]
fn modified_times_need_the_same_plausibility() {
    let at = |ms: i64| SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64);
    assert_eq!(
        from_modified(at(1_700_000_000_000), NOW),
        Some(1_700_000_000_000)
    );
    assert_eq!(from_modified(at(0), NOW), None);
    assert_eq!(from_modified(at(NOW + 2 * DAY_MS), NOW), None);
    assert_eq!(
        from_modified(at(NOW + 3_600_000), NOW),
        Some(NOW + 3_600_000)
    );
    assert_eq!(
        from_modified(
            SystemTime::UNIX_EPOCH - std::time::Duration::from_secs(5),
            NOW
        ),
        None
    );
}

#[test]
fn a_files_name_beats_its_modified_time_and_nothing_else_is_used() {
    let dir = std::env::temp_dir().join(format!("gl-taken-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let modified = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    let make = |name: &str| {
        let p = dir.join(name);
        let f = std::fs::File::create(&p).unwrap();
        f.set_modified(modified).unwrap();
        p
    };
    let named = make("20240131123456_1.jpg");
    let plain = make("shot.png");
    assert_eq!(of_file(&named, NOW), from_name("20240131123456_1.jpg", NOW));
    assert_eq!(of_file(&plain, NOW), Some(1_600_000_000_000));
    let f = std::fs::File::options().write(true).open(&plain).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(4_000_000_000))
        .unwrap();
    assert_eq!(of_file(&plain, NOW), None);
    assert_eq!(of_file(&dir.join("gone.png"), NOW), None);
    assert_eq!(
        of_original_path(
            r"C:\Steam\userdata\1\760\remote\570\screenshots\20240131123456_1.jpg",
            NOW
        ),
        from_name("20240131123456_1.jpg", NOW)
    );
    assert_eq!(of_original_path(r"C:\Pictures\shot.png", NOW), None);
    assert_eq!(of_original_path("", NOW), None);
    let _ = std::fs::remove_dir_all(&dir);
}
