//! `ComStore`: rooms, messages and relay settings of one device, persisted as `comstore.json` (the Mac and iOS file
//! format) with attachments in the `Files` folder beside it. Every change is written at once with an atomic rename.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::links::{self, room_id_for_slug};
use crate::model::{CallLogEntry, ChatMessage, DeliveryStatus, Reaction, Receipt, Room, RoomKind, ServerConfig};
use crate::util::{now_ms, utc_hhmm, write_atomic};
use crate::ComError;

/// The store file name, as on Mac and iOS.
pub const STORE_FILE: &str = "comstore.json";
/// The attachments folder (Mac and iOS: `Files`).
pub const FILES_DIR: &str = "Files";

#[derive(Serialize, Deserialize)]
struct DiskPayload {
    config: ServerConfig,
    rooms: Vec<Room>,
    messages: Vec<ChatMessage>,
}

/// The optional parts of a new local message (`ComStore::add_message`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageDraft {
    pub body: String,
    /// The message this one answers; its preview (`"<sender>: <first 80 chars>"`) is filled in from the store.
    pub reply_to_id: Option<String>,
    pub attachment_name: Option<String>,
    pub file_id: Option<String>,
    pub file_size: Option<i64>,
    pub local_file_path: Option<String>,
    pub is_system: bool,
    /// Default: `Pending` (not on the relay yet). System messages have none.
    pub delivery_status: Option<DeliveryStatus>,
    /// Default: a new UUID.
    pub id: Option<String>,
    /// Default: the current UTC time as `HH:mm`.
    pub time: Option<String>,
    /// Default: the signed-in user's name (`config.display_name`).
    pub sender: Option<String>,
}

/// What `ComStore::merge_remote` changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeResult {
    /// Messages the store did not have, in relay order.
    pub new_message_ids: Vec<String>,
    /// New messages written by someone else (they raise the room's unread count).
    pub new_from_others: Vec<String>,
    /// Messages whose reactions or delivery state changed.
    pub updated_message_ids: Vec<String>,
}

impl MergeResult {
    pub fn changed(&self) -> bool {
        !self.new_message_ids.is_empty() || !self.updated_message_ids.is_empty()
    }
}

/// One device's COM42 data. Not shared between threads by itself: hosts wrap it in a mutex.
#[derive(Debug)]
pub struct ComStore {
    dir: PathBuf,
    pub config: ServerConfig,
    rooms: Vec<Room>,
    messages: Vec<ChatMessage>,
}

impl ComStore {
    /// Opens (or creates) the store in `dir`. A missing file gives an empty store; a damaged one is an error and is
    /// left untouched.
    pub fn open(dir: impl AsRef<Path>) -> Result<ComStore, ComError> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|e| ComError::io(&dir, e))?;
        let path = dir.join(STORE_FILE);
        let mut store = ComStore { dir, config: ServerConfig::default(), rooms: Vec::new(), messages: Vec::new() };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let p: DiskPayload =
                    serde_json::from_slice(&bytes).map_err(|e| ComError::Json(format!("{}: {e}", path.display())))?;
                store.config = p.config;
                store.rooms = p.rooms;
                store.messages = p.messages;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ComError::io(&path, e)),
        }
        Ok(store)
    }

    /// Writes `comstore.json` atomically.
    pub fn save(&self) -> Result<(), ComError> {
        let p = DiskPayload { config: self.config.clone(), rooms: self.rooms.clone(), messages: self.messages.clone() };
        let data = serde_json::to_vec_pretty(&p).map_err(|e| ComError::Json(e.to_string()))?;
        write_atomic(&self.store_path(), &data)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn store_path(&self) -> PathBuf {
        self.dir.join(STORE_FILE)
    }

    pub fn files_dir(&self) -> PathBuf {
        self.dir.join(FILES_DIR)
    }

    /// Changes the settings and saves.
    pub fn set_config(&mut self, config: ServerConfig) -> Result<(), ComError> {
        self.config = config;
        self.save()
    }

    // MARK: Rooms

    /// Rooms, most recent first (new rooms are inserted at the top, as on Mac and iOS).
    pub fn rooms(&self) -> &[Room] {
        &self.rooms
    }

    pub fn room(&self, room_id: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.id == room_id)
    }

    pub fn room_by_slug(&self, slug: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.slug == slug)
    }

    /// The room with this slug, created if missing. `as_host` gives a new room an organiser token; register it on the
    /// relay with `RelayClient::create_room` (Mac/iOS `registerRoomOnRelay`).
    pub fn ensure_room(
        &mut self,
        raw_slug: &str,
        title: Option<&str>,
        kind: RoomKind,
        as_host: bool,
    ) -> Result<Room, ComError> {
        let slug = links::sanitize_slug(raw_slug);
        if let Some(r) = self.room_by_slug(&slug) {
            return Ok(r.clone());
        }
        let title = title.map(str::to_string).unwrap_or_else(|| default_title(&slug));
        let room = Room {
            id: room_id_for_slug(&slug),
            slug,
            title,
            kind,
            participants: vec![self.config.display_name.clone()],
            host_token: as_host.then(links::new_host_token),
            peer_user_id: None,
            last_message_preview: None,
            last_message_time: None,
            unread_count: 0,
        };
        self.rooms.insert(0, room.clone());
        self.save()?;
        Ok(room)
    }

    /// A new call room by link (`call-xxxxxx`, this device organises it). `title` defaults to "Call HH:mm".
    pub fn create_quick_meeting(&mut self, title: Option<&str>) -> Result<Room, ComError> {
        loop {
            let slug = links::new_call_slug();
            if self.room_by_slug(&slug).is_none() {
                let t = title.map(str::to_string).unwrap_or_else(|| format!("Call {}", utc_hhmm(now_ms())));
                return self.ensure_room(&slug, Some(&t), RoomKind::Meeting, true);
            }
        }
    }

    /// The Saved Messages room (`saved-<userId>`), created if missing.
    pub fn ensure_saved_messages_room(&mut self, title: &str) -> Result<Room, ComError> {
        if let Some(r) = self.rooms.iter().find(|r| r.kind == RoomKind::Saved) {
            return Ok(r.clone());
        }
        let room = Room {
            id: "room-saved".into(),
            slug: links::saved_slug(&self.config.my_user_id),
            title: title.to_string(),
            kind: RoomKind::Saved,
            participants: vec![self.config.display_name.clone()],
            host_token: None,
            peer_user_id: None,
            last_message_preview: None,
            last_message_time: None,
            unread_count: 0,
        };
        self.rooms.insert(0, room.clone());
        self.save()?;
        Ok(room)
    }

    /// The direct chat with a person. With both Dannie IDs known the slug is `dm-<a>-<b>` (sorted), the same room the
    /// other side opens; otherwise `fallback_slug` (e.g. a contact's own COM42 slug) is used.
    pub fn open_direct_chat(
        &mut self,
        peer_user_id: Option<&str>,
        peer_name: &str,
        fallback_slug: &str,
    ) -> Result<Room, ComError> {
        let peer = peer_user_id.filter(|p| !p.is_empty());
        let slug = match peer {
            Some(p) if !self.config.my_user_id.is_empty() => links::direct_slug(&self.config.my_user_id, p),
            _ => links::sanitize_slug(fallback_slug),
        };
        if let Some(r) = self.rooms.iter_mut().find(|r| r.slug == slug) {
            r.title = peer_name.to_string();
            r.peer_user_id = peer.map(str::to_string);
            let out = r.clone();
            self.save()?;
            return Ok(out);
        }
        let room = Room {
            id: room_id_for_slug(&slug),
            slug,
            title: peer_name.to_string(),
            kind: RoomKind::Direct,
            participants: vec![self.config.display_name.clone(), peer_name.to_string()],
            host_token: None,
            peer_user_id: peer.map(str::to_string),
            last_message_preview: None,
            last_message_time: None,
            unread_count: 0,
        };
        self.rooms.insert(0, room.clone());
        self.save()?;
        Ok(room)
    }

    pub fn rename_room(&mut self, room_id: &str, title: &str) -> Result<(), ComError> {
        let r =
            self.rooms.iter_mut().find(|r| r.id == room_id).ok_or_else(|| ComError::NotFound(room_id.to_string()))?;
        r.title = title.to_string();
        self.save()
    }

    /// Removes the room, its messages and their downloaded files.
    pub fn delete_room(&mut self, room_id: &str) -> Result<(), ComError> {
        let files_dir = self.files_dir();
        for m in self.messages.iter().filter(|m| m.room_id == room_id) {
            if let Some(p) = m.local_file_path.as_deref() {
                if Path::new(p).starts_with(&files_dir) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        self.rooms.retain(|r| r.id != room_id);
        self.messages.retain(|m| m.room_id != room_id);
        self.save()
    }

    /// Sets the room's unread count to 0.
    pub fn mark_read(&mut self, room_id: &str) -> Result<(), ComError> {
        if let Some(r) = self.rooms.iter_mut().find(|r| r.id == room_id) {
            if r.unread_count != 0 {
                r.unread_count = 0;
                return self.save();
            }
        }
        Ok(())
    }

    pub fn total_unread(&self) -> i64 {
        self.rooms.iter().map(|r| r.unread_count).sum()
    }

    // MARK: Messages

    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    /// The room's messages in order.
    pub fn messages_for(&self, room_id: &str) -> Vec<ChatMessage> {
        self.messages.iter().filter(|m| m.room_id == room_id).cloned().collect()
    }

    pub fn message(&self, id: &str) -> Option<&ChatMessage> {
        self.messages.iter().find(|m| m.id == id)
    }

    /// Adds a message written on this device to the room with `room_slug` (created as a guest room if missing).
    pub fn add_message(&mut self, room_slug: &str, draft: MessageDraft) -> Result<ChatMessage, ComError> {
        let room = self.ensure_room(room_slug, None, RoomKind::Meeting, false)?;
        let time = draft.time.clone().unwrap_or_else(|| utc_hhmm(now_ms()));
        let reply_preview = draft.reply_to_id.as_deref().and_then(|rid| self.message(rid)).map(reply_preview_of);
        let msg = ChatMessage {
            id: draft.id.clone().unwrap_or_else(links::new_message_id),
            room_id: room.id.clone(),
            sender: draft.sender.clone().unwrap_or_else(|| self.config.display_name.clone()),
            sender_id: (!self.config.my_user_id.is_empty()).then(|| self.config.my_user_id.clone()),
            body: draft.body,
            timestamp_iso: time.clone(),
            created_at_ms: None,
            is_system: draft.is_system,
            reply_to_id: draft.reply_to_id,
            reply_preview,
            attachment_name: draft.attachment_name,
            file_id: draft.file_id,
            file_size: draft.file_size,
            local_file_path: draft.local_file_path,
            delivery_status: if draft.is_system {
                None
            } else {
                Some(draft.delivery_status.unwrap_or(DeliveryStatus::Pending))
            },
            reactions: Vec::new(),
            deleted: false,
            received_at_ms: now_ms(),
        };
        self.messages.push(msg.clone());
        if let Some(r) = self.rooms.iter_mut().find(|r| r.id == room.id) {
            r.last_message_preview = Some(msg.preview());
            r.last_message_time = Some(time);
        }
        self.save()?;
        Ok(msg)
    }

    /// Merges messages and receipts from a relay poll without deleting this device's history (Mac/iOS
    /// `mergeRemote`): new messages are appended, known ones take the relay's reactions, receipts raise delivery
    /// states. New messages from others (not `config.my_user_id` / `config.display_name`) raise the unread count.
    pub fn merge_remote(
        &mut self,
        room_id: &str,
        incoming: Vec<ChatMessage>,
        receipts: &[Receipt],
    ) -> Result<MergeResult, ComError> {
        let my_uid = self.config.my_user_id.clone();
        let my_name = self.config.display_name.clone();
        let mut res = MergeResult::default();
        let now = now_ms();
        for mut msg in incoming {
            if let Some(existing) = self.messages.iter_mut().find(|m| m.id == msg.id) {
                if existing.reactions != msg.reactions && !existing.deleted {
                    existing.reactions = msg.reactions;
                    res.updated_message_ids.push(existing.id.clone());
                }
            } else {
                msg.room_id = room_id.to_string();
                if msg.received_at_ms == 0 {
                    msg.received_at_ms = now;
                }
                if is_from_other(&msg, &my_uid, &my_name) {
                    res.new_from_others.push(msg.id.clone());
                }
                res.new_message_ids.push(msg.id.clone());
                self.messages.push(msg);
            }
        }
        for rc in receipts {
            if let Some(m) = self.messages.iter_mut().find(|m| m.id == rc.message_id) {
                // States only move forward: a late "sent" must not undo "read".
                if m.delivery_status.is_none_or(|s| s < rc.status) && !m.is_system {
                    m.delivery_status = Some(rc.status);
                    if !res.updated_message_ids.contains(&m.id) {
                        res.updated_message_ids.push(m.id.clone());
                    }
                }
            }
        }
        let last =
            self.messages.iter().rev().find(|m| m.room_id == room_id).map(|m| (m.preview(), m.timestamp_iso.clone()));
        let mut room_changed = false;
        if let Some(r) = self.rooms.iter_mut().find(|r| r.id == room_id) {
            if let Some((prev, time)) = last {
                if r.last_message_preview.as_deref() != Some(prev.as_str()) {
                    r.last_message_preview = Some(prev);
                    r.last_message_time = Some(time);
                    room_changed = true;
                }
            }
            if !res.new_from_others.is_empty() {
                r.unread_count += res.new_from_others.len() as i64;
                room_changed = true;
            }
        }
        if res.changed() || room_changed {
            self.save()?;
        }
        Ok(res)
    }

    pub fn set_delivery_status(&mut self, message_id: &str, status: DeliveryStatus) -> Result<(), ComError> {
        let m = self.message_mut(message_id)?;
        m.delivery_status = Some(status);
        self.save()
    }

    pub fn set_local_file_path(&mut self, message_id: &str, path: &str) -> Result<(), ComError> {
        let m = self.message_mut(message_id)?;
        m.local_file_path = Some(path.to_string());
        self.save()
    }

    pub fn set_reactions(&mut self, message_id: &str, reactions: Vec<Reaction>) -> Result<(), ComError> {
        let m = self.message_mut(message_id)?;
        m.reactions = reactions;
        self.save()
    }

    /// Toggles `actor`'s reaction locally, as the relay does (`/react`), so the UI updates before the next poll.
    pub fn toggle_reaction(&mut self, message_id: &str, emoji: &str, actor: &str) -> Result<Vec<Reaction>, ComError> {
        let m = self.message_mut(message_id)?;
        let mut map: std::collections::BTreeMap<String, Vec<String>> =
            m.reactions.drain(..).map(|r| (r.emoji, r.actors)).collect();
        let list = map.entry(emoji.to_string()).or_default();
        if let Some(i) = list.iter().position(|a| a == actor) {
            list.remove(i);
        } else {
            list.push(actor.to_string());
        }
        m.reactions = crate::model::reactions_from_map(map);
        let out = m.reactions.clone();
        self.save()?;
        Ok(out)
    }

    /// "Delete for everyone" placeholder: the text, attachment and reactions are cleared and the downloaded file is
    /// removed; the message stays as `deleted`. Ask the relay too (`RelayClient::delete_message`).
    pub fn mark_deleted(&mut self, message_id: &str) -> Result<(), ComError> {
        let files_dir = self.files_dir();
        let m = self.message_mut(message_id)?;
        if let Some(p) = m.local_file_path.take() {
            if Path::new(&p).starts_with(&files_dir) {
                let _ = std::fs::remove_file(&p);
            }
        }
        m.deleted = true;
        m.body.clear();
        m.attachment_name = None;
        m.file_id = None;
        m.file_size = None;
        m.reply_preview = None;
        m.reactions.clear();
        self.save()
    }

    /// Removes a message from this device only (Mac/iOS `deleteMessage`).
    pub fn remove_message(&mut self, message_id: &str) -> Result<(), ComError> {
        let before = self.messages.len();
        self.messages.retain(|m| m.id != message_id);
        if self.messages.len() == before {
            return Err(ComError::NotFound(message_id.to_string()));
        }
        self.save()
    }

    fn message_mut(&mut self, id: &str) -> Result<&mut ChatMessage, ComError> {
        self.messages.iter_mut().find(|m| m.id == id).ok_or_else(|| ComError::NotFound(id.to_string()))
    }

    // MARK: Files

    /// Copies a file the user attaches into `Files/<fileId>-<name>`; returns (path, size).
    pub fn save_local_file_copy(&self, source: &Path, file_id: &str) -> Result<(String, i64), ComError> {
        let data = std::fs::read(source).map_err(|e| ComError::io(source, e))?;
        let name = source.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let path = self.save_downloaded_file(&data, file_id, name)?;
        Ok((path, data.len() as i64))
    }

    /// Writes received bytes to `Files/<fileId>-<name>` (path separators and leading dots in the name are made
    /// harmless) and returns the path.
    pub fn save_downloaded_file(&self, data: &[u8], file_id: &str, file_name: &str) -> Result<String, ComError> {
        let path = self.files_dir().join(format!("{}-{}", safe_component(file_id), safe_component(file_name)));
        write_atomic(&path, data)?;
        Ok(path.to_string_lossy().into_owned())
    }

    // MARK: Identity and history

    /// Records the signed-in Dannie ID: `my_user_id` and, if the user has not chosen one, the display name.
    pub fn apply_profile(&mut self, user_id: &str, display_name: &str) -> Result<(), ComError> {
        self.config.my_user_id = user_id.to_string();
        if self.config.display_name.trim().is_empty() && !display_name.is_empty() {
            self.config.display_name = display_name.to_string();
        }
        self.save()
    }

    /// The calls history (newest first), from the call events in all conversations.
    pub fn call_log(&self) -> Vec<CallLogEntry> {
        crate::calllog::build_call_log(&self.rooms, &self.messages)
    }

    /// Adds an imported room and its messages (see `interchange::import_json`). Messages already present (same id)
    /// are skipped; an existing room with the same slug receives the messages. Returns the number added.
    pub fn import_archive(&mut self, archive: crate::interchange::ChatArchive) -> Result<i64, ComError> {
        let room_id = match self.room_by_slug(&archive.room.slug) {
            Some(r) => r.id.clone(),
            None => {
                let mut room = archive.room.clone();
                room.id = room_id_for_slug(&room.slug);
                room.host_token = None;
                room.unread_count = 0;
                let id = room.id.clone();
                self.rooms.insert(0, room);
                id
            }
        };
        let mut added = 0;
        for mut m in archive.messages {
            if self.messages.iter().any(|x| x.id == m.id) {
                continue;
            }
            m.room_id = room_id.clone();
            m.local_file_path = None;
            self.messages.push(m);
            added += 1;
        }
        if let Some(last) = self.messages.iter().rev().find(|m| m.room_id == room_id).cloned() {
            if let Some(r) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                r.last_message_preview = Some(last.preview());
                r.last_message_time = Some(last.timestamp_iso);
            }
        }
        self.save()?;
        Ok(added)
    }
}

/// `"<sender>: <first 80 characters>"`, the reply quote Mac and iOS send.
pub fn reply_preview_of(m: &ChatMessage) -> String {
    let body: String = m.preview().chars().take(80).collect();
    format!("{}: {}", m.sender, body)
}

/// Whether a relayed message was written by someone else (Mac/iOS: not system, other name, other user id).
pub fn is_from_other(m: &ChatMessage, my_user_id: &str, my_name: &str) -> bool {
    !m.is_system && m.sender != my_name && (my_user_id.is_empty() || m.sender_id.as_deref() != Some(my_user_id))
}

fn default_title(slug: &str) -> String {
    slug.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn safe_component(s: &str) -> String {
    let cleaned: String =
        s.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '\0') || c.is_control() { '_' } else { c }).collect();
    let trimmed = cleaned.trim_start_matches('.');
    if trimmed.is_empty() {
        "file".into()
    } else {
        trimmed.chars().take(140).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ComStore) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ComStore::open(dir.path()).unwrap();
        s.config.display_name = "Me".into();
        (dir, s)
    }

    fn remote(id: &str, sender: &str, sender_id: &str, body: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            room_id: String::new(),
            sender: sender.into(),
            sender_id: Some(sender_id.into()),
            body: body.into(),
            timestamp_iso: "10:00".into(),
            created_at_ms: None,
            is_system: false,
            reply_to_id: None,
            reply_preview: None,
            attachment_name: None,
            file_id: None,
            file_size: None,
            local_file_path: None,
            delivery_status: Some(DeliveryStatus::Sent),
            reactions: vec![],
            deleted: false,
            received_at_ms: 0,
        }
    }

    #[test]
    fn persists_and_reopens() {
        let (dir, mut s) = store();
        let room = s.ensure_room("Team-42", None, RoomKind::Meeting, true).unwrap();
        assert_eq!((room.id.as_str(), room.title.as_str()), ("room-team-42", "Team 42"));
        assert_eq!(room.host_token.as_ref().unwrap().len(), 32);
        let first = s
            .add_message(
                "team-42",
                MessageDraft { body: "hello".into(), time: Some("09:00".into()), ..Default::default() },
            )
            .unwrap();
        let reply = s
            .add_message(
                "team-42",
                MessageDraft { body: "re".into(), reply_to_id: Some(first.id.clone()), ..Default::default() },
            )
            .unwrap();
        assert_eq!(reply.reply_preview.as_deref(), Some("Me: hello"));
        assert_eq!(reply.delivery_status, Some(DeliveryStatus::Pending));
        let again = ComStore::open(dir.path()).unwrap();
        assert_eq!(again.rooms().len(), 1);
        assert_eq!(again.messages_for("room-team-42").len(), 2);
        assert_eq!(again.room("room-team-42").unwrap().last_message_preview.as_deref(), Some("re"));
        assert_eq!(again.config.display_name, "Me");
    }

    #[test]
    fn reads_a_mac_comstore_file() {
        let dir = tempfile::tempdir().unwrap();
        let mac = r#"{"config":{"publicBaseURL":"https://com.off42.cc","sfuWSURL":"wss://com.off42.cc","displayName":"Sergey",
            "myPhone":"","myUsername":"","myUserId":"u-1","myPhoneHash":"","alwaysRelayWhenOffline":false},
            "rooms":[{"id":"room-saved","slug":"saved-u-1","title":"Saved Messages","kind":"saved","participants":["Sergey"]}],
            "messages":[{"id":"m1","roomId":"room-saved","sender":"Sergey","body":"note","timestampISO":"10:00","isSystem":false,
            "deliveryStatus":"sent","reactions":{}}]}"#;
        std::fs::write(dir.path().join(STORE_FILE), mac).unwrap();
        let mut s = ComStore::open(dir.path()).unwrap();
        assert_eq!(s.config.my_user_id, "u-1");
        assert_eq!(s.ensure_saved_messages_room("x").unwrap().slug, "saved-u-1");
        s.save().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(s.store_path()).unwrap()).unwrap();
        assert_eq!(v["rooms"][0]["kind"], "saved");
        assert_eq!(v["messages"][0]["timestampISO"], "10:00");
        assert!(v["config"]["myPhone"].is_string());
    }

    #[test]
    fn damaged_file_is_an_error_and_untouched() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(STORE_FILE), "{broken").unwrap();
        assert!(matches!(ComStore::open(dir.path()), Err(ComError::Json(_))));
        assert_eq!(std::fs::read_to_string(dir.path().join(STORE_FILE)).unwrap(), "{broken");
    }

    #[test]
    fn merge_is_incremental_and_counts_unread() {
        let (_d, mut s) = store();
        s.config.my_user_id = "u-me".into();
        let room = s.ensure_room("chat", None, RoomKind::Channel, false).unwrap();
        let mine = s
            .add_message(
                "chat",
                MessageDraft { body: "mine".into(), delivery_status: Some(DeliveryStatus::Sent), ..Default::default() },
            )
            .unwrap();
        let incoming = vec![remote("p1", "Anna", "u-anna", "hi"), remote(&mine.id, "Me", "u-me", "mine")];
        let rc = vec![Receipt { message_id: mine.id.clone(), status: DeliveryStatus::Read }];
        let r1 = s.merge_remote(&room.id, incoming.clone(), &rc).unwrap();
        assert_eq!(r1.new_message_ids, vec!["p1".to_string()]);
        assert_eq!(r1.new_from_others, vec!["p1".to_string()]);
        assert_eq!(s.message(&mine.id).unwrap().delivery_status, Some(DeliveryStatus::Read));
        assert_eq!(s.room(&room.id).unwrap().unread_count, 1);
        // The same poll again changes nothing; a stale "sent" receipt cannot lower "read".
        let stale = vec![Receipt { message_id: mine.id.clone(), status: DeliveryStatus::Sent }];
        let r2 = s.merge_remote(&room.id, incoming, &stale).unwrap();
        assert!(!r2.changed());
        assert_eq!(s.message(&mine.id).unwrap().delivery_status, Some(DeliveryStatus::Read));
        // Reactions from the relay replace the local ones.
        let mut with_reaction = remote("p1", "Anna", "u-anna", "hi");
        with_reaction.reactions = vec![Reaction { emoji: "👍".into(), actors: vec!["Me".into()] }];
        let r3 = s.merge_remote(&room.id, vec![with_reaction], &[]).unwrap();
        assert_eq!(r3.updated_message_ids, vec!["p1".to_string()]);
        assert_eq!(s.room(&room.id).unwrap().last_message_preview.as_deref(), Some("hi"));
        s.mark_read(&room.id).unwrap();
        assert_eq!(s.total_unread(), 0);
    }

    #[test]
    fn reactions_delete_and_files() {
        let (_d, mut s) = store();
        let m = s.add_message("r", MessageDraft { body: "x".into(), ..Default::default() }).unwrap();
        assert_eq!(s.toggle_reaction(&m.id, "👍", "Me").unwrap().len(), 1);
        assert!(s.toggle_reaction(&m.id, "👍", "Me").unwrap().is_empty());
        let path = s.save_downloaded_file(b"data", "f1", "../evil/.name.txt").unwrap();
        assert!(Path::new(&path).starts_with(s.files_dir()));
        assert!(path.ends_with("f1-_evil_.name.txt"));
        let fm = s
            .add_message(
                "r",
                MessageDraft {
                    attachment_name: Some("a.txt".into()),
                    file_id: Some("f1".into()),
                    local_file_path: Some(path.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(s.room_by_slug("r").unwrap().last_message_preview.as_deref(), Some("a.txt"));
        s.mark_deleted(&fm.id).unwrap();
        assert!(!Path::new(&path).exists());
        let d = s.message(&fm.id).unwrap();
        assert!(d.deleted && d.attachment_name.is_none() && d.body.is_empty());
        s.remove_message(&m.id).unwrap();
        assert!(matches!(s.remove_message(&m.id), Err(ComError::NotFound(_))));
    }

    #[test]
    fn direct_chats_and_quick_meetings() {
        let (_d, mut s) = store();
        let guest = s.open_direct_chat(Some("u-b"), "Bob", "dm-bob").unwrap();
        assert_eq!(guest.slug, "dm-bob", "signed out: fallback slug");
        s.config.my_user_id = "u-a".into();
        let dm = s.open_direct_chat(Some("u-b"), "Bob B", "dm-bob").unwrap();
        assert_eq!((dm.slug.as_str(), dm.kind), ("dm-u-a-u-b", RoomKind::Direct));
        assert_eq!(s.open_direct_chat(Some("u-b"), "Bobby", "x").unwrap().id, dm.id);
        assert_eq!(s.room(&dm.id).unwrap().title, "Bobby");
        let q = s.create_quick_meeting(Some("Standup")).unwrap();
        assert!(q.slug.starts_with("call-") && q.host_token.is_some());
        assert_eq!(s.rooms()[0].id, q.id, "new rooms come first");
        s.delete_room(&dm.id).unwrap();
        assert!(s.room(&dm.id).is_none());
    }
}
