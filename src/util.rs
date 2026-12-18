use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

pub fn civil_to_unix(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> u64 {
    let days = days_from_civil(y, mo as i64, d as i64);
    (days * 86400 + h as i64 * 3600 + mi as i64 * 60 + s as i64).max(0) as u64
}

pub fn unix_to_parts(t: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (t / 86400) as i64;
    let rem = t % 86400;
    let (y, m, d) = civil_from_days(days);
    (y, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32)
}

pub fn iso_utc(t: u64) -> String {
    let (y, m, d, h, mi, s) = unix_to_parts(t);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, h, mi, s)
}

pub fn local_hms(_t: u64) -> String {
    // Use UTC offset of local time via SystemTime difference is complex; use chrono-free Win32 local time
    #[cfg(windows)]
    unsafe {
        use winapi::um::minwinbase::SYSTEMTIME;
        use winapi::um::sysinfoapi::GetLocalTime;
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        return format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond);
    }
    #[allow(unreachable_code)]
    {
        let (_, _, _, h, mi, s) = unix_to_parts(_t);
        format!("{:02}:{:02}:{:02}", h, mi, s)
    }
}

/// Parse ISO8601 UTC timestamp like "2023-05-02T07:54:00.000Z" (MinIO/S3 LastModified).
pub fn parse_iso8601_utc(s: &str) -> Option<u64> {
    let bytes = s.trim().as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' || (bytes[10] != b'T' && bytes[10] != b't') || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let two = |i: usize| -> Option<u32> { std::str::from_utf8(&bytes[i..i + 2]).ok()?.parse().ok() };
    let year: i64 = std::str::from_utf8(&bytes[0..4]).ok()?.parse().ok()?;
    let month = two(5)?;
    let day = two(8)?;
    let hour = two(11)?;
    let minute = two(14)?;
    let second = two(17)?;
    Some(civil_to_unix(year, month, day, hour, minute, second))
}

/// Parse RFC1123 / RFC2822 HTTP date like "Thu, 02 May 2023 07:54:00 GMT".
pub fn parse_http_date(s: &str) -> Option<u64> {
    let s = s.trim();
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let (d, mon, year, time) = if parts[0].ends_with(',') {
        (parts[1], parts[2], parts[3], parts[4])
    } else {
        (parts[0], parts[1], parts[2], parts[3])
    };
    let day: u32 = d.parse().ok()?;
    let month = match mon.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = year.parse().ok()?;
    let tp: Vec<&str> = time.split(':').collect();
    if tp.len() < 3 {
        return None;
    }
    let h: u32 = tp[0].parse().ok()?;
    let mi: u32 = tp[1].parse().ok()?;
    let sec: u32 = tp[2].split('.').next()?.parse().ok()?;
    Some(civil_to_unix(year, month, day, h, mi, sec))
}

pub fn fmt_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{:.1} MB", mb)
    }
}

pub fn fmt_dur(sec: f64) -> String {
    if sec.is_finite() && sec >= 60.0 {
        format!("{} 分钟", (sec / 60.0).round() as i64)
    } else {
        format!("{} 秒", (sec.round() as i64).max(1))
    }
}

/// Case-insensitive wildcard matching supporting `*` and `?`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (hexval(bytes[i + 1]), hexval(bytes[i + 2])) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hexval(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

pub fn truncate_to_width(ui: &eframe::egui::Ui, text: &str, font: eframe::egui::FontId, max_w: f32) -> String {
    if max_w <= 0.0 {
        return String::new();
    }
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), eframe::egui::Color32::WHITE);
    if galley.size().x <= max_w {
        return text.to_string();
    }
    let ell = "…";
    let ell_w = ui.painter().layout_no_wrap(ell.to_string(), font.clone(), eframe::egui::Color32::WHITE).size().x;
    let mut out = String::new();
    for ch in text.chars() {
        let test = format!("{}{}", out, ch);
        let w = ui.painter().layout_no_wrap(test.clone(), font.clone(), eframe::egui::Color32::WHITE).size().x;
        if w + ell_w > max_w {
            break;
        }
        out = test;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_roundtrip() {
        let t = civil_to_unix(2026, 12, 10, 1, 0, 12);
        assert_eq!(iso_utc(t), "2026-12-10T01:00:12Z");
        assert_eq!(parse_http_date("Thu, 02 May 2023 07:54:00 GMT"), Some(civil_to_unix(2023, 5, 2, 7, 54, 0)));
        assert_eq!(parse_iso8601_utc("2023-05-02T07:54:00.000Z"), Some(civil_to_unix(2023, 5, 2, 7, 54, 0)));
        assert_eq!(parse_iso8601_utc("2023-05-02T07:54:00Z"), Some(civil_to_unix(2023, 5, 2, 7, 54, 0)));
        assert_eq!(parse_iso8601_utc("bad"), None);
    }
    #[test]
    fn glob_cases() {
        assert!(glob_match("*.sha256", "a.txt.sha256"));
        assert!(glob_match("*.SHA256", "A.SHA256"));
        assert!(!glob_match("*.sha256", "a.txt"));
        assert!(glob_match("a?c", "abc"));
    }
    #[test]
    fn sizes() {
        assert_eq!(fmt_mb(1024 * 1024), "1.0 MB");
        assert_eq!(fmt_mb(1024 * 1024 * 2048), "2.00 GB");
    }
    #[test]
    fn percent() {
        assert_eq!(percent_decode("%E4%B8%AD%E6%96%87%20a.dat"), "中文 a.dat");
    }
}
