//! EML42 cross-platform desktop application (Linux egui42 + Windows win42).
use eml42_core::{compose_eml, parse_eml, EmailMessage, MailboxKind};
use std::fs;
use std::path::Path;
use suite42_app::App;

const ACT_NEW: u16 = 200;
const ACT_REPLY: u16 = 201;
const ACT_STAR: u16 = 202;
const ACT_DELETE: u16 = 203;
const ACT_UNDO: u16 = 4;
const ACT_REDO: u16 = 5;

struct Eml42App {
    messages: Vec<EmailMessage>,
    selected: usize,
    dirty: bool,
    undo: Vec<(Vec<EmailMessage>, usize)>,
    redo: Vec<(Vec<EmailMessage>, usize)>,
    note: String,
}

impl Eml42App {
    fn new() -> Self {
        let welcome = EmailMessage {
            id: "eml-welcome".into(),
            account_id: "local".into(),
            mailbox: MailboxKind::Inbox,
            uid: None,
            message_id: "<welcome@off42.cc>".into(),
            in_reply_to: None,
            from: "team@off42.cc".into(),
            to: "you@off42.cc".into(),
            cc: String::new(),
            subject: "Welcome to EML42".into(),
            date_iso: "2026-12-18T12:00:00Z".into(),
            text_body: "Open any .eml file, compose replies, and save standard RFC 5322 emails offline.".into(),
            html_body: None,
            attachments: Vec::new(),
            is_read: true,
            is_starred: false,
        };
        Self {
            messages: vec![welcome],
            selected: 0,
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            note: "Ready".into(),
        }
    }

    fn snapshot(&mut self) {
        self.undo.push((self.messages.clone(), self.selected));
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    fn current(&self) -> Option<&EmailMessage> {
        self.messages.get(self.selected)
    }
}

impl App for Eml42App {
    fn name(&self) -> &'static str { "EML42" }
    fn extension(&self) -> &'static str { "eml" }
    fn format_name(&self) -> &'static str { "Email Message (.eml)" }
    fn actions(&self) -> &'static [(u16, &'static str)] {
        &[
            (ACT_NEW, "New Email"),
            (ACT_REPLY, "Reply"),
            (ACT_STAR, "Toggle Star"),
            (ACT_DELETE, "Delete"),
        ]
    }

    fn items(&self) -> Vec<String> {
        self.messages
            .iter()
            .map(|m| {
                let star = if m.is_starred { "★ " } else { "" };
                format!("{star}{} — {}", m.subject, m.from)
            })
            .collect()
    }

    fn text(&self) -> String {
        let Some(m) = self.current() else {
            return String::new();
        };
        format!(
            "From: {}\nTo: {}\nSubject: {}\n\n{}",
            m.from, m.to, m.subject, m.text_body
        )
    }

    fn status(&self) -> String {
        format!("EML42 · {} messages · {}", self.messages.len(), self.note)
    }

    fn dirty(&self) -> bool { self.dirty }
    fn can_undo(&self) -> bool { !self.undo.is_empty() }
    fn can_redo(&self) -> bool { !self.redo.is_empty() }

    fn open(&mut self, path: &Path) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let msg = parse_eml(&bytes)?;
        self.snapshot();
        self.messages.insert(0, msg);
        self.selected = 0;
        self.dirty = false;
        self.note = format!("Opened {}", path.display());
        Ok(())
    }

    fn save(&mut self, path: &Path) -> Result<(), String> {
        let msg = self.current().ok_or("No email selected")?;
        let bytes = compose_eml(msg);
        fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.dirty = false;
        self.note = format!("Saved {}", path.display());
        Ok(())
    }

    fn edit(&mut self, text: String) -> Result<(), String> {
        if self.messages.is_empty() {
            return Ok(());
        }
        self.snapshot();
        let m = &mut self.messages[self.selected];
        let norm = text.replace("\r\n", "\n");
        if let Some((head, body)) = norm.split_once("\n\n") {
            for line in head.lines() {
                if let Some(v) = line.strip_prefix("From:") { m.from = v.trim().into(); }
                else if let Some(v) = line.strip_prefix("To:") { m.to = v.trim().into(); }
                else if let Some(v) = line.strip_prefix("Subject:") { m.subject = v.trim().into(); }
            }
            m.text_body = body.into();
        } else {
            m.text_body = norm;
        }
        self.note = "Edited".into();
        Ok(())
    }

    fn select(&mut self, index: usize) {
        if index < self.messages.len() {
            self.selected = index;
        }
    }

    fn action(&mut self, id: u16) -> Result<(), String> {
        match id {
            ACT_UNDO => {
                if let Some((prev, sel)) = self.undo.pop() {
                    self.redo.push((self.messages.clone(), self.selected));
                    self.messages = prev;
                    self.selected = sel.min(self.messages.len().saturating_sub(1));
                }
            }
            ACT_REDO => {
                if let Some((next, sel)) = self.redo.pop() {
                    self.undo.push((self.messages.clone(), self.selected));
                    self.messages = next;
                    self.selected = sel.min(self.messages.len().saturating_sub(1));
                }
            }
            ACT_NEW => {
                self.snapshot();
                self.messages.insert(0, EmailMessage {
                    id: format!("eml-{}", self.messages.len() + 1),
                    account_id: "local".into(),
                    mailbox: MailboxKind::Drafts,
                    uid: None,
                    message_id: format!("<draft-{}@off42.cc>", self.messages.len() + 1),
                    in_reply_to: None,
                    from: "you@off42.cc".into(),
                    to: String::new(),
                    cc: String::new(),
                    subject: "New Email".into(),
                    date_iso: "2026-12-18T12:00:00Z".into(),
                    text_body: String::new(),
                    html_body: None,
                    attachments: Vec::new(),
                    is_read: true,
                    is_starred: false,
                });
                self.selected = 0;
                self.note = "New draft".into();
            }
            ACT_REPLY => {
                if let Some(cur) = self.current().cloned() {
                    self.snapshot();
                    let subj = if cur.subject.to_lowercase().starts_with("re:") {
                        cur.subject.clone()
                    } else {
                        format!("Re: {}", cur.subject)
                    };
                    self.messages.insert(0, EmailMessage {
                        id: format!("eml-reply-{}", self.messages.len() + 1),
                        account_id: "local".into(),
                        mailbox: MailboxKind::Drafts,
                        uid: None,
                        message_id: format!("<reply-{}@off42.cc>", self.messages.len() + 1),
                        in_reply_to: Some(cur.message_id),
                        from: "you@off42.cc".into(),
                        to: cur.from,
                        cc: String::new(),
                        subject: subj,
                        date_iso: "2026-12-18T12:00:00Z".into(),
                        text_body: format!("\n\n> {}", cur.text_body.replace('\n', "\n> ")),
                        html_body: None,
                        attachments: Vec::new(),
                        is_read: true,
                        is_starred: false,
                    });
                    self.selected = 0;
                    self.note = "Reply draft created".into();
                }
            }
            ACT_STAR => {
                if let Some(m) = self.messages.get_mut(self.selected) {
                    m.is_starred = !m.is_starred;
                    self.dirty = true;
                }
            }
            ACT_DELETE => {
                if !self.messages.is_empty() {
                    self.snapshot();
                    self.messages.remove(self.selected);
                    if self.selected >= self.messages.len() && self.selected > 0 {
                        self.selected -= 1;
                    }
                    self.note = "Deleted".into();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    let app = Box::new(Eml42App::new());
    #[cfg(windows)]
    win42::run(app);
    #[cfg(not(windows))]
    egui42::run(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_eml_edit_and_save() {
        let mut app = Eml42App::new();
        app.action(ACT_NEW).unwrap();
        app.edit("From: a@off42.cc\nTo: b@off42.cc\nSubject: Ping\n\nBody text".into()).unwrap();
        let tmp = std::env::temp_dir().join("eml42-app-test.eml");
        app.save(&tmp).unwrap();
        let mut app2 = Eml42App::new();
        app2.open(&tmp).unwrap();
        assert!(app2.text().contains("Ping"));
        assert!(app2.text().contains("Body text"));
        let _ = fs::remove_file(&tmp);
    }
}
