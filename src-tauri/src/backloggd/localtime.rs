// The local calendar day of a moment, with the Windows time zone rules for that date (daylight
// saving and past rule changes included), not today's offset.

use super::plan;

#[cfg(windows)]
pub fn local_day(ms: i64) -> Option<String> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::{
        GetDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx,
        DYNAMIC_TIME_ZONE_INFORMATION,
    };
    let days = ms.div_euclid(86_400_000);
    let of_day = ms.rem_euclid(86_400_000);
    let (year, month, day) = plan::civil_from_days(days);
    let utc = SYSTEMTIME {
        wYear: u16::try_from(year).ok()?,
        wMonth: month as u16,
        wDayOfWeek: 0,
        wDay: day as u16,
        wHour: (of_day / 3_600_000) as u16,
        wMinute: (of_day / 60_000 % 60) as u16,
        wSecond: (of_day / 1000 % 60) as u16,
        wMilliseconds: 0,
    };
    // SAFETY: plain structs filled in by the two calls, which only read and write them.
    unsafe {
        let mut zone: DYNAMIC_TIME_ZONE_INFORMATION = std::mem::zeroed();
        if GetDynamicTimeZoneInformation(&mut zone) == u32::MAX {
            return None;
        }
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTimeEx(&zone, &utc, &mut local) == 0 {
            return None;
        }
        Some(plan::format_day(
            i64::from(local.wYear),
            u32::from(local.wMonth),
            u32::from(local.wDay),
        ))
    }
}

#[cfg(not(windows))]
pub fn local_day(ms: i64) -> Option<String> {
    Some(plan::day_at_offset(ms, 0))
}

#[cfg(test)]
#[path = "localtime.tests.rs"]
mod tests;
