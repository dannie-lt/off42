//! Localized dates and times of the views: month and weekday names, period titles ("14–20 December 2026"), hour
//! labels in 24- or 12-hour form. Names and word order come from the catalog (`t`), so each language reads naturally
//! ("14–20 декабря 2026", "2026年12月14日–20日").
use crate::{t, tf};
use cal42_core::{Day, WeekStart, Weekday};

/// Month name standing alone ("December" in "December 2026").
pub fn month_name(month: u32) -> String {
    match month {
        1 => t("January"),
        2 => t("February"),
        3 => t("March"),
        4 => t("April"),
        5 => t("May"),
        6 => t("June"),
        7 => t("July"),
        8 => t("August"),
        9 => t("September"),
        10 => t("October"),
        11 => t("November"),
        _ => t("December"),
    }
}

/// Month name inside a date ("14 December"; Russian and Polish use the genitive: "14 декабря"). The catalog key
/// carries a marker that English drops.
pub fn month_in_date(month: u32) -> String {
    let (key, value) = match month {
        1 => ("January (in a date)", t("January (in a date)")),
        2 => ("February (in a date)", t("February (in a date)")),
        3 => ("March (in a date)", t("March (in a date)")),
        4 => ("April (in a date)", t("April (in a date)")),
        5 => ("May (in a date)", t("May (in a date)")),
        6 => ("June (in a date)", t("June (in a date)")),
        7 => ("July (in a date)", t("July (in a date)")),
        8 => ("August (in a date)", t("August (in a date)")),
        9 => ("September (in a date)", t("September (in a date)")),
        10 => ("October (in a date)", t("October (in a date)")),
        11 => ("November (in a date)", t("November (in a date)")),
        _ => ("December (in a date)", t("December (in a date)")),
    };
    if value == key {
        key.trim_end_matches(" (in a date)").to_string()
    } else {
        value
    }
}

/// Short weekday name ("Mon").
pub fn weekday_short(day: Weekday) -> String {
    match day {
        Weekday::Monday => t("Mon"),
        Weekday::Tuesday => t("Tue"),
        Weekday::Wednesday => t("Wed"),
        Weekday::Thursday => t("Thu"),
        Weekday::Friday => t("Fri"),
        Weekday::Saturday => t("Sat"),
        Weekday::Sunday => t("Sun"),
    }
}

/// Full weekday name ("Monday").
pub fn weekday_long(day: Weekday) -> String {
    match day {
        Weekday::Monday => t("Monday"),
        Weekday::Tuesday => t("Tuesday"),
        Weekday::Wednesday => t("Wednesday"),
        Weekday::Thursday => t("Thursday"),
        Weekday::Friday => t("Friday"),
        Weekday::Saturday => t("Saturday"),
        Weekday::Sunday => t("Sunday"),
    }
}

/// The seven short weekday names of a week starting on `start`.
pub fn week_header(start: WeekStart) -> Vec<String> {
    let first = start.weekday().index_from_monday();
    (0..7).map(|i| weekday_short(Weekday::from_index_from_monday((first + i) % 7))).collect()
}

/// "December 2026".
pub fn month_title(year: i32, month: u32) -> String {
    tf("{month} {year}", &[("month", month_name(month)), ("year", year.to_string())])
}

/// "14 December".
pub fn day_month(day: Day) -> String {
    tf("{day} {month}", &[("day", day.day.to_string()), ("month", month_in_date(day.month))])
}

/// "14 December 2026".
pub fn date(day: Day) -> String {
    tf("{day} {month} {year}", &[("day", day.day.to_string()), ("month", month_in_date(day.month)), ("year", day.year.to_string())])
}

/// "Sunday, 20 December 2026".
pub fn long_date(day: Day) -> String {
    tf("{weekday}, {date}", &[("weekday", weekday_long(day.weekday())), ("date", date(day))])
}

/// "Mon 14" (day and week column headers).
pub fn column_label(day: Day) -> String {
    tf("{weekday} {day}", &[("weekday", weekday_short(day.weekday())), ("day", day.day.to_string())])
}

/// A week's title: "14–20 December 2026", "28 December 2026 – 3 January 2027", "30 November – 6 December 2026".
pub fn week_title(first: Day, last: Day) -> String {
    if first.year != last.year {
        tf("{from} – {to}", &[("from", date(first)), ("to", date(last))])
    } else if first.month != last.month {
        tf("{from} – {to} {year}", &[("from", day_month(first)), ("to", day_month(last)), ("year", first.year.to_string())])
    } else {
        tf(
            "{first}–{last} {month} {year}",
            &[
                ("first", first.day.to_string()),
                ("last", last.day.to_string()),
                ("month", month_in_date(first.month)),
                ("year", first.year.to_string()),
            ],
        )
    }
}

/// A time of day: "09:00" or "9:00 AM".
pub fn time(minute: u32, hour24: bool) -> String {
    let (h, m) = (minute / 60 % 24, minute % 60);
    if hour24 {
        format!("{h:02}:{m:02}")
    } else {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let mark = if h < 12 { t("AM") } else { t("PM") };
        format!("{h12}:{m:02} {mark}")
    }
}

/// Hour labels of the day and week grid: "09:00" or "9 AM".
pub fn hour_labels(hour24: bool) -> Vec<String> {
    (0..24u32)
        .map(|h| {
            if hour24 {
                format!("{h:02}:00")
            } else {
                let h12 = if h % 12 == 0 { 12 } else { h % 12 };
                format!("{h12} {}", if h < 12 { t("AM") } else { t("PM") })
            }
        })
        .collect()
}

/// "09:00–10:00".
pub fn time_range(start_minute: u32, end_minute: u32, hour24: bool) -> String {
    format!("{}–{}", time(start_minute, hour24), time(end_minute, hour24))
}

/// Minutes from midnight of a wall-clock number.
pub fn minute_of(wall: i64) -> u32 {
    (wall.rem_euclid(86_400) / 60) as u32
}

/// When an occurrence happens, for the details and search results: "Sunday, 20 December 2026 · 09:00–10:00",
/// "Sunday, 20 December 2026 · All day", "20 December 2026 – 22 December 2026".
pub fn when(start_local: i64, end_local: i64, all_day: bool, hour24: bool) -> String {
    let first = Day::from_wall(start_local);
    if all_day {
        let last = Day::from_wall((end_local - 1).max(start_local));
        if last == first {
            format!("{} · {}", long_date(first), t("All day"))
        } else {
            format!("{} – {}", date(first), date(last))
        }
    } else {
        let last = Day::from_wall((end_local - 1).max(start_local));
        if last == first {
            format!("{} · {}", long_date(first), time_range(minute_of(start_local), minute_of(end_local), hour24))
        } else {
            format!("{} {} – {} {}", date(first), time(minute_of(start_local), hour24), date(last), time(minute_of(end_local), hour24))
        }
    }
}

/// The first day of the week used by default for the interface language.
pub fn default_week_start(language: &str) -> WeekStart {
    match language {
        "ja" | "ko" | "th" | "fil" | "zh-Hant" | "pt" => WeekStart::Sunday,
        "ar" => WeekStart::Saturday,
        _ => WeekStart::Monday,
    }
}

/// Whether the interface language usually writes times in 12-hour form.
pub fn default_hour24(language: &str) -> bool {
    !matches!(language, "fil" | "ko" | "ar")
}
