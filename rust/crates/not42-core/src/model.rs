//! Plain-data model types shared by the store, the walls and the bindings.
//!
//! The `.not42-meta.json` types ([`Meta`], [`Wall`], [`WallGroup`], [`FileAttachment`], [`WallPoint`]) use the
//! exact JSON keys of the Mac's `MetaPrefs` and iOS `NotMeta`, so a notes folder moves between devices.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// A note's colour (the Mac's `NoteTint`). Unknown names read as `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tint {
    #[default]
    None,
    Amber,
    Mint,
    Sky,
    Lavender,
    Rose,
}

impl Tint {
    /// Every tint in menu order.
    pub const ALL: [Tint; 6] = [Tint::None, Tint::Amber, Tint::Mint, Tint::Sky, Tint::Lavender, Tint::Rose];

    /// The stored name ("none", "amber", …).
    pub fn as_str(self) -> &'static str {
        match self {
            Tint::None => "none",
            Tint::Amber => "amber",
            Tint::Mint => "mint",
            Tint::Sky => "sky",
            Tint::Lavender => "lavender",
            Tint::Rose => "rose",
        }
    }

    /// The tint of a stored name; unknown names are `None`.
    pub fn from_name(s: &str) -> Tint {
        Tint::ALL.into_iter().find(|t| t.as_str() == s).unwrap_or(Tint::None)
    }

    /// The English menu title (Yellow, Green, Blue, Purple, Pink).
    pub fn title(self) -> &'static str {
        match self {
            Tint::None => "No Color",
            Tint::Amber => "Yellow",
            Tint::Mint => "Green",
            Tint::Sky => "Blue",
            Tint::Lavender => "Purple",
            Tint::Rose => "Pink",
        }
    }

    /// The sticky-card fill as sRGB `0xRRGGBB` (the Mac's opaque iOS `stickyFill` values).
    pub fn sticky_rgb(self) -> u32 {
        match self {
            Tint::None => 0xFFF2AD,
            Tint::Amber => 0xFFE885,
            Tint::Mint => 0xB3F0D1,
            Tint::Sky => 0xBADEFF,
            Tint::Lavender => 0xD9C7FF,
            Tint::Rose => 0xFFC7D6,
        }
    }
}

impl Serialize for Tint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Tint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Tint::from_name(&String::deserialize(d)?))
    }
}

/// What a card is (the Mac's `NoteKind`). Unknown names read as `Note`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NoteKind {
    /// A Markdown note.
    #[default]
    Note,
    /// A list of tasks.
    Checklist,
    /// A quick thought (free text on the wall).
    Sticky,
    /// A web bookmark.
    Link,
    /// Any file (PDF, photo, video, archive, code…).
    File,
}

impl NoteKind {
    /// Every kind in menu order.
    pub const ALL: [NoteKind; 5] = [NoteKind::Note, NoteKind::Checklist, NoteKind::Sticky, NoteKind::Link, NoteKind::File];

    /// The stored name.
    pub fn as_str(self) -> &'static str {
        match self {
            NoteKind::Note => "note",
            NoteKind::Checklist => "checklist",
            NoteKind::Sticky => "sticky",
            NoteKind::Link => "link",
            NoteKind::File => "file",
        }
    }

    /// The kind of a stored name; unknown names are `Note`.
    pub fn from_name(s: &str) -> NoteKind {
        NoteKind::ALL.into_iter().find(|k| k.as_str() == s).unwrap_or(NoteKind::Note)
    }

    /// The suite icon name of the kind (`notes`, `checkCircle`, `textBox`, `link`, `attach`).
    pub fn icon(self) -> &'static str {
        match self {
            NoteKind::Note => "notes",
            NoteKind::Checklist => "checkCircle",
            NoteKind::Sticky => "textBox",
            NoteKind::Link => "link",
            NoteKind::File => "attach",
        }
    }
}

impl Serialize for NoteKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for NoteKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(NoteKind::from_name(&String::deserialize(d)?))
    }
}

/// A wall: its own canvas (a notebook). Every note is on exactly one wall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub id: String,
    pub title: String,
}

/// A card position on a wall (top-left corner, wall points).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct WallPoint {
    pub x: f64,
    pub y: f64,
}

/// A card size on a wall.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WallSize {
    pub width: f64,
    pub height: f64,
}

/// A labelled frame on a wall that groups the cards inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallGroup {
    pub id: String,
    pub title: String,
    pub tint: Tint,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The wall the frame is on (`None` in files written before walls: the first wall).
    #[serde(rename = "wallId", default, skip_serializing_if = "Option::is_none")]
    pub wall_id: Option<String>,
}

impl WallGroup {
    /// Whether a point lies inside the frame (edges included, as `CGRect.contains` minus the far edges).
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

/// The file of a file card. `stored_path` is absolute on the Mac; readers also find it by name in the files folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileAttachment {
    #[serde(rename = "storedPath")]
    pub stored_path: String,
    #[serde(rename = "originalName")]
    pub original_name: String,
    /// Upper-case extension ("PDF"), "FILE" without one.
    #[serde(rename = "fileExtension")]
    pub file_extension: String,
    #[serde(rename = "byteSize")]
    pub byte_size: i64,
    #[serde(rename = "isImage")]
    pub is_image: bool,
}

/// `.not42-meta.json`. Keys the Mac requires are always written; keys this crate does not know are kept as read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Meta {
    #[serde(default)]
    pub tints: BTreeMap<String, Tint>,
    #[serde(default)]
    pub kinds: BTreeMap<String, NoteKind>,
    #[serde(rename = "linkURLs", default)]
    pub link_urls: BTreeMap<String, String>,
    #[serde(default)]
    pub attachments: BTreeMap<String, FileAttachment>,
    /// File names of pinned notes (a Swift `Set`, written as an array).
    #[serde(default)]
    pub pinned: Vec<String>,
    /// Card positions by file name.
    #[serde(default)]
    pub positions: BTreeMap<String, WallPoint>,
    /// Connections between cards: sorted pairs of file names.
    #[serde(default)]
    pub links: Vec<Vec<String>>,
    #[serde(default)]
    pub groups: Vec<WallGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walls: Option<Vec<Wall>>,
    /// Wall id by file name (missing: the first wall).
    #[serde(rename = "noteWalls", default, skip_serializing_if = "Option::is_none")]
    pub note_walls: Option<BTreeMap<String, String>>,
    #[serde(rename = "emptyWallHintShown", default, skip_serializing_if = "Option::is_none")]
    pub empty_wall_hint_shown: Option<bool>,
    /// Card sizes set by resizing (this crate's addition: the Apple apps measure cards and drop this key when they
    /// rewrite the file).
    #[serde(rename = "cardSizes", default, skip_serializing_if = "Option::is_none")]
    pub card_sizes: Option<BTreeMap<String, WallSize>>,
    /// Keys written by other versions, kept unchanged.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Meta {
    /// Parses `.not42-meta.json` (missing keys are empty).
    pub fn from_json(bytes: &[u8]) -> Result<Meta, crate::NotError> {
        serde_json::from_slice(bytes).map_err(|e| crate::NotError::Format(e.to_string()))
    }

    /// The JSON the Apple apps read (compact, every required key present).
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Moves every entry of one file name to another (rename).
    pub fn rekey(&mut self, from: &str, to: &str) {
        fn mv<V>(m: &mut BTreeMap<String, V>, from: &str, to: &str) {
            if let Some(v) = m.remove(from) {
                m.insert(to.to_string(), v);
            }
        }
        mv(&mut self.tints, from, to);
        mv(&mut self.kinds, from, to);
        mv(&mut self.link_urls, from, to);
        mv(&mut self.attachments, from, to);
        mv(&mut self.positions, from, to);
        if let Some(m) = self.note_walls.as_mut() {
            mv(m, from, to);
        }
        if let Some(m) = self.card_sizes.as_mut() {
            mv(m, from, to);
        }
        for p in self.pinned.iter_mut() {
            if p == from {
                *p = to.to_string();
            }
        }
        for pair in self.links.iter_mut() {
            for n in pair.iter_mut() {
                if n == from {
                    *n = to.to_string();
                }
            }
            pair.sort();
        }
    }

    /// Removes every entry of a file name (delete).
    pub fn forget(&mut self, name: &str) {
        self.tints.remove(name);
        self.kinds.remove(name);
        self.link_urls.remove(name);
        self.attachments.remove(name);
        self.positions.remove(name);
        self.pinned.retain(|p| p != name);
        self.links.retain(|p| !p.iter().any(|n| n == name));
        if let Some(m) = self.note_walls.as_mut() {
            m.remove(name);
        }
        if let Some(m) = self.card_sizes.as_mut() {
            m.remove(name);
        }
    }
}

/// One note as listed: file name (its identity), what its Markdown says, and its meta.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteInfo {
    /// "Name.md" in the notes folder: the note's identity.
    pub file_name: String,
    /// Front-matter title, else the first `# ` heading, else the file name without `.md`.
    pub title: String,
    pub kind: NoteKind,
    pub tint: Tint,
    pub pinned: bool,
    /// Lower-case tags without "#", sorted.
    pub tags: Vec<String>,
    /// `[[wiki link]]` targets (alias and `#heading` removed), sorted.
    pub links: Vec<String>,
    /// The bookmark address (meta, else the first line starting with http(s)://); "" when none.
    pub link_url: String,
    pub attachment: Option<FileAttachment>,
    pub open_tasks: i64,
    pub done_tasks: i64,
    /// File modification time, ms since 1970 UTC.
    pub modified_ms: i64,
    /// File size in bytes.
    pub size: i64,
    /// Plain-text start of the body (no title line), at most 160 characters.
    pub excerpt: String,
    /// The wall the note is on.
    pub wall_id: String,
}

/// A note in the trash folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrashedNote {
    /// The name inside `.trash/`.
    pub trash_name: String,
    /// The name it had in the notes folder.
    pub original_name: String,
    pub title: String,
    pub deleted_ms: i64,
}

/// List order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortOrder {
    /// Newest change first (the Mac's order).
    #[default]
    ModifiedNewest,
    ModifiedOldest,
    TitleAscending,
    TitleDescending,
}

/// Which notes [`crate::NotesStore::list`] returns. Empty strings mean "any".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct NoteFilter {
    /// Only this wall.
    pub wall_id: String,
    /// Only notes with this tag (with or without "#", any case).
    pub tag: String,
    /// Only this kind.
    pub kind: Option<NoteKind>,
    /// Case-insensitive text in the title, body or attachment name.
    pub search: String,
    pub sort: SortOrder,
    /// Pinned notes first (the Mac's lists do this).
    pub pinned_first: bool,
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub file_name: String,
    pub title: String,
    /// The matching line (trimmed), or the excerpt for a title match.
    pub snippet: String,
    pub title_match: bool,
    pub modified_ms: i64,
}

/// What [`crate::NotesStore::rescan`] found changed on disk since the last scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ChangeSet {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub removed: Vec<String>,
    /// `.not42-meta.json` was changed by someone else and was read again.
    pub meta_reloaded: bool,
}

impl ChangeSet {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.modified.is_empty() && self.removed.is_empty() && !self.meta_reloaded
    }
}

/// A card on a wall as a renderer draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallCard {
    pub file_name: String,
    pub title: String,
    pub kind: NoteKind,
    pub tint: Tint,
    pub pinned: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub excerpt: String,
    pub open_tasks: i64,
    pub done_tasks: i64,
}

/// A connection line between two cards (file names, sorted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub from: String,
    pub to: String,
}

/// Everything on one wall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallBoard {
    pub wall: Wall,
    pub cards: Vec<WallCard>,
    pub groups: Vec<WallGroup>,
    pub connections: Vec<Connection>,
}

/// Interface words the store writes into files (the Apple apps localize them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Labels {
    /// Title of the wall made when a folder has none ("My Wall").
    pub my_wall: String,
    /// The word before a link added by connecting cards ("See").
    pub see: String,
    /// Default title of a new note ("New Note").
    pub new_note: String,
    /// Default title of a new group ("New Group").
    pub new_group: String,
    /// The two tasks of a new checklist.
    pub first_task: String,
    pub second_task: String,
}

impl Default for Labels {
    fn default() -> Self {
        Labels {
            my_wall: "My Wall".into(),
            see: "See".into(),
            new_note: "New Note".into(),
            new_group: "New Group".into(),
            first_task: "First task".into(),
            second_task: "Second task".into(),
        }
    }
}

/// Default card size on the wall (the Mac's measured default).
pub const CARD_WIDTH: f64 = 268.0;
/// Default card height.
pub const CARD_HEIGHT: f64 = 150.0;
/// Smallest group frame (the Mac's `resizeGroup` limits).
pub const GROUP_MIN_WIDTH: f64 = 280.0;
pub const GROUP_MIN_HEIGHT: f64 = 200.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_reads_mac_json_and_keeps_unknown_keys() {
        let mac = br#"{"tints":{"a.md":"amber","b.md":"neon"},"kinds":{"a.md":"checklist"},"linkURLs":{},
            "attachments":{"f.md":{"storedPath":"\/Users\/x\/Files\/1-a.pdf","originalName":"a.pdf","fileExtension":"PDF","byteSize":3,"isImage":false}},
            "pinned":["a.md"],"positions":{"a.md":{"x":64,"y":84}},"links":[["a.md","b.md"]],
            "groups":[{"id":"G","title":"T","tint":"sky","x":1,"y":2,"width":620,"height":360}],
            "walls":[{"id":"main","title":"My Wall"}],"futureKey":{"v":1}}"#;
        let m = Meta::from_json(mac).unwrap();
        assert_eq!(m.tints["a.md"], Tint::Amber);
        assert_eq!(m.tints["b.md"], Tint::None);
        assert_eq!(m.kinds["a.md"], NoteKind::Checklist);
        assert_eq!(m.attachments["f.md"].stored_path, "/Users/x/Files/1-a.pdf");
        assert_eq!(m.groups[0].wall_id, None);
        let back: serde_json::Value = serde_json::from_slice(&m.to_json()).unwrap();
        for key in ["tints", "kinds", "linkURLs", "attachments", "pinned", "positions", "links", "groups", "walls"] {
            assert!(back.get(key).is_some(), "{key} must be written");
        }
        assert_eq!(back["futureKey"]["v"], 1);
        assert!(back.get("noteWalls").is_none());
    }

    #[test]
    fn empty_meta_writes_required_keys() {
        let v: serde_json::Value = serde_json::from_slice(&Meta::default().to_json()).unwrap();
        assert_eq!(v["pinned"], serde_json::json!([]));
        assert_eq!(v["links"], serde_json::json!([]));
    }
}
