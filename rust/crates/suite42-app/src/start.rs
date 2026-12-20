//! The start window shared by the Win32 and egui hosts, the same as the Mac's (`Sources/Shared/WelcomeWindow.swift`):
//! a left column with the app's identity, its actions (New first) and the language; on the right a "New" tab (a
//! blank card, then the app's templates, with the app's filters above them) and a "Recent" tab (search, rows with
//! name, folder and date). This module holds what both hosts decide the same way; each host only draws it.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A template offered on the "New" tab after the blank document. Apps provide these from their core
/// (`App::templates`); the host passes `id` back to `App::new_from_template`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateCard {
    pub id: String,
    pub title: String,
    /// The card's subtitle ("Theme" for PPT42, what the label is for in LBL42).
    pub description: String,
    /// A third, smaller line: which sheet to buy or the printer and label size (may be empty).
    pub detail: String,
}

/// A choice above the template cards (LBL42: shelf, A4 sheets or label printer, printer, label size). Choices with
/// up to three options are segmented buttons, longer ones a drop-down; the host calls `App::set_template_filter`
/// and asks for the templates again.
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateFilter {
    pub id: String,
    /// Accessible name and the caption before a drop-down (already translated).
    pub label: String,
    pub options: Vec<String>,
    pub selected: usize,
}

impl TemplateFilter {
    pub fn segmented(&self) -> bool {
        self.options.len() <= 3
    }
}

/// Small RGBA picture of a template for its card.
#[derive(Clone, Debug)]
pub struct TemplatePreview {
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<[u8]>,
}

/// Which start window an app shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartLayout {
    /// "New" and "Recent" tabs; the primary button creates a document.
    Create,
    /// Only "Recent"; the primary button is Open… (IMG42 and apps without New).
    OpenOnly,
    /// No start window: the app opens straight into its document window (SCN42's scan window).
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartTab {
    New,
    Recent,
}

impl StartLayout {
    /// Tabs on the right side, in order.
    pub fn tabs(self) -> &'static [StartTab] {
        match self {
            StartLayout::Create => &[StartTab::New, StartTab::Recent],
            StartLayout::OpenOnly => &[StartTab::Recent],
            StartLayout::Hidden => &[],
        }
    }
}

/// The tab the start window opens on: "Recent" when there are recent files (or no "New" tab), otherwise "New".
pub fn default_tab(layout: StartLayout, has_recent: bool) -> StartTab {
    if has_recent || layout != StartLayout::Create {
        StartTab::Recent
    } else {
        StartTab::New
    }
}

/// English source titles of the start window, translated by each host's catalog.
pub mod words {
    pub const NEW_TAB: &str = "New";
    pub const RECENT_TAB: &str = "Recent";
    pub const OPEN: &str = "Open…";
    pub const OPEN_FOLDER: &str = "Open Folder…";
    pub const SEARCH: &str = "Search recent files";
    pub const EMPTY: &str = "No recent documents";
    pub const NO_MATCH: &str = "Nothing found";
    pub const BLANK_SUBTITLE: &str = "Start with an empty file";
    pub const START_WINDOW: &str = "Start window";
    pub const MISSING: &str = "Missing";
    pub const TODAY: &str = "Today";
    pub const YESTERDAY: &str = "Yesterday";
    pub const LANGUAGE: &str = "Language";
    pub const RESTART: &str = "Applies after restart";
    pub const TEMPLATES: &str = "Templates";
    pub const VERSION: &str = "Version %@";
    pub const FROM_TEMPLATE: &str = "New from Template…";
    pub const PIN: &str = "Pin";
    pub const UNPIN: &str = "Unpin";
    pub const PINNED: &str = "Pinned";
    pub const SEARCH_SHORT: &str = "Search";
    pub const EMPTY_TITLE: &str = "Recent files will appear here";
    pub const EMPTY_HINT: &str = "Drag a file into this window or open it.";
    pub const SCAN: &str = "Scan…";
}

/// The line under the language at the bottom of the left column, as on the Mac: "Version 0.1.0".
pub fn version_line(translate: impl Fn(&str) -> String) -> String {
    translate(words::VERSION).replace("%@", env!("CARGO_PKG_VERSION"))
}

/// The app's name on the start window: the product name, as on the Mac.
pub fn app_title(app: &str) -> &'static str {
    match app {
        "DOC42" => "DOC42",
        "XLS42" => "XLS42",
        "PPT42" => "PPT42",
        "PDF42" => "PDF42",
        "IMG42" => "IMG42",
        "SCN42" => "SCN42",
        "LBL42" => "LBL42",
        "EML42" => "EML42",
        "CAL42" => "CAL42",
        "NOT42" => "NOT42",
        "COM42" => "COM42",
        _ => "off42",
    }
}

/// One line about the app under its name (the Mac's taglines).
pub fn tagline(app: &str) -> &'static str {
    match app {
        "DOC42" => "Documents: Word, RTF, OpenDocument",
        "XLS42" => "Spreadsheets with formulas",
        "PPT42" => "Presentations: PowerPoint and OpenDocument",
        "PDF42" => "View and edit PDF",
        "IMG42" => "Images: view, flip through, mark up and adjust",
        "SCN42" => "Scan documents, photos and receipts",
        "LBL42" => "Labels on A4 sheets and on label printers",
        "EML42" => "Mail: your accounts, offline reading and search",
        "CAL42" => "Calendar: day, week and month, .ics files",
        "NOT42" => "Notes in Markdown, checklists and walls",
        "COM42" => "Calls without installing anything, right in the browser.",
        _ => "",
    }
}

/// Title of the primary "New …" action.
pub fn new_title(app: &str) -> &'static str {
    match app {
        "XLS42" => "New Spreadsheet",
        "PPT42" => "New Presentation",
        "LBL42" => "New Label",
        "SCN42" => "New Scan",
        _ => "New Document",
    }
}

/// Title of the Open action: the primary action of apps without New (IMG42), otherwise the second one.
pub fn open_title(app: &str) -> &'static str {
    match app {
        "DOC42" => "Open Document…",
        "XLS42" => "Open Spreadsheet…",
        "PPT42" => "Open Presentation…",
        "PDF42" => "Open PDF…",
        "IMG42" => "Open Image…",
        "SCN42" => "Import Images or PDF…",
        _ => words::OPEN,
    }
}

/// Title of the blank card, the first card of the "New" tab: the primary action's title, as on the Mac.
pub fn blank_title(app: &str) -> &'static str {
    new_title(app)
}

/// One row of the "Recent" tab.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentRow {
    pub path: PathBuf,
    pub name: String,
    pub folder: String,
    pub modified: Option<SystemTime>,
}

impl RecentRow {
    pub fn new(path: &Path) -> Self {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        Self { path: path.to_path_buf(), name, folder, modified }
    }
    /// Whether the file is still there.
    pub fn exists(&self) -> bool {
        self.modified.is_some()
    }
}

/// Recent rows whose name or folder contains every word of `query`, ignoring case, in recent-list order.
pub fn recent_rows(paths: &[PathBuf], query: &str) -> Vec<RecentRow> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    paths
        .iter()
        .map(|p| RecentRow::new(p))
        .filter(|row| {
            let haystack = format!("{}\n{}", row.name, row.folder).to_lowercase();
            words.iter().all(|w| haystack.contains(w.as_str()))
        })
        .collect()
}

/// When a file was last changed, as the start window shows it: "Today, 14:05", "Yesterday, 09:30" or the date.
/// `translate` maps the English words "Today" and "Yesterday".
pub fn format_modified(modified: SystemTime, now: SystemTime, translate: impl Fn(&str) -> String) -> String {
    use chrono::{DateTime, Local};
    let (when, today): (DateTime<Local>, DateTime<Local>) = (modified.into(), now.into());
    let days = today.date_naive().signed_duration_since(when.date_naive()).num_days();
    match days {
        0 => format!("{}, {}", translate(words::TODAY), when.format("%H:%M")),
        1 => format!("{}, {}", translate(words::YESTERDAY), when.format("%H:%M")),
        _ => when.format("%Y-%m-%d").to_string(),
    }
}

/// A button in the start window's left column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartAction {
    /// Creates a document at once (Ctrl+N); SCN42's is Scan….
    New,
    /// Opens the separate templates window (Ctrl+Shift+N).
    FromTemplate,
    Open,
    OpenFolder,
}

/// The left column's buttons in order, the first one primary (approved start window, 2026-12-08): New, From
/// Template… (apps with templates), Open…; PDF42 puts Open PDF… first and New Document second; apps without New
/// (IMG42) start with Open… and add Open Folder….
pub fn start_actions(app: &str, layout: StartLayout, has_templates: bool, open_folder: bool) -> Vec<StartAction> {
    let mut out = Vec::new();
    if layout == StartLayout::Create {
        out.push(StartAction::New);
        if has_templates {
            out.push(StartAction::FromTemplate);
        }
    }
    if app == "PDF42" {
        out.insert(0, StartAction::Open);
    } else {
        out.push(StartAction::Open);
    }
    if open_folder {
        out.push(StartAction::OpenFolder);
    }
    out
}

/// Title of a start-window button.
pub fn action_title(app: &str, action: StartAction) -> &'static str {
    match action {
        StartAction::New if app == "SCN42" => words::SCAN,
        StartAction::New => new_title(app),
        StartAction::FromTemplate => words::FROM_TEMPLATE,
        StartAction::Open if app == "PDF42" => "Open PDF…",
        StartAction::Open => words::OPEN,
        StartAction::OpenFolder => words::OPEN_FOLDER,
    }
}

/// The start window's one flat list: pinned documents first (most recently pinned first), then the other recent
/// documents, every row matching `query` (as `recent_rows`). The flag says whether the row is pinned.
pub fn pinned_rows(recent: &[PathBuf], pinned: &[PathBuf], query: &str) -> Vec<(RecentRow, bool)> {
    let mut paths: Vec<PathBuf> = pinned.to_vec();
    paths.extend(recent.iter().filter(|p| !pinned.contains(p)).cloned());
    recent_rows(&paths, query)
        .into_iter()
        .map(|row| {
            let pin = pinned.contains(&row.path);
            (row, pin)
        })
        .collect()
}

/// What a click or key on the start window asks the host to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartChoice {
    /// A blank document (the primary button, Ctrl+N or the first card).
    Blank,
    /// A template by its id.
    Template(String),
    /// Show the Open dialog (Ctrl+O).
    Open,
    /// Open a recent file.
    Recent(PathBuf),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn layouts_choose_tabs_and_the_default_tab() {
        assert_eq!(StartLayout::Create.tabs(), &[StartTab::New, StartTab::Recent]);
        assert_eq!(StartLayout::OpenOnly.tabs(), &[StartTab::Recent]);
        assert!(StartLayout::Hidden.tabs().is_empty());
        assert_eq!(default_tab(StartLayout::Create, false), StartTab::New);
        assert_eq!(default_tab(StartLayout::Create, true), StartTab::Recent);
        // Without a "New" tab the window always opens on "Recent", even with nothing in it.
        assert_eq!(default_tab(StartLayout::OpenOnly, false), StartTab::Recent);
    }

    #[test]
    fn every_app_has_a_name_a_line_and_a_new_title() {
        for app in ["DOC42", "XLS42", "PPT42", "PDF42", "IMG42", "SCN42", "LBL42"] {
            assert_ne!(app_title(app), "off42", "{app}");
            assert!(!tagline(app).is_empty(), "{app}");
            assert!(new_title(app).starts_with("New "), "{app}");
            assert_eq!(blank_title(app), new_title(app), "{app}: the blank card is named like the primary action");
            assert!(open_title(app).ends_with('…'), "{app}");
        }
        assert_eq!(app_title("LBL42"), "LBL42");
        assert_eq!(new_title("LBL42"), "New Label");
        assert_eq!(open_title("PDF42"), "Open PDF…");
        assert_eq!(open_title("IMG42"), "Open Image…");
        assert_eq!(tagline("XLS42"), "Spreadsheets with formulas");
    }

    #[test]
    fn recent_rows_show_name_folder_and_date_and_filter_by_every_word() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("Quarterly report.docx");
        let notes = dir.path().join("notes.txt");
        std::fs::write(&report, b"x").unwrap();
        std::fs::write(&notes, b"y").unwrap();
        let gone = dir.path().join("gone.docx");
        let paths = vec![report.clone(), notes.clone(), gone.clone()];
        let all = recent_rows(&paths, "");
        assert_eq!(all.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Quarterly report.docx", "notes.txt", "gone.docx"]);
        assert_eq!(all[0].folder, dir.path().display().to_string());
        assert!(all[0].exists() && !all[2].exists(), "a missing file has no date");
        assert_eq!(recent_rows(&paths, "QUARTERLY rep").len(), 1);
        assert_eq!(recent_rows(&paths, "docx").len(), 2);
        // The folder counts too: every row lives in the temporary folder.
        let folder_word = dir.path().file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(recent_rows(&paths, &folder_word).len(), 3);
        assert!(recent_rows(&paths, "report zzz").is_empty());
    }

    #[test]
    fn start_actions_follow_the_approved_order() {
        use StartAction::*;
        assert_eq!(start_actions("DOC42", StartLayout::Create, true, false), [New, FromTemplate, Open]);
        assert_eq!(start_actions("PDF42", StartLayout::Create, false, false), [Open, New]);
        assert_eq!(start_actions("IMG42", StartLayout::OpenOnly, false, true), [Open, OpenFolder]);
        assert_eq!(action_title("SCN42", New), "Scan…");
        assert_eq!(action_title("PDF42", Open), "Open PDF…");
        assert_eq!(action_title("XLS42", FromTemplate), "New from Template…");
    }

    #[test]
    fn pinned_rows_come_first_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let [a, b, c] = ["a.docx", "b.docx", "c.docx"].map(|n| dir.path().join(n));
        let rows = pinned_rows(&[a.clone(), b.clone()], &[c.clone(), b.clone()], "");
        let names: Vec<_> = rows.iter().map(|(r, pin)| (r.name.as_str(), *pin)).collect();
        assert_eq!(names, [("c.docx", true), ("b.docx", true), ("a.docx", false)]);
        assert_eq!(pinned_rows(&[a.clone()], &[c.clone()], "a.doc").len(), 1);
    }

    #[test]
    fn modified_dates_read_today_yesterday_or_the_date() {
        use chrono::{Local, TimeZone};
        let noon = Local.with_ymd_and_hms(2026, 3, 12, 12, 0, 0).unwrap();
        let now: SystemTime = noon.into();
        let tr = |s: &str| format!("<{s}>");
        assert_eq!(format_modified(now - Duration::from_secs(3600), now, tr), "<Today>, 11:00");
        assert_eq!(format_modified(now - Duration::from_secs(86_400), now, tr), "<Yesterday>, 12:00");
        assert_eq!(format_modified(now - Duration::from_secs(5 * 86_400), now, tr), "2026-03-07");
    }
}
