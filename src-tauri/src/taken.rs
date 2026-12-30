//! When a screenshot was taken: the date a game page shows next to it.
//!
//! In this order:
//! 1. A date and time in the original file's name (Steam's `20240131123456_1.jpg`, and common
//!    forms such as `Screenshot 2024-01-31 123456.png`, `2024-01-31 12-34-56`,
//!    `2024.01.31 - 12.34.56`, `2024_01_31_12_34_56`). Both a real calendar date and a time are
//!    needed, in digit runs of exactly the expected length (a run that is part of a longer one is
//!    not a timestamp). A name is local time, so it is converted to UTC with Windows' time zone
//!    rules for that date (daylight saving included).
//! 2. The original file's modified time.
//! 3. Nothing. The time of GameLobbies's own stored copy, or the time it was added, is never
//!    used as the date taken.
//!
//! A date before 1990 or more than a day in the future is not believable and counts as unknown.
//! The original is only read, never changed.

use std::path::Path;
use std::time::SystemTime;

/// 1990-01-01T00:00:00Z in ms.
pub const MIN_TAKEN_MS: i64 = 631_152_000_000;
const DAY_MS: i64 = 86_400_000;
const GAP_CHARS: &str = " _-.T";
const DATE_SEPARATORS: &str = "-_.";
const TIME_SEPARATORS: &str = "-_.:";

/// A date and time as written in a name (no zone yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

fn leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        _ => 28,
    }
}

impl Local {
    fn new(y: &str, mo: &str, d: &str, h: &str, mi: &str, s: &str) -> Option<Self> {
        let n = |t: &str| t.parse::<u32>().ok();
        let l = Local {
            year: i32::try_from(n(y)?).ok()?,
            month: n(mo)?,
            day: n(d)?,
            hour: n(h)?,
            minute: n(mi)?,
            second: n(s)?,
        };
        let real = (1990..=2200).contains(&l.year)
            && (1..=12).contains(&l.month)
            && l.day >= 1
            && l.day <= days_in_month(l.year, l.month)
            && l.hour < 24
            && l.minute < 60
            && l.second < 60;
        real.then_some(l)
    }
}

/// Days since 1970-01-01 of a civil date.
fn civil_days(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DDTHH:MM:SS` (exactly that) read as UTC, in ms.
pub fn parse_iso_utc(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let shaped = b.len() == 19
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        });
    if !shaped {
        return None;
    }
    let part = |from: usize, to: usize| &text[from..to];
    Local::new(
        part(0, 4),
        part(5, 7),
        part(8, 10),
        part(11, 13),
        part(14, 16),
        part(17, 19),
    )
    .map(|l| as_utc_ms(&l))
}

/// The same fields read as UTC, in ms.
pub fn as_utc_ms(l: &Local) -> i64 {
    let secs = civil_days(l.year, l.month, l.day) * 86_400
        + i64::from(l.hour) * 3_600
        + i64::from(l.minute) * 60
        + i64::from(l.second);
    secs * 1000
}

struct Run<'a> {
    digits: &'a str,
    /// The non-digit text between this run and the next one.
    gap: &'a str,
}

fn runs(name: &str) -> Vec<Run<'_>> {
    let bytes = name.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let gap_end = bytes[i..]
            .iter()
            .position(u8::is_ascii_digit)
            .map_or(bytes.len(), |p| i + p);
        out.push(Run {
            digits: &name[start..i],
            gap: &name[i..gap_end],
        });
        i = gap_end;
    }
    out
}

fn one_of(gap: &str, set: &str) -> bool {
    let mut chars = gap.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if set.contains(c))
}

/// The first date and time in a file name, with the digit runs of exactly these lengths:
/// `YYYYMMDDHHMMSS`; a date (`YYYYMMDD`, or `YYYY-MM-DD` with `-`, `_` or `.`) then one to three
/// of ` `, `_`, `-`, `.`, `T`, then a time (`HHMMSS`, or `HH-MM-SS` with `-`, `_`, `.` or `:`).
/// The date must exist and the time be a real time of day.
pub fn parse_name(name: &str) -> Option<Local> {
    let r = runs(name);
    for i in 0..r.len() {
        let d = r[i].digits;
        if d.len() == 14 {
            if let Some(l) = Local::new(
                &d[0..4],
                &d[4..6],
                &d[6..8],
                &d[8..10],
                &d[10..12],
                &d[12..14],
            ) {
                return Some(l);
            }
            continue;
        }
        let (ymd, next) = if d.len() == 8 {
            ((&d[0..4], &d[4..6], &d[6..8]), i + 1)
        } else if d.len() == 4
            && i + 2 < r.len()
            && r[i + 1].digits.len() == 2
            && r[i + 2].digits.len() == 2
            && one_of(r[i].gap, DATE_SEPARATORS)
            && one_of(r[i + 1].gap, DATE_SEPARATORS)
        {
            ((d, r[i + 1].digits, r[i + 2].digits), i + 3)
        } else {
            continue;
        };
        let gap = r[next - 1].gap;
        if next >= r.len()
            || gap.is_empty()
            || gap.chars().count() > 3
            || !gap.chars().all(|c| GAP_CHARS.contains(c))
        {
            continue;
        }
        let t = r[next].digits;
        let hms = if t.len() == 6 {
            (&t[0..2], &t[2..4], &t[4..6])
        } else if t.len() == 2
            && next + 2 < r.len()
            && r[next + 1].digits.len() == 2
            && r[next + 2].digits.len() == 2
            && one_of(r[next].gap, TIME_SEPARATORS)
            && one_of(r[next + 1].gap, TIME_SEPARATORS)
        {
            (t, r[next + 1].digits, r[next + 2].digits)
        } else {
            continue;
        };
        if let Some(l) = Local::new(ymd.0, ymd.1, ymd.2, hms.0, hms.1, hms.2) {
            return Some(l);
        }
    }
    None
}

/// Local time to UTC with the Windows time zone rules for that date (including past changes
/// of the rules). `None` when Windows can't convert it.
#[cfg(windows)]
pub fn local_to_utc_ms(l: &Local) -> Option<i64> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::{
        GetDynamicTimeZoneInformation, TzSpecificLocalTimeToSystemTimeEx,
        DYNAMIC_TIME_ZONE_INFORMATION,
    };
    // SAFETY: plain structs filled in by the two calls, which only read and write them.
    unsafe {
        let mut zone: DYNAMIC_TIME_ZONE_INFORMATION = std::mem::zeroed();
        if GetDynamicTimeZoneInformation(&mut zone) == u32::MAX {
            return None;
        }
        let local = SYSTEMTIME {
            wYear: u16::try_from(l.year).ok()?,
            wMonth: l.month as u16,
            wDayOfWeek: 0,
            wDay: l.day as u16,
            wHour: l.hour as u16,
            wMinute: l.minute as u16,
            wSecond: l.second as u16,
            wMilliseconds: 0,
        };
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        if TzSpecificLocalTimeToSystemTimeEx(&zone, &local, &mut utc) == 0 {
            return None;
        }
        Some(as_utc_ms(&Local {
            year: i32::from(utc.wYear),
            month: u32::from(utc.wMonth),
            day: u32::from(utc.wDay),
            hour: u32::from(utc.wHour),
            minute: u32::from(utc.wMinute),
            second: u32::from(utc.wSecond),
        }))
    }
}

#[cfg(not(windows))]
pub fn local_to_utc_ms(l: &Local) -> Option<i64> {
    Some(as_utc_ms(l))
}

/// Believable: 1990 or later and at most a day after `now`.
pub fn plausible(ms: i64, now: i64) -> bool {
    (MIN_TAKEN_MS..=now.saturating_add(DAY_MS)).contains(&ms)
}

/// The time in a file name, in UTC ms, if there is a believable one.
pub fn from_name(name: &str, now: i64) -> Option<i64> {
    let ms = local_to_utc_ms(&parse_name(name)?)?;
    plausible(ms, now).then_some(ms)
}

pub fn from_modified(modified: SystemTime, now: i64) -> Option<i64> {
    let ms = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())?;
    plausible(ms, now).then_some(ms)
}

/// The file name of a path as text (the part a timestamp is looked for in).
fn name_of(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The name's date first, else the file's modified time. Reads metadata only; the caller has
/// already checked that it is a regular file.
pub fn of_file(path: &Path, now: i64) -> Option<i64> {
    if let Some(ms) = name_of(path).and_then(|n| from_name(&n, now)) {
        return Some(ms);
    }
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    from_modified(modified, now)
}

/// The date a name alone gives (for rows of earlier versions: no disk access).
pub fn of_original_path(original: &str, now: i64) -> Option<i64> {
    // Paths are stored as the user's own Windows paths; the last component is the name.
    let name = original.rsplit(['\\', '/']).next()?;
    from_name(name, now)
}

#[cfg(test)]
mod tests {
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
        // Whatever zone this PC is in, UTC is within a day of the written time.
        assert!((ms - naive).abs() <= 14 * 3_600_000, "{ms}");
        // The conversion follows the date's own daylight saving rule: the same clock time in
        // January and in July is offset by the zone's two offsets.
        let summer = from_name("20240731123456.jpg", NOW).unwrap();
        let winter_offset = ms - naive;
        let summer_offset = summer - 1_722_429_296_000;
        assert!((winter_offset - summer_offset).abs() <= 3_600_000 * 2);
        #[cfg(not(windows))]
        assert_eq!(ms, naive);
        // Not in the future by more than a day; not before 1990.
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
        // A file modified in the far future or past, or one that is gone: unknown.
        let f = std::fs::File::options().write(true).open(&plain).unwrap();
        f.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(4_000_000_000))
            .unwrap();
        assert_eq!(of_file(&plain, NOW), None);
        assert_eq!(of_file(&dir.join("gone.png"), NOW), None);
        // Rows of earlier versions only have the stored path: the name alone is used.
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
}
