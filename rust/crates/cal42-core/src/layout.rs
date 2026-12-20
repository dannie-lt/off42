//! View geometry: month and week grids, side-by-side lanes for overlapping timed events in a day column, and rows of
//! all-day banners across a week. Everything is in dates and minutes; the UI localizes and draws.

use crate::model::Occurrence;
use crate::time::{Day, WeekStart, DAY_SECS};
use serde::{Deserialize, Serialize};

/// The seven days of the week containing `day`.
pub fn week_days(day: Day, week_start: WeekStart) -> Vec<Day> {
    let first = day.start_of_week(week_start);
    (0..7).map(|i| first.add_days(i)).collect()
}

/// Weeks of a month view: each row has seven days, starting on `week_start`; the first row contains the 1st and the
/// last the month's last day (4–6 rows). With `six_rows` the grid always has six rows (a steady layout).
pub fn month_grid(year: i32, month: u32, week_start: WeekStart, six_rows: bool) -> Vec<Vec<Day>> {
    let Some(first) = Day::new(year, month, 1) else {
        return Vec::new();
    };
    let last = Day::new(year, month, Day::days_in_month(year, month)).unwrap_or(first);
    let mut row_start = first.start_of_week(week_start);
    let mut rows = Vec::new();
    while row_start <= last || (six_rows && rows.len() < 6) {
        rows.push((0..7).map(|i| row_start.add_days(i)).collect());
        row_start = row_start.add_days(7);
    }
    rows
}

/// Placement of a timed event in a day column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutItem {
    /// Index into the input slice.
    pub index: u32,
    pub instance_id: String,
    /// 0-based lane within its group of overlapping events.
    pub lane: u32,
    /// Lanes in that group (the column is split into this many).
    pub lanes: u32,
    /// Minutes from the day's midnight, clipped to 0…1440 (events crossing midnight are cut).
    pub start_minute: i64,
    pub end_minute: i64,
}

/// Lanes for the timed occurrences that touch `day` (by `start_local`/`end_local`). Events shorter than
/// `min_minutes` are treated as that long when deciding overlaps (so a 5-minute event still gets room for its title).
/// All-day occurrences are skipped.
pub fn day_layout(occurrences: &[Occurrence], day: Day, min_minutes: i64) -> Vec<LayoutItem> {
    let day_start = day.midnight();
    let day_end = day_start + DAY_SECS;
    let mut items: Vec<(usize, i64, i64, i64)> = occurrences
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.all_day)
        .filter(|(_, o)| {
            o.start_local < day_end
                && (o.end_local > day_start
                    || (o.end_local == o.start_local && o.start_local >= day_start))
        })
        .map(|(i, o)| {
            let s = ((o.start_local - day_start).max(0)) / 60;
            let e = ((o.end_local.min(day_end) - day_start) / 60).max(s);
            (i, s, e, e.max(s + min_minutes.max(0)))
        })
        .collect();
    items.sort_by(|a, b| a.1.cmp(&b.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));

    let mut out = Vec::with_capacity(items.len());
    let mut cluster: Vec<(usize, i64, i64, u32)> = Vec::new();
    let mut lane_ends: Vec<i64> = Vec::new();
    let mut cluster_end = i64::MIN;
    let flush = |cluster: &mut Vec<(usize, i64, i64, u32)>,
                 lane_ends: &mut Vec<i64>,
                 out: &mut Vec<LayoutItem>| {
        let lanes = lane_ends.len().max(1) as u32;
        for (i, s, e, lane) in cluster.drain(..) {
            out.push(LayoutItem {
                index: i as u32,
                instance_id: occurrences[i].instance_id.clone(),
                lane,
                lanes,
                start_minute: s,
                end_minute: e,
            });
        }
        lane_ends.clear();
    };
    for (i, s, e, visual_end) in items {
        if s >= cluster_end {
            flush(&mut cluster, &mut lane_ends, &mut out);
            cluster_end = i64::MIN;
        }
        let lane = match lane_ends.iter().position(|end| *end <= s) {
            Some(free) => {
                lane_ends[free] = visual_end;
                free
            }
            None => {
                lane_ends.push(visual_end);
                lane_ends.len() - 1
            }
        };
        cluster.push((i, s, e, lane as u32));
        cluster_end = cluster_end.max(visual_end);
    }
    flush(&mut cluster, &mut lane_ends, &mut out);
    out
}

/// An all-day (or multi-day) bar across a row of days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllDayBanner {
    /// Index into the input slice.
    pub index: u32,
    pub instance_id: String,
    /// First column (0 = `first_day`).
    pub column: u32,
    /// Columns covered (≥ 1).
    pub span: u32,
    /// Stacking row (0 = top).
    pub row: u32,
    /// The event started before `first_day` / goes on after the last column (draw an open end).
    pub continues_before: bool,
    pub continues_after: bool,
}

/// Banners for the all-day occurrences in `days` columns starting at `first_day`. With `include_multi_day_timed`,
/// timed occurrences that cross midnight are shown as banners too (as most calendar apps do in week views).
pub fn all_day_banners(
    occurrences: &[Occurrence],
    first_day: Day,
    days: u32,
    include_multi_day_timed: bool,
) -> Vec<AllDayBanner> {
    let start = first_day.midnight();
    let end = first_day.add_days(i64::from(days)).midnight();
    let mut items: Vec<(usize, i64, i64)> = occurrences
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            o.all_day
                || (include_multi_day_timed
                    && Day::from_wall(o.start_local)
                        != Day::from_wall((o.end_local - 1).max(o.start_local)))
        })
        .filter(|(_, o)| o.start_local < end && o.end_local.max(o.start_local + 1) > start)
        .map(|(i, o)| {
            let first = Day::from_wall(o.start_local);
            let last = Day::from_wall((o.end_local - 1).max(o.start_local));
            (i, first_day.days_until(first), first_day.days_until(last))
        })
        .collect();
    // Earlier first, then longer, so long bars sit on top.
    items.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then((b.2 - b.1).cmp(&(a.2 - a.1)))
            .then(a.0.cmp(&b.0))
    });
    let mut row_ends: Vec<i64> = Vec::new();
    let mut out = Vec::new();
    for (i, f, l) in items {
        let col = f.max(0);
        let last = l.min(i64::from(days) - 1);
        let row = match row_ends.iter().position(|e| *e < col) {
            Some(r) => {
                row_ends[r] = last;
                r
            }
            None => {
                row_ends.push(last);
                row_ends.len() - 1
            }
        };
        out.push(AllDayBanner {
            index: i as u32,
            instance_id: occurrences[i].instance_id.clone(),
            column: col as u32,
            span: (last - col + 1).max(1) as u32,
            row: row as u32,
            continues_before: f < 0,
            continues_after: l >= i64::from(days),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_wall;

    fn occ(id: &str, s: &str, e: &str, all_day: bool) -> Occurrence {
        let (s, e) = (parse_wall(s).unwrap(), parse_wall(e).unwrap());
        Occurrence {
            event_id: id.into(),
            instance_id: id.into(),
            calendar_id: String::new(),
            title: id.into(),
            color: String::new(),
            start_utc: s,
            end_utc: e,
            start_local: s,
            end_local: e,
            all_day,
            recurrence_id: s,
            recurring: false,
            is_override: false,
            status: String::new(),
        }
    }

    #[test]
    fn month_grids() {
        let g = month_grid(2026, 2, WeekStart::Monday, false); // Feb 2026 starts on Sunday
        assert_eq!(g.len(), 5);
        assert_eq!(g[0][0], Day::new(2026, 1, 26).unwrap());
        assert_eq!(g[0][6], Day::new(2026, 2, 1).unwrap());
        assert_eq!(g[4][6], Day::new(2026, 3, 1).unwrap());
        let g = month_grid(2026, 2, WeekStart::Sunday, false);
        assert_eq!(g.len(), 4);
        assert_eq!(g[0][0], Day::new(2026, 2, 1).unwrap());
        assert_eq!(month_grid(2026, 2, WeekStart::Sunday, true).len(), 6);
        let w = week_days(Day::new(2026, 12, 20).unwrap(), WeekStart::Monday);
        assert_eq!(w[0], Day::new(2026, 12, 14).unwrap());
        assert_eq!(w[6], Day::new(2026, 12, 20).unwrap());
    }

    #[test]
    fn lanes() {
        let list = vec![
            occ("a", "2026-12-20T09:00", "2026-12-20T10:30", false),
            occ("b", "2026-12-20T09:30", "2026-12-20T10:00", false),
            occ("c", "2026-12-20T10:00", "2026-12-20T11:00", false),
            occ("d", "2026-12-20T12:00", "2026-12-20T12:05", false),
            occ("e", "2026-12-20T12:10", "2026-12-20T13:00", false),
            occ("n", "2026-12-19T23:00", "2026-12-20T01:00", false),
            occ("x", "2026-12-20T00:00", "2026-12-21T00:00", true),
        ];
        let day = Day::new(2026, 12, 20).unwrap();
        let l = day_layout(&list, day, 15);
        let get = |id: &str| l.iter().find(|x| x.instance_id == id).unwrap().clone();
        assert_eq!(l.len(), 6);
        assert_eq!((get("a").lane, get("a").lanes), (0, 2));
        assert_eq!((get("b").lane, get("b").lanes), (1, 2));
        assert_eq!((get("c").lane, get("c").lanes), (1, 2));
        // d is 5 minutes but drawn as 15: e overlaps it visually.
        assert_eq!((get("d").lanes, get("e").lane), (2, 1));
        assert_eq!((get("n").start_minute, get("n").end_minute), (0, 60));
        assert_eq!(get("a").start_minute, 540);
    }

    #[test]
    fn banners() {
        let list = vec![
            occ("trip", "2026-12-12T00:00", "2026-12-17T00:00", true), // Sat–Wed
            occ("hol", "2026-12-15T00:00", "2026-12-16T00:00", true),
            occ("conf", "2026-12-18T00:00", "2026-12-23T00:00", true),
            occ("night", "2026-12-16T22:00", "2026-12-17T02:00", false),
        ];
        let first = Day::new(2026, 12, 14).unwrap();
        let b = all_day_banners(&list, first, 7, false);
        assert_eq!(b.len(), 3);
        let trip = &b[0];
        assert_eq!(
            (
                trip.column,
                trip.span,
                trip.row,
                trip.continues_before,
                trip.continues_after
            ),
            (0, 3, 0, true, false)
        );
        let hol = b.iter().find(|x| x.instance_id == "hol").unwrap();
        assert_eq!((hol.column, hol.row), (1, 1));
        let conf = b.iter().find(|x| x.instance_id == "conf").unwrap();
        assert_eq!(
            (conf.column, conf.span, conf.row, conf.continues_after),
            (4, 3, 0, true)
        );
        assert_eq!(all_day_banners(&list, first, 7, true).len(), 4);
    }
}
