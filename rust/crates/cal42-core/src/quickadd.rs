//! Quick add: a phrase becomes an event ("Lunch with Ira tomorrow at 1pm", "Созвон завтра в 15:00 на 30 минут").
//! A port of the Mac/iOS `QuickAddParser` (English and Russian words).

use crate::time::{naive_from_wall, Day};
use chrono::Timelike;
use serde::{Deserialize, Serialize};

/// Result of [`parse_quick_add`]; times are wall clock in the zone `now` was given in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickAdd {
    /// The words that were not part of the date or time, first letter capitalized; "" when nothing is left
    /// (the UI shows its localized "New event").
    pub title: String,
    pub start: i64,
    pub end: i64,
}

fn day_word(t: &str) -> Option<i64> {
    Some(match t {
        "today" | "tonight" | "сегодня" => 0,
        "tomorrow" | "tmrw" | "завтра" => 1,
        "послезавтра" => 2,
        _ => return None,
    })
}

/// Monday = 0.
fn weekday_word(t: &str) -> Option<i64> {
    Some(match t {
        "mon" | "monday" | "пн" | "понедельник" => 0,
        "tue" | "tues" | "tuesday" | "вт" | "вторник" => 1,
        "wed" | "wednesday" | "ср" | "среда" | "среду" => 2,
        "thu" | "thur" | "thurs" | "thursday" | "чт" | "четверг" => 3,
        "fri" | "friday" | "пт" | "пятница" | "пятницу" => 4,
        "sat" | "saturday" | "сб" | "суббота" | "субботу" => 5,
        "sun" | "sunday" | "вс" | "воскресенье" => 6,
        _ => return None,
    })
}

const TIME_PREP: &[&str] = &["at", "@", "в", "во", "by"];
const DAY_PREP: &[&str] = &["on", "в", "во", "this", "next"];
const RANGE_FROM: &[&str] = &["from", "с", "со"];
const RANGE_TO: &[&str] = &["to", "until", "till", "до", "по", "-", "–"];
const DURATION_WORDS: &[&str] = &["for", "на"];
const AMPM: &[&str] = &["am", "pm", "a.m.", "p.m."];

/// Hour and minute from "13", "13:30", "1pm", "1:30pm", "9.30", "noon"; the flag says `next` ("pm") was used.
fn time(raw: &str, next: Option<&str>) -> Option<(u32, u32, bool)> {
    let mut s = raw.to_lowercase();
    if s == "noon" || s == "полдень" {
        return Some((12, 0, false));
    }
    if s == "midnight" || s == "полночь" {
        return Some((0, 0, false));
    }
    let mut used_next = false;
    let mut suffix = ' ';
    for sfx in AMPM {
        if s.ends_with(sfx) {
            suffix = sfx.chars().next().unwrap_or(' ');
            s.truncate(s.len() - sfx.len());
            break;
        }
    }
    if suffix == ' ' {
        if let Some(n) = next
            .map(str::to_lowercase)
            .filter(|n| AMPM.contains(&n.as_str()))
        {
            suffix = n.chars().next().unwrap_or(' ');
            used_next = true;
        }
    }
    let parts: Vec<&str> = s.split([':', '.']).filter(|p| !p.is_empty()).collect();
    if !(1..=2).contains(&parts.len())
        || !parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
        || parts[0].len() > 2
    {
        return None;
    }
    if parts.len() == 2 && parts[1].len() != 2 {
        return None;
    }
    let mut h: u32 = parts[0].parse().ok()?;
    let m: u32 = if parts.len() == 2 {
        parts[1].parse().ok()?
    } else {
        0
    };
    if suffix == 'p' && h < 12 {
        h += 12;
    }
    if suffix == 'a' && h == 12 {
        h = 0;
    }
    (h <= 23 && m <= 59).then_some((h, m, used_next))
}

/// Minutes from "2 hours", "30 min", "1h", "90m", "2 часа", "30 минут"; and how many tokens were used.
fn duration(tokens: &[String], i: usize) -> Option<(i64, usize)> {
    let t = tokens.get(i)?;
    let unit = |u: &str| -> Option<f64> {
        if u.starts_with('h') || u.starts_with('ч') {
            Some(60.0)
        } else if u.starts_with('m') || u.starts_with("мин") {
            Some(1.0)
        } else {
            None
        }
    };
    if let (Ok(n), Some(u)) = (t.parse::<f64>(), tokens.get(i + 1).and_then(|u| unit(u))) {
        return Some(((n * u) as i64, 2));
    }
    let digits: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if !digits.is_empty() {
        if let (Ok(n), Some(u)) = (digits.parse::<f64>(), unit(&t[digits.len()..])) {
            return Some(((n * u) as i64, 1));
        }
    }
    if (t == "an" || t == "a" || t == "час")
        && tokens.get(i + 1).and_then(|u| unit(u)) == Some(60.0)
    {
        return Some((60, 2));
    }
    if t == "час" {
        return Some((60, 1));
    }
    None
}

/// Parses a phrase relative to `now` (wall clock). `None` for an empty phrase.
pub fn parse_quick_add(text: &str, now: i64) -> Option<QuickAdd> {
    let original: Vec<&str> = text.split_whitespace().collect();
    if original.is_empty() {
        return None;
    }
    let tokens: Vec<String> = original
        .iter()
        .map(|t| t.to_lowercase().trim_matches([',', ';']).to_string())
        .collect();
    let n = tokens.len();
    let mut used = vec![false; n];
    let mut day_offset: Option<i64> = None;
    let mut start_time: Option<(u32, u32)> = None;
    let mut end_time: Option<(u32, u32)> = None;
    let mut minutes: Option<i64> = None;
    let today = Day::from_wall(now);
    let is = |set: &[&str], t: &str| set.contains(&t);

    let mut i = 0;
    while i < n {
        let t = tokens[i].as_str();
        let mark_prep = |used: &mut Vec<bool>, set: &[&str]| {
            if i > 0 && !used[i - 1] && set.contains(&tokens[i - 1].as_str()) {
                used[i - 1] = true;
            }
        };
        if t == "day" && i + 2 < n && tokens[i + 1] == "after" && tokens[i + 2] == "tomorrow" {
            day_offset = Some(2);
            used[i..i + 3].iter_mut().for_each(|u| *u = true);
            i += 3;
            continue;
        }
        if let Some(d) = day_word(t) {
            day_offset = Some(d);
            used[i] = true;
            mark_prep(&mut used, DAY_PREP);
            i += 1;
            continue;
        }
        if let Some(wd) = weekday_word(t) {
            let current = today.weekday().index_from_monday() as i64;
            let mut delta = (wd - current + 7) % 7;
            if i > 0 && tokens[i - 1] == "next" && delta == 0 {
                delta = 7;
            }
            day_offset = Some(delta);
            used[i] = true;
            mark_prep(&mut used, DAY_PREP);
            i += 1;
            continue;
        }
        // "13-15", "1pm-2:30pm", "13:00–14:30"
        if start_time.is_none() {
            if let Some((dash, _)) = t
                .char_indices()
                .find(|(k, c)| *k > 0 && (*c == '-' || *c == '–'))
            {
                let a = &t[..dash];
                let b = &t[dash + t[dash..].chars().next().map_or(1, char::len_utf8)..];
                let a_full = if b.ends_with("pm") && !a.ends_with('m') {
                    format!("{a}pm")
                } else {
                    a.to_string()
                };
                if let (Some(tb), Some(ta)) = (time(b, None), time(&a_full, None)) {
                    start_time = Some((ta.0, ta.1));
                    end_time = Some((tb.0, tb.1));
                    used[i] = true;
                    let mut set: Vec<&str> = TIME_PREP.to_vec();
                    set.extend(RANGE_FROM);
                    mark_prep(&mut used, &set);
                    i += 1;
                    continue;
                }
            }
        }
        // "from 13 to 15", "с 13 до 15"
        if is(RANGE_FROM, t) && i + 3 < n && is(RANGE_TO, &tokens[i + 2]) {
            if let (Some(ta), Some(tb)) = (time(&tokens[i + 1], None), time(&tokens[i + 3], None)) {
                start_time = Some((ta.0, ta.1));
                end_time = Some((tb.0, tb.1));
                used[i..i + 4].iter_mut().for_each(|u| *u = true);
                i += 4;
                continue;
            }
        }
        // "for 2 hours", "на 30 минут"
        if is(DURATION_WORDS, t) {
            if let Some((m, k)) = duration(&tokens, i + 1) {
                minutes = Some(m);
                used[i..=i + k].iter_mut().for_each(|u| *u = true);
                i += 1 + k;
                continue;
            }
        }
        // "at 13", "в 13", or a self-evident time ("13:30", "1pm")
        let after_prep = i > 0 && is(TIME_PREP, &tokens[i - 1]) && !used[i - 1];
        let self_evident = t.contains(':')
            || t.ends_with("am")
            || t.ends_with("pm")
            || t == "noon"
            || t == "полдень"
            || (i + 1 < n && (tokens[i + 1] == "am" || tokens[i + 1] == "pm"));
        if start_time.is_none() && (after_prep || self_evident) {
            if let Some(tm) = time(t, tokens.get(i + 1).map(String::as_str)) {
                start_time = Some((tm.0, tm.1));
                used[i] = true;
                if after_prep {
                    used[i - 1] = true;
                }
                if tm.2 {
                    used[i + 1] = true;
                    i += 1;
                }
                // "at 13 to 15"
                if i + 2 < n && is(RANGE_TO, &tokens[i + 1]) {
                    if let Some(tb) = time(&tokens[i + 2], None) {
                        end_time = Some((tb.0, tb.1));
                        used[i + 1] = true;
                        used[i + 2] = true;
                        i += 2;
                    }
                }
                i += 1;
                continue;
            }
        }
        i += 1;
    }

    let day = today.add_days(day_offset.unwrap_or(0));
    let start = if let Some((h, m)) = start_time {
        day.at(h, m)
    } else if day_offset.unwrap_or(0) == 0 {
        // Today without a time: the next full hour.
        let next = naive_from_wall(now + 3600);
        Day::from_naive(next.date()).at(next.hour(), 0)
    } else {
        day.at(9, 0)
    };
    let mut end = start + minutes.unwrap_or(60) * 60;
    if let Some((h, m)) = end_time {
        let e = day.at(h, m);
        if e > start {
            end = e;
        }
    }

    let mut words: Vec<&str> = original
        .iter()
        .zip(&used)
        .filter(|(_, u)| !**u)
        .map(|(w, _)| *w)
        .collect();
    while let Some(last) = words.last().map(|w| w.to_lowercase()) {
        let l = last.as_str();
        if is(TIME_PREP, l) || is(DAY_PREP, l) || is(DURATION_WORDS, l) || is(RANGE_FROM, l) {
            words.pop();
        } else {
            break;
        }
    }
    let joined = words.join(" ");
    let title = joined.trim_matches(|c: char| c.is_whitespace() || c == ',' || c == ';');
    let mut chars = title.chars();
    let title = match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    };
    Some(QuickAdd { title, start, end })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{format_wall, parse_wall};

    fn qa(s: &str) -> (String, String, String) {
        // Wednesday 2026-12-16 10:20.
        let now = parse_wall("2026-12-16T10:20").unwrap();
        let r = parse_quick_add(s, now).unwrap();
        (r.title, format_wall(r.start), format_wall(r.end))
    }

    #[test]
    fn english_phrases() {
        assert_eq!(
            qa("Lunch with Ira tomorrow at 1pm"),
            (
                "Lunch with Ira".into(),
                "2026-12-17T13:00:00".into(),
                "2026-12-17T14:00:00".into()
            )
        );
        assert_eq!(
            qa("call mom friday 18:30 for 30 min").1,
            "2026-12-18T18:30:00"
        );
        assert_eq!(
            qa("call mom friday 18:30 for 30 min").2,
            "2026-12-18T19:00:00"
        );
        assert_eq!(qa("review next wed 9-11am").1, "2026-12-23T09:00:00");
        assert_eq!(qa("review next wed 9-11am").2, "2026-12-23T11:00:00");
        assert_eq!(qa("Gym").1, "2026-12-16T11:00:00");
        assert_eq!(qa("Dentist on monday").1, "2026-12-21T09:00:00");
        assert_eq!(
            qa("standup at 9 am"),
            (
                "Standup".into(),
                "2026-12-16T09:00:00".into(),
                "2026-12-16T10:00:00".into()
            )
        );
        assert!(parse_quick_add("   ", 0).is_none());
    }

    #[test]
    fn russian_phrases() {
        assert_eq!(
            qa("созвон завтра в 15:00 на 30 минут"),
            (
                "Созвон".into(),
                "2026-12-17T15:00:00".into(),
                "2026-12-17T15:30:00".into()
            )
        );
        assert_eq!(qa("встреча в пятницу с 13 до 15").1, "2026-12-18T13:00:00");
        assert_eq!(qa("встреча в пятницу с 13 до 15").2, "2026-12-18T15:00:00");
        assert_eq!(qa("послезавтра в 10").0, "");
    }
}
