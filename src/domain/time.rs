//! 无框架依赖的时间工具：Unix 秒、本地日期、相对时间与平台取时。

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn ago_text(ts: u64) -> String {
    let now = now_unix();
    if ts == 0 || ts > now {
        return "刚刚".into();
    }
    let delta = now - ts;
    if delta < 60 {
        "刚刚".into()
    } else if delta < 3600 {
        format!("{} 分钟前", delta / 60)
    } else if delta < 86_400 {
        format!("{} 小时前", delta / 3600)
    } else {
        format!("{} 天前", delta / 86_400)
    }
}

/// 内核运行时长文本：不足一天用 `时:分:秒`，超过一天用 `天:时:分:秒`，
/// 时、分、秒两位数补零，如 `23:59:59`、`1:10:29:38`。
pub fn uptime_text(elapsed: std::time::Duration) -> String {
    let total = elapsed.as_secs();
    let hours = total / 3_600;
    let minutes = total % 3_600 / 60;
    let seconds = total % 60;
    if hours >= 24 {
        format!("{}:{:02}:{minutes:02}:{seconds:02}", hours / 24, hours % 24)
    } else {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    }
}

/// RFC 3339 时间（内核给出的 `2026-12-19T08:01:02Z`，可带小数秒与时区）转为 Unix 秒。
/// 无法解析，或时间早于 1970 年（如 Go 的零值时间）时返回 `None`。
pub fn rfc3339_to_unix(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let (year, month, day) = (digits(text, 0, 4)?, digits(text, 5, 7)?, digits(text, 8, 10)?);
    let (hour, minute, second) = (
        digits(text, 11, 13)?,
        digits(text, 14, 16)?,
        digits(text, 17, 19)?,
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut zone = &text[19..];
    if let Some(rest) = zone.strip_prefix('.') {
        let len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if len == 0 {
            return None;
        }
        zone = &rest[len..];
    }
    let offset = match zone.as_bytes() {
        [b'Z'] | [b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let sign = if *sign == b'+' { 1 } else { -1 };
            sign * (digits(zone, 1, 3)? * 3600 + digits(zone, 4, 6)? * 60)
        }
        _ => return None,
    };
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second - offset).ok()
}

fn digits(text: &str, from: usize, to: usize) -> Option<i64> {
    let part = text.get(from..to)?;
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// 把到期 Unix 秒格式化为本地日期，如「2027 年 3 月 15 日」。
pub fn expire_date_text(expire_unix: i64) -> String {
    format_local_date(expire_unix + tz_offset_seconds())
}

fn format_local_date(local_unix: i64) -> String {
    let (year, month, day) = civil_from_days(local_unix.div_euclid(86_400));
    format!("{year} 年 {month} 月 {day} 日")
}

/// 当前时区相对 UTC 的偏移秒数（按此刻计算）。
fn tz_offset_seconds() -> i64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
        fn to_unix(time: &SYSTEMTIME) -> i64 {
            days_from_civil(time.wYear as i64, time.wMonth as u32, time.wDay as u32) * 86_400
                + time.wHour as i64 * 3_600
                + time.wMinute as i64 * 60
                + time.wSecond as i64
        }
        let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
        let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe {
            GetLocalTime(&mut local);
            GetSystemTime(&mut utc);
        }
        if local.wYear == 0 || utc.wYear == 0 {
            return 0;
        }
        return to_unix(&local) - to_unix(&utc);
    }
    #[cfg(target_os = "linux")]
    {
        fn to_unix(time: &libc::tm) -> i64 {
            days_from_civil(time.tm_year as i64 + 1900, (time.tm_mon + 1) as u32, time.tm_mday as u32)
                * 86_400
                + time.tm_hour as i64 * 3_600
                + time.tm_min as i64 * 60
                + time.tm_sec as i64
        }
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        let mut utc: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&now, &mut local) }.is_null()
            || unsafe { libc::gmtime_r(&now, &mut utc) }.is_null()
        {
            return 0;
        }
        return to_unix(&local) - to_unix(&utc);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        0
    }
}

pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        year + i64::from(month <= 2),
        month as u32,
        day as u32,
    )
}

pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = month as i64;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn parse_date(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

pub fn format_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// 当前本地日期与小时。
pub fn now_day_hour() -> (String, u8) {
    local_now().unwrap_or_else(fallback_utc_now)
}

#[cfg(windows)]
fn local_now() -> Option<(String, u8)> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut now: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut now) };
    if now.wYear == 0 {
        return None;
    }
    Some((
        format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay),
        now.wHour as u8,
    ))
}

#[cfg(target_os = "linux")]
fn local_now() -> Option<(String, u8)> {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return None;
    }
    Some((
        format!(
            "{:04}-{:02}-{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        ),
        tm.tm_hour as u8,
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn local_now() -> Option<(String, u8)> {
    None
}

fn fallback_utc_now() -> (String, u8) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let hour = ((seconds % 86_400) / 3_600) as u8;
    let (year, month, day) = civil_from_days(days);
    (format!("{year:04}-{month:02}-{day:02}"), hour)
}

/// 本地时钟的 HH:MM:SS 文本。
pub fn clock_text() -> String {
    #[cfg(windows)]
    let (hour, minute, second) = {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut now: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut now) };
        (now.wHour, now.wMinute, now.wSecond)
    };
    #[cfg(target_os = "linux")]
    let (hour, minute, second) = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            (0, 0, 0)
        } else {
            (tm.tm_hour as u16, tm.tm_min as u16, tm.tm_sec as u16)
        }
    };
    #[cfg(all(not(windows), not(target_os = "linux")))]
    let (hour, minute, second) = {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (
            (secs / 3600 % 24) as u16,
            (secs / 60 % 60) as u16,
            (secs % 60) as u16,
        )
    };
    format!("{hour:02}:{minute:02}:{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn local_date_formats_known_timestamps() {
        assert_eq!(format_local_date(0), "1970 年 1 月 1 日");
        assert_eq!(format_local_date(1_700_000_000), "2023 年 11 月 14 日");
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2023, 11, 14), 1_700_000_000 / 86_400);
    }

    #[test]
    fn expire_date_text_formats_local_calendar_date() {
        let text = expire_date_text(1_800_000_000);
        assert!(text.starts_with("2027 年 1 月 1"), "{text}");
        assert!(text.ends_with('日'), "{text}");
    }

    #[test]
    fn ago_text_reports_age_buckets() {
        let now = now_unix();
        assert_eq!(ago_text(0), "刚刚");
        assert_eq!(ago_text(now + 3600), "刚刚");
        assert_eq!(ago_text(now - 90), "1 分钟前");
        assert_eq!(ago_text(now - 7_200), "2 小时前");
        assert_eq!(ago_text(now - 3 * 86_400), "3 天前");
    }

    #[test]
    fn uptime_text_formats_days_hours_minutes_seconds() {
        let secs = std::time::Duration::from_secs;
        assert_eq!(uptime_text(secs(0)), "00:00:00");
        assert_eq!(uptime_text(secs(59)), "00:00:59");
        assert_eq!(uptime_text(secs(60)), "00:01:00");
        assert_eq!(uptime_text(secs(3_599)), "00:59:59");
        assert_eq!(uptime_text(secs(3_600)), "01:00:00");
        assert_eq!(uptime_text(secs(86_399)), "23:59:59");
        assert_eq!(uptime_text(secs(86_400)), "1:00:00:00");
        assert_eq!(
            uptime_text(secs(86_400 + 10 * 3_600 + 29 * 60 + 38)),
            "1:10:29:38"
        );
        assert_eq!(uptime_text(secs(3 * 86_400)), "3:00:00:00");
    }

    #[test]
    fn kernel_times_are_read_to_unix_seconds() {
        assert_eq!(rfc3339_to_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_to_unix("2026-12-19T08:01:02Z"), Some(1_797_667_262));
        assert_eq!(
            rfc3339_to_unix("2026-12-19T16:01:02.123456789+08:00"),
            Some(1_797_667_262)
        );
        assert_eq!(rfc3339_to_unix("2026-12-31T23:59:59Z"), Some(1_798_761_599));
        // Never updated: Go's zero time is before the epoch.
        assert_eq!(rfc3339_to_unix("0001-01-01T00:00:00Z"), None);
        assert_eq!(rfc3339_to_unix(""), None);
        assert_eq!(rfc3339_to_unix("yesterday"), None);
    }

    #[test]
    fn civil_dates_roundtrip_across_epoch() {
        for days in [-800_000, -1, 0, 1, 19_723, 30_000] {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days);
        }
        assert_eq!(parse_date("2024-02-29"), Some(19_782));
        assert_eq!(format_date(19_782), "2024-02-29");
        assert_eq!(parse_date("2024-13-01"), None);
        assert_eq!(parse_date("2024-1"), None);
    }

    #[test]
    fn clock_text_has_fixed_width() {
        let text = clock_text();
        assert_eq!(text.len(), 8, "{text}");
        assert_eq!(text.matches(':').count(), 2, "{text}");
        assert!(text.bytes().filter(|b| *b != b':').all(|b| b.is_ascii_digit()));
    }
}
