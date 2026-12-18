//! COM42 cross-platform desktop application (Linux egui42 + Windows win42).
use com42_core::{invite_url, sanitize_slug, ChatMessage, ComStore, Room, RoomKind};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use suite42_app::App;

const COM_BASE: &str = "https://com.off42.cc";
const ACT_NEW_VOICE: u16 = 210;
const ACT_NEW_VIDEO: u16 = 211;
const ACT_OPEN_CALL: u16 = 212;
const ACT_OPEN_VOICE: u16 = 213;
const ACT_UNDO: u16 = 4;
const ACT_REDO: u16 = 5;

struct Com42App {
    store: ComStore,
    selected: usize,
    dirty: bool,
    undo: Vec<ComStore>,
    redo: Vec<ComStore>,
    note: String,
}

impl Com42App {
    fn new() -> Self {
        let mut store = ComStore::default();
        store.config.public_base_url = COM_BASE.into();
        store.rooms.push(Room {
            id: "room-general".into(),
            slug: "general".into(),
            title: "General".into(),
            kind: RoomKind::Channel,
            unread: 0,
            active_call_participants: Vec::new(),
        });
        Self {
            store,
            selected: 0,
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            note: "Ready (com.off42.cc)".into(),
        }
    }

    fn snapshot(&mut self) {
        self.undo.push(self.store.clone());
        if self.undo.len() > 50 { self.undo.remove(0); }
        self.redo.clear();
        self.dirty = true;
    }

    fn current_room(&self) -> Option<&Room> {
        self.store.rooms.get(self.selected)
    }

    fn open_in_browser(url: &str) {
        #[cfg(target_os = "macos")]
        let _ = Command::new("open").arg(url).spawn();
        #[cfg(target_os = "linux")]
        let _ = Command::new("xdg-open").arg(url).spawn();
        #[cfg(target_os = "windows")]
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }

    fn random_slug() -> String {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(42);
        format!("call-{:06x}", n & 0xff_ffff)
    }
}

impl App for Com42App {
    fn name(&self) -> &'static str { "COM42" }
    fn extension(&self) -> &'static str { "json" }
    fn format_name(&self) -> &'static str { "COM42 Workspace (.json)" }
    fn actions(&self) -> &'static [(u16, &'static str)] {
        &[
            (ACT_NEW_VOICE, "New Voice Room"),
            (ACT_NEW_VIDEO, "New Video Room"),
            (ACT_OPEN_VOICE, "Join Voice Call"),
            (ACT_OPEN_CALL, "Join Video Call"),
        ]
    }

    fn items(&self) -> Vec<String> {
        self.store
            .rooms
            .iter()
            .map(|r| format!("{} (/join/{})", r.title, r.slug))
            .collect()
    }

    fn text(&self) -> String {
        let Some(r) = self.current_room() else {
            return String::new();
        };
        let url = invite_url(&self.store.config.public_base_url, &r.slug);
        let mut out = format!("Room: {}\nVoice: {}?audioOnly=1\nVideo: {}\n\n", r.title, url, url);
        for m in self.store.messages_for(&r.id, "") {
            out.push_str(&format!("[{}] {}: {}\n", m.timestamp_iso, m.sender, m.body));
        }
        out
    }

    fn status(&self) -> String {
        format!("COM42 · {} rooms · {}", self.store.rooms.len(), self.note)
    }

    fn dirty(&self) -> bool { self.dirty }
    fn can_undo(&self) -> bool { !self.undo.is_empty() }
    fn can_redo(&self) -> bool { !self.redo.is_empty() }

    fn open(&mut self, path: &Path) -> Result<(), String> {
        let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed: ComStore = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        self.snapshot();
        self.store = parsed;
        self.selected = 0;
        self.dirty = false;
        self.note = format!("Opened {}", path.display());
        Ok(())
    }

    fn save(&mut self, path: &Path) -> Result<(), String> {
        let raw = serde_json::to_string_pretty(&self.store).map_err(|e| e.to_string())?;
        fs::write(path, raw).map_err(|e| format!("{}: {e}", path.display()))?;
        self.dirty = false;
        self.note = format!("Saved {}", path.display());
        Ok(())
    }

    fn edit(&mut self, text: String) -> Result<(), String> {
        let Some(room_id) = self.current_room().map(|r| r.id.clone()) else {
            return Ok(());
        };
        let line = text.lines().last().unwrap_or("").trim();
        if line.is_empty() || line.starts_with("Room:") || line.starts_with("Voice:") || line.starts_with("Video:") {
            return Ok(());
        }
        self.snapshot();
        self.store.add_message(ChatMessage {
            id: format!("m-{}", self.store.messages.len() + 1),
            room_id,
            sender: self.store.config.display_name.clone(),
            body: line.to_string(),
            timestamp_iso: "now".into(),
            attachment_name: None,
            is_system: false,
        });
        self.note = "Message added".into();
        Ok(())
    }

    fn select(&mut self, index: usize) {
        if index < self.store.rooms.len() {
            self.selected = index;
        }
    }

    fn action(&mut self, id: u16) -> Result<(), String> {
        match id {
            ACT_UNDO => {
                if let Some(prev) = self.undo.pop() {
                    self.redo.push(self.store.clone());
                    self.store = prev;
                    self.selected = self.selected.min(self.store.rooms.len().saturating_sub(1));
                }
            }
            ACT_REDO => {
                if let Some(next) = self.redo.pop() {
                    self.undo.push(self.store.clone());
                    self.store = next;
                    self.selected = self.selected.min(self.store.rooms.len().saturating_sub(1));
                }
            }
            ACT_NEW_VOICE | ACT_NEW_VIDEO => {
                self.snapshot();
                let slug = sanitize_slug(&Self::random_slug());
                let is_voice = id == ACT_NEW_VOICE;
                self.store.rooms.insert(0, Room {
                    id: format!("room-{slug}"),
                    slug: slug.clone(),
                    title: if is_voice { format!("Voice {slug}") } else { format!("Video {slug}") },
                    kind: RoomKind::Meeting,
                    unread: 0,
                    active_call_participants: Vec::new(),
                });
                self.selected = 0;
                let mut url = invite_url(&self.store.config.public_base_url, &slug);
                if is_voice { url.push_str("?audioOnly=1"); }
                self.note = format!("Created {url}");
            }
            ACT_OPEN_VOICE | ACT_OPEN_CALL => {
                if let Some(r) = self.current_room() {
                    let mut url = invite_url(&self.store.config.public_base_url, &r.slug);
                    if id == ACT_OPEN_VOICE { url.push_str("?audioOnly=1"); }
                    Self::open_in_browser(&url);
                    self.note = format!("Opened {url}");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    let app = Box::new(Com42App::new());
    #[cfg(windows)]
    win42::run(app);
    #[cfg(not(windows))]
    egui42::run(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_voice_and_video_rooms() {
        let mut app = Com42App::new();
        app.action(ACT_NEW_VOICE).unwrap();
        assert!(app.text().contains("https://com.off42.cc/join/"));
        assert!(app.text().contains("audioOnly=1"));
    }
}
