// When a screenshot was taken: a date and time in the original file's name (local time, converted
// to UTC with Windows' rules for that date), else the file's modified time, else nothing. The time
// of GameLobbies's own copy is never used. A date before 1990 or over a day ahead counts as
// unknown. The original is only read.

use std::path::Path;
use std::time::SystemTime;

pub const MIN_TAKEN_MS: i64 = 631_152_000_000;
const DAY_MS: i64 = 86_400_000;
const GAP_CHARS: &str = " _-.T";
const DATE_SEPARATORS: &str = "-_.";
const TIME_SEPARATORS: &str = "-_.:";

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

fn civil_days(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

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

pub fn as_utc_ms(l: &Local) -> i64 {
    let secs = civil_days(l.year, l.month, l.day) * 86_400
        + i64::from(l.hour) * 3_600
        + i64::from(l.minute) * 60
        + i64::from(l.second);
    secs * 1000
}

struct Run<'a> {
    digits: &'a str,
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

pub fn plausible(ms: i64, now: i64) -> bool {
    (MIN_TAKEN_MS..=now.saturating_add(DAY_MS)).contains(&ms)
}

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

fn name_of(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().into_owned())
}

pub fn of_file(path: &Path, now: i64) -> Option<i64> {
    if let Some(ms) = name_of(path).and_then(|n| from_name(&n, now)) {
        return Some(ms);
    }
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    from_modified(modified, now)
}

pub fn of_original_path(original: &str, now: i64) -> Option<i64> {
    let name = original.rsplit(['\\', '/']).next()?;
    from_name(name, now)
}

#[cfg(test)]
#[path = "taken.tests.rs"]
mod tests;
