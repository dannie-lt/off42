//! RFC 5322 dates to and from unix seconds (no time zone database: offsets are numeric or the RFC 822 zone names).

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const MONTH_NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAY_NAMES: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"]; // 1970-01-01 was a Thursday

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month 1-12, day 1-31) of days since 1970-01-01.
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn zone_offset_minutes(tok: &str) -> Option<i32> {
    let t = tok.trim();
    if (t.starts_with('+') || t.starts_with('-')) && t.len() >= 5 {
        let sign = if t.starts_with('-') { -1 } else { 1 };
        let digits: String = t[1..].chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 4 {
            let h: i32 = digits[..2].parse().ok()?;
            let m: i32 = digits[2..4].parse().ok()?;
            return Some(sign * (h * 60 + m));
        }
        return None;
    }
    Some(match t.to_ascii_uppercase().as_str() {
        "UT" | "UTC" | "GMT" | "Z" => 0,
        "EST" => -300,
        "EDT" => -240,
        "CST" => -360,
        "CDT" => -300,
        "MST" => -420,
        "MDT" => -360,
        "PST" => -480,
        "PDT" => -420,
        "MSK" => 180,
        "CET" => 60,
        "CEST" => 120,
        "EET" => 120,
        "EEST" => 180,
        _ => return None,
    })
}

/// Parses an RFC 5322 date (`Tue, 1 Jul 2003 10:52:37 +0200`, with comments, two-digit years, zone names,
/// missing seconds or weekday) or an ISO 8601 timestamp (`2003-07-01T10:52:37Z`) into unix seconds.
pub fn parse_rfc5322_date(s: &str) -> Option<i64> {
    // Strip comments.
    let mut clean = String::new();
    let mut depth = 0;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => clean.push(ch),
            _ => {}
        }
    }
    let clean = clean.trim();
    if let Some(t) = parse_iso8601(clean) {
        return Some(t);
    }
    let tokens: Vec<&str> = clean.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).collect();
    let mut day: Option<u32> = None;
    let mut month: Option<u32> = None;
    let mut year: Option<i64> = None;
    let mut time: Option<(u32, u32, u32)> = None;
    let mut offset: i32 = 0;
    for tok in tokens {
        let lower = tok.to_ascii_lowercase();
        if let Some(m) = MONTHS.iter().position(|m| lower.starts_with(m)) {
            if month.is_none() {
                month = Some(m as u32 + 1);
                continue;
            }
        }
        if tok.contains(':') {
            let parts: Vec<u32> = tok.split(':').filter_map(|p| p.parse().ok()).collect();
            if parts.len() >= 2 {
                time = Some((parts[0], parts[1], *parts.get(2).unwrap_or(&0)));
            }
            continue;
        }
        if tok.starts_with('+') || (tok.starts_with('-') && tok.len() >= 5) {
            if let Some(o) = zone_offset_minutes(tok) {
                offset = o;
            }
            continue;
        }
        if tok.chars().all(|c| c.is_ascii_digit()) {
            let n: i64 = tok.parse().ok()?;
            if day.is_none() && tok.len() <= 2 && month.is_none() {
                day = Some(n as u32);
            } else if year.is_none() && (tok.len() == 4 || (tok.len() <= 2 && day.is_some())) {
                year = Some(if tok.len() <= 2 {
                    if n < 50 {
                        2000 + n
                    } else {
                        1900 + n
                    }
                } else if tok.len() == 3 {
                    1900 + n
                } else {
                    n
                });
            } else if day.is_none() {
                day = Some(n as u32);
            }
            continue;
        }
        if let Some(o) = zone_offset_minutes(tok) {
            offset = o;
        }
    }
    let (day, month, year) = (day?, month?, year?);
    if !(1..=31).contains(&day) {
        return None;
    }
    let (h, mi, se) = time.unwrap_or((0, 0, 0));
    if h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + h as i64 * 3600 + mi as i64 * 60 + se.min(59) as i64 - offset as i64 * 60)
}

fn parse_iso8601(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let h: i64 = s.get(11..13)?.parse().ok()?;
    let mi: i64 = s.get(14..16)?.parse().ok()?;
    let se: i64 = s.get(17..19)?.parse().ok()?;
    let mut rest = &s[19..];
    if rest.starts_with('.') {
        rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    }
    let offset = if rest.is_empty() || rest.eq_ignore_ascii_case("z") {
        0
    } else {
        let compact = rest.replace(':', "");
        zone_offset_minutes(&compact)? as i64
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + se - offset * 60)
}

/// `Tue, 1 Jul 2003 10:52:37 +0200` for unix seconds shown at `offset_minutes` east of UTC.
pub fn format_rfc5322_date(unix: i64, offset_minutes: i32) -> String {
    let local = unix + offset_minutes as i64 * 60;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let wd = DAY_NAMES[days.rem_euclid(7) as usize];
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let off = offset_minutes.abs();
    format!(
        "{wd}, {d} {} {y} {:02}:{:02}:{:02} {sign}{:02}{:02}",
        MONTH_NAMES[(m - 1) as usize],
        secs / 3600,
        secs % 3600 / 60,
        secs % 60,
        off / 60,
        off % 60
    )
}

/// The mbox `From_` line date, `Tue Jul 1 08:52:37 2003` in UTC (the Mac app's format).
pub fn format_asctime(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{} {} {d} {:02}:{:02}:{:02} {y}",
        DAY_NAMES[days.rem_euclid(7) as usize],
        MONTH_NAMES[(m - 1) as usize],
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip() {
        for days in [-800_000i64, -1, 0, 1, 11_016, 19_000, 2_932_896] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn parses_rfc5322_forms() {
        // 2003-07-01 08:52:37 UTC
        let t = 1_057_049_557;
        assert_eq!(parse_rfc5322_date("Tue, 1 Jul 2003 10:52:37 +0200"), Some(t));
        assert_eq!(parse_rfc5322_date("1 Jul 2003 10:52:37 +0200"), Some(t));
        assert_eq!(parse_rfc5322_date("Tue, 01 Jul 2003 08:52:37 GMT"), Some(t));
        assert_eq!(parse_rfc5322_date("Tue, 1 Jul 2003 04:52:37 EDT (Eastern Daylight Time)"), Some(t));
        assert_eq!(parse_rfc5322_date("Tue, 1 Jul 03 08:52:37 +0000"), Some(t));
        assert_eq!(parse_rfc5322_date("Tue,  1 Jul 2003 08:52 +0000"), Some(t - 37));
        assert_eq!(parse_rfc5322_date("2003-07-01T10:52:37+02:00"), Some(t));
        assert_eq!(parse_rfc5322_date("2003-07-01T08:52:37.123Z"), Some(t));
        assert_eq!(parse_rfc5322_date("Mon, 31 Dec 1979 23:59:59 -0100"), Some(315_536_399));
        assert_eq!(parse_rfc5322_date("garbage"), None);
        assert_eq!(parse_rfc5322_date(""), None);
    }

    #[test]
    fn formats_and_reparses() {
        assert_eq!(format_rfc5322_date(1_057_049_557, 120), "Tue, 1 Jul 2003 10:52:37 +0200");
        assert_eq!(format_rfc5322_date(0, -330), "Wed, 31 Dec 1969 18:30:00 -0530");
        for t in [0i64, 951_782_400, 1_700_000_000, 4_102_444_800] {
            for off in [-720, -60, 0, 345, 840] {
                assert_eq!(parse_rfc5322_date(&format_rfc5322_date(t, off)), Some(t));
            }
        }
        assert_eq!(format_asctime(1_057_049_557), "Tue Jul 1 08:52:37 2003");
    }
}
