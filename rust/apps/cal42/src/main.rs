//! CAL42 cross-platform desktop application (Linux egui42 + Windows win42).
use cal42_core::{export_ics, parse_ics, CalendarEvent};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use suite42_app::App;

const ACT_NEW: u16 = 220;
const ACT_ATTACH_CALL: u16 = 221;
const ACT_DELETE: u16 = 222;
const ACT_UNDO: u16 = 4;
const ACT_REDO: u16 = 5;

struct Cal42App {
    events: Vec<CalendarEvent>,
    selected: usize,
    dirty: bool,
    undo: Vec<(Vec<CalendarEvent>, usize)>,
    redo: Vec<(Vec<CalendarEvent>, usize)>,
    note: String,
}

impl Cal42App {
    fn new() -> Self {
        let sample = CalendarEvent {
            id: "ev-welcome@off42.cc".into(),
            title: "Team Sync".into(),
            start_iso: "2026-12-19T10:00".into(),
            end_iso: "2026-12-19T11:00".into(),
            location: "COM42".into(),
            notes: "Open any .ics file or add events and export standard iCalendar (.ics).".into(),
            call_url: Some("https://com.off42.cc/join/team-sync".into()),
            calendar_name: "Personal".into(),
        };
        Self {
            events: vec![sample],
            selected: 0,
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            note: "Ready".into(),
        }
    }

    fn snapshot(&mut self) {
        self.undo.push((self.events.clone(), self.selected));
        if self.undo.len() > 50 { self.undo.remove(0); }
        self.redo.clear();
        self.dirty = true;
    }

    fn now_hex() -> String {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(42);
        format!("{:06x}", n & 0xff_ffff)
    }
}

impl App for Cal42App {
    fn name(&self) -> &'static str { "CAL42" }
    fn extension(&self) -> &'static str { "ics" }
    fn format_name(&self) -> &'static str { "iCalendar (.ics)" }
    fn actions(&self) -> &'static [(u16, &'static str)] {
        &[
            (ACT_NEW, "New Event"),
            (ACT_ATTACH_CALL, "Attach COM42 Call"),
            (ACT_DELETE, "Delete Event"),
        ]
    }

    fn items(&self) -> Vec<String> {
        self.events
            .iter()
            .map(|e| format!("{} — {}", e.start_iso.replace('T', " "), e.title))
            .collect()
    }

    fn text(&self) -> String {
        let Some(e) = self.events.get(self.selected) else { return String::new(); };
        format!(
            "Title: {}\nStart: {}\nEnd: {}\nLocation: {}\nCall: {}\n\n{}",
            e.title,
            e.start_iso,
            e.end_iso,
            e.location,
            e.call_url.as_deref().unwrap_or(""),
            e.notes
        )
    }

    fn status(&self) -> String {
        format!("CAL42 · {} events · {}", self.events.len(), self.note)
    }

    fn dirty(&self) -> bool { self.dirty }
    fn can_undo(&self) -> bool { !self.undo.is_empty() }
    fn can_redo(&self) -> bool { !self.redo.is_empty() }

    fn open(&mut self, path: &Path) -> Result<(), String> {
        let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed = parse_ics(&raw);
        self.snapshot();
        self.events = parsed;
        self.selected = 0;
        self.dirty = false;
        self.note = format!("Opened {} ({} events)", path.display(), self.events.len());
        Ok(())
    }

    fn save(&mut self, path: &Path) -> Result<(), String> {
        let ics = export_ics(&self.events);
        fs::write(path, ics).map_err(|e| format!("{}: {e}", path.display()))?;
        self.dirty = false;
        self.note = format!("Saved {}", path.display());
        Ok(())
    }

    fn edit(&mut self, text: String) -> Result<(), String> {
        if self.events.is_empty() { return Ok(()); }
        self.snapshot();
        let ev = &mut self.events[self.selected];
        let norm = text.replace("\r\n", "\n");
        let (head, body) = norm.split_once("\n\n").unwrap_or((&norm, ""));
        for line in head.lines() {
            if let Some(v) = line.strip_prefix("Title:") { ev.title = v.trim().into(); }
            else if let Some(v) = line.strip_prefix("Start:") { ev.start_iso = v.trim().into(); }
            else if let Some(v) = line.strip_prefix("End:") { ev.end_iso = v.trim().into(); }
            else if let Some(v) = line.strip_prefix("Location:") { ev.location = v.trim().into(); }
            else if let Some(v) = line.strip_prefix("Call:") {
                let u = v.trim();
                ev.call_url = if u.is_empty() { None } else { Some(u.into()) };
            }
        }
        ev.notes = body.into();
        self.note = "Updated event".into();
        Ok(())
    }

    fn select(&mut self, index: usize) {
        if index < self.events.len() { self.selected = index; }
    }

    fn action(&mut self, id: u16) -> Result<(), String> {
        match id {
            ACT_UNDO => {
                if let Some((prev, sel)) = self.undo.pop() {
                    self.redo.push((self.events.clone(), self.selected));
                    self.events = prev;
                    self.selected = sel.min(self.events.len().saturating_sub(1));
                }
            }
            ACT_REDO => {
                if let Some((next, sel)) = self.redo.pop() {
                    self.undo.push((self.events.clone(), self.selected));
                    self.events = next;
                    self.selected = sel.min(self.events.len().saturating_sub(1));
                }
            }
            ACT_NEW => {
                self.snapshot();
                self.events.push(CalendarEvent {
                    id: format!("ev-{}@off42.cc", Self::now_hex()),
                    title: "New Event".into(),
                    start_iso: "2026-12-20T10:00".into(),
                    end_iso: "2026-12-20T11:00".into(),
                    location: String::new(),
                    notes: String::new(),
                    call_url: None,
                    calendar_name: "Personal".into(),
                });
                self.selected = self.events.len() - 1;
                self.note = "Event added".into();
            }
            ACT_ATTACH_CALL => {
                if let Some(ev) = self.events.get_mut(self.selected) {
                    let url = format!("https://com.off42.cc/join/cal-{}", Self::now_hex());
                    ev.call_url = Some(url.clone());
                    self.dirty = true;
                    self.note = format!("Attached {url}");
                }
            }
            ACT_DELETE => {
                if !self.events.is_empty() {
                    self.snapshot();
                    self.events.remove(self.selected);
                    if self.selected >= self.events.len() && self.selected > 0 { self.selected -= 1; }
                    self.note = "Event deleted".into();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    let app = Box::new(Cal42App::new());
    #[cfg(windows)]
    win42::run(app);
    #[cfg(not(windows))]
    egui42::run(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ics_save_and_open() {
        let mut app = Cal42App::new();
        app.action(ACT_NEW).unwrap();
        app.action(ACT_ATTACH_CALL).unwrap();
        let tmp = std::env::temp_dir().join("cal42-app-test.ics");
        app.save(&tmp).unwrap();
        let mut app2 = Cal42App::new();
        app2.open(&tmp).unwrap();
        assert_eq!(app2.items().len(), 2);
        let _ = fs::remove_file(&tmp);
    }
}
