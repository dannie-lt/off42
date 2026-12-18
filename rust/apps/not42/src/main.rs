//! NOT42 cross-platform desktop application (Linux egui42 + Windows win42).
use not42_core::analyze_markdown;
use std::fs;
use std::path::Path;
use suite42_app::App;

const ACT_NEW: u16 = 230;
const ACT_ADD_TASK: u16 = 231;
const ACT_DELETE: u16 = 232;
const ACT_UNDO: u16 = 4;
const ACT_REDO: u16 = 5;

struct Not42App {
    notes: Vec<(String, String)>, // (id, markdown)
    selected: usize,
    dirty: bool,
    undo: Vec<(Vec<(String, String)>, usize)>,
    redo: Vec<(Vec<(String, String)>, usize)>,
    note: String,
}

impl Not42App {
    fn new() -> Self {
        Self {
            notes: vec![(
                "welcome".into(),
                "# Welcome to NOT42\n\n#off42 #notes\n\n- [x] Plain local Markdown\n- [ ] Add [[Wiki-Links]] and #tags\n".into(),
            )],
            selected: 0,
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            note: "Ready".into(),
        }
    }

    fn snapshot(&mut self) {
        self.undo.push((self.notes.clone(), self.selected));
        if self.undo.len() > 50 { self.undo.remove(0); }
        self.redo.clear();
        self.dirty = true;
    }
}

impl App for Not42App {
    fn name(&self) -> &'static str { "NOT42" }
    fn extension(&self) -> &'static str { "md" }
    fn format_name(&self) -> &'static str { "Markdown Note (.md)" }
    fn actions(&self) -> &'static [(u16, &'static str)] {
        &[
            (ACT_NEW, "New Note"),
            (ACT_ADD_TASK, "Insert Checklist Item"),
            (ACT_DELETE, "Delete Note"),
        ]
    }

    fn items(&self) -> Vec<String> {
        self.notes
            .iter()
            .map(|(id, body)| {
                let m = analyze_markdown(id, body);
                if m.tags.is_empty() {
                    m.title
                } else {
                    format!("{} (#{})", m.title, m.tags.join(" #"))
                }
            })
            .collect()
    }

    fn text(&self) -> String {
        self.notes.get(self.selected).map(|(_, b)| b.clone()).unwrap_or_default()
    }

    fn status(&self) -> String {
        if let Some((id, body)) = self.notes.get(self.selected) {
            let m = analyze_markdown(id, body);
            return format!(
                "NOT42 · {} tags · {} links · {}/{} tasks · {}",
                m.tags.len(),
                m.links.len(),
                m.done_tasks,
                m.open_tasks + m.done_tasks,
                self.note
            );
        }
        format!("NOT42 · {}", self.note)
    }

    fn dirty(&self) -> bool { self.dirty }
    fn can_undo(&self) -> bool { !self.undo.is_empty() }
    fn can_redo(&self) -> bool { !self.redo.is_empty() }

    fn open(&mut self, path: &Path) -> Result<(), String> {
        let body = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("note").to_string();
        self.snapshot();
        self.notes.insert(0, (id, body));
        self.selected = 0;
        self.dirty = false;
        self.note = format!("Opened {}", path.display());
        Ok(())
    }

    fn save(&mut self, path: &Path) -> Result<(), String> {
        let (_, body) = self.notes.get(self.selected).ok_or("No note selected")?;
        fs::write(path, body).map_err(|e| format!("{}: {e}", path.display()))?;
        self.dirty = false;
        self.note = format!("Saved {}", path.display());
        Ok(())
    }

    fn edit(&mut self, text: String) -> Result<(), String> {
        if self.notes.is_empty() { return Ok(()); }
        self.snapshot();
        self.notes[self.selected].1 = text;
        self.note = "Edited".into();
        Ok(())
    }

    fn select(&mut self, index: usize) {
        if index < self.notes.len() { self.selected = index; }
    }

    fn action(&mut self, id: u16) -> Result<(), String> {
        match id {
            ACT_UNDO => {
                if let Some((prev, sel)) = self.undo.pop() {
                    self.redo.push((self.notes.clone(), self.selected));
                    self.notes = prev;
                    self.selected = sel.min(self.notes.len().saturating_sub(1));
                }
            }
            ACT_REDO => {
                if let Some((next, sel)) = self.redo.pop() {
                    self.undo.push((self.notes.clone(), self.selected));
                    self.notes = next;
                    self.selected = sel.min(self.notes.len().saturating_sub(1));
                }
            }
            ACT_NEW => {
                self.snapshot();
                let n = self.notes.len() + 1;
                self.notes.insert(0, (format!("note-{n}"), "# New Note\n\n- [ ] \n".into()));
                self.selected = 0;
                self.note = "Note created".into();
            }
            ACT_ADD_TASK => {
                if let Some((_, body)) = self.notes.get_mut(self.selected) {
                    if !body.ends_with('\n') { body.push('\n'); }
                    body.push_str("- [ ] ");
                    self.dirty = true;
                    self.note = "Task added".into();
                }
            }
            ACT_DELETE => {
                if !self.notes.is_empty() {
                    self.snapshot();
                    self.notes.remove(self.selected);
                    if self.selected >= self.notes.len() && self.selected > 0 { self.selected -= 1; }
                    self.note = "Note deleted".into();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    let app = Box::new(Not42App::new());
    #[cfg(windows)]
    win42::run(app);
    #[cfg(not(windows))]
    egui42::run(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_and_roundtrips_markdown_note() {
        let mut app = Not42App::new();
        app.action(ACT_NEW).unwrap();
        app.edit("# Sprint\n#dev [[COM42]]\n- [ ] Ship\n".into()).unwrap();
        assert!(app.status().contains("1 tags"));
        assert!(app.status().contains("1 links"));
        let tmp = std::env::temp_dir().join("not42-app-test.md");
        app.save(&tmp).unwrap();
        let mut app2 = Not42App::new();
        app2.open(&tmp).unwrap();
        assert!(app2.text().contains("[[COM42]]"));
        let _ = fs::remove_file(&tmp);
    }
}
