//! Import of other notes formats into Markdown, as the Mac's `NotInterchange` does: Markdown and text files and
//! folders (Obsidian, Bear, iA Writer), Evernote `.enex`, and NOT42 `.zip` archives. Pure: files come in as bytes
//! ([`ImportFile`]) and notes go out as [`ImportedNote`]s; [`crate::NotesStore`] writes them.

use crate::markdown;
use crate::util::{self, decode_text, normalize_newlines, percent_decode, percent_encode_path, split_ext};
use crate::xml::{self, Token};
use crate::{NoteKind, NotResult, Tint};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::sync::OnceLock;

/// A file handed to the importer: a path relative to the imported folder ('/'-separated) and its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFile {
    pub path: String,
    pub data: Vec<u8>,
    /// Modification time (ms since 1970 UTC) when known.
    pub modified_ms: Option<i64>,
}

/// A file a note links to, to be stored in `attachments/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedAttachment {
    /// The file name in `attachments/` the note's links use.
    pub name: String,
    pub data: Vec<u8>,
}

/// A note ready to be written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportedNote {
    /// File name stem to use.
    pub stem: String,
    /// Markdown text; attachment links read `attachments/<percent-encoded name>`.
    pub body: String,
    pub attachments: Vec<ImportedAttachment>,
    pub modified_ms: Option<i64>,
    /// The folder it came from relative to the imported folder ("" = top): one wall per folder.
    pub group: String,
}

/// Note text extensions the importer reads.
pub const TEXT_EXTENSIONS: [&str; 6] = ["md", "markdown", "mdown", "mkd", "txt", "text"];

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid regex"))
}

/// Regex replace with a closure (group 0 = whole match).
fn replace_with(s: &str, r: &Regex, mut f: impl FnMut(&Captures<'_>) -> String) -> String {
    let mut out = String::new();
    let mut last = 0;
    for c in r.captures_iter(s) {
        let m = c.get(0).expect("group 0");
        out.push_str(&s[last..m.start()]);
        out.push_str(&f(&c));
        last = m.end();
    }
    out.push_str(&s[last..]);
    out
}

/// The Markdown link of an attachment name.
pub fn attachment_link_path(name: &str) -> String {
    format!("attachments/{}", percent_encode_path(name))
}

/// Picks a free attachment name ("photo.png", "photo 2.png", …) against `taken` (lower case) and records it.
pub fn free_attachment_name(name: &str, taken: &mut BTreeSet<String>) -> String {
    let (base, ext) = split_ext(name);
    let mut candidate = name.to_string();
    let mut n = 2;
    while taken.contains(&candidate.to_lowercase()) {
        candidate = if ext.is_empty() { format!("{base} {n}") } else { format!("{base} {n}.{ext}") };
        n += 1;
    }
    taken.insert(candidate.to_lowercase());
    candidate
}

/// Converts one Markdown file (Mac `NotMarkdownImport.convert`): front matter kept, its title becomes a heading
/// and its tags #tags; `*`/`+` checklists become `- [ ]`; Bear `#multi word#` tags become `#multi-word`;
/// Obsidian `![[file]]` embeds and relative links to files point to copies in `attachments/`.
///
/// `base_dir` is the file's folder in `files` (relative paths resolve against it); `resolve` finds a file named
/// in `![[name]]` anywhere in the imported set. `taken` holds attachment names already used (lower case).
pub fn convert_markdown(
    raw: &str,
    stem: &str,
    base_dir: Option<&str>,
    files: &BTreeMap<String, &ImportFile>,
    taken: &mut BTreeSet<String>,
) -> ImportedNote {
    static CHECK: OnceLock<Regex> = OnceLock::new();
    static BEAR: OnceLock<Regex> = OnceLock::new();
    static EMBED: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();

    let mut text = normalize_newlines(raw);
    if let Some(t) = text.strip_prefix('\u{FEFF}') {
        text = t.to_string();
    }
    let fm = markdown::split_front_matter(&text);
    let fm_title = fm.fields.get("title").and_then(|v| v.first()).cloned().unwrap_or_default();
    let fm_tags = markdown::front_matter_tags(&fm.fields);

    // Index by lower-case file name for `![[name]]` lookups.
    let by_name: BTreeMap<String, &str> = {
        let mut m = BTreeMap::new();
        for p in files.keys() {
            m.entry(util::file_name(p).to_lowercase()).or_insert(p.as_str());
        }
        m
    };
    let mut attachments: Vec<ImportedAttachment> = Vec::new();
    let mut sources: BTreeMap<String, String> = BTreeMap::new(); // source path → name
    let mut attach = |path: &str, attachments: &mut Vec<ImportedAttachment>, taken: &mut BTreeSet<String>| -> Option<String> {
        let f = files.get(path)?;
        if let Some(n) = sources.get(path) {
            return Some(n.clone());
        }
        let name = free_attachment_name(util::file_name(path), taken);
        sources.insert(path.to_string(), name.clone());
        attachments.push(ImportedAttachment { name: name.clone(), data: f.data.clone() });
        Some(name)
    };

    let mut out: Vec<String> = Vec::new();
    let mut in_fence = false;
    for raw_line in fm.body.split('\n') {
        if raw_line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push(raw_line.to_string());
            continue;
        }
        if in_fence {
            out.push(raw_line.to_string());
            continue;
        }
        let mut line = re(&CHECK, r"^(\s*)[*+] \[([ xX])\] ").replace(raw_line, "${1}- [${2}] ").into_owned();
        // Bear multi-word tags: #two words# → #two-words (not after a word character or "#").
        let bear = re(&BEAR, r"#([^\s#][^#\n]*\s[^#\n]*[^\s#])#");
        let mut result = String::new();
        let mut pos = 0;
        while let Some(c) = bear.captures_at(&line, pos) {
            let m = c.get(0).expect("group 0");
            let prev = line[..m.start()].chars().last();
            if prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == '#') {
                result.push_str(&line[pos..m.start() + 1]);
                pos = m.start() + 1;
                continue;
            }
            result.push_str(&line[pos..m.start()]);
            result.push('#');
            result.push_str(&c[1].replace(' ', "-"));
            pos = m.end();
        }
        result.push_str(&line[pos..]);
        line = result;
        // Obsidian embeds: ![[photo.png]] / ![[photo.png|300]].
        line = replace_with(&line, re(&EMBED, r"!\[\[([^\]|#]+)(?:[|#][^\]]*)?\]\]"), |c| {
            let target = c[1].trim();
            let ext = split_ext(target).1.to_lowercase();
            if ext.is_empty() || ext == "md" {
                return c[0].to_string();
            }
            let found = by_name
                .get(&target.to_lowercase())
                .or_else(|| by_name.get(&util::file_name(target).to_lowercase()))
                .map(|s| s.to_string())
                .or_else(|| base_dir.and_then(|b| util::normalize_path(&util::join(b, target))));
            match found.and_then(|p| attach(&p, &mut attachments, taken)) {
                Some(name) => format!("![{}]({})", name, attachment_link_path(&name)),
                None => c[0].to_string(),
            }
        });
        // Relative Markdown links and images to local files.
        line = replace_with(&line, re(&LINK, r#"(!?)\[([^\]]*)\]\(([^)\s]+)(\s+"[^"]*")?\)"#), |c| {
            let target = &c[3];
            let Some(base) = base_dir else { return c[0].to_string() };
            if target.contains(':') || target.starts_with('#') {
                return c[0].to_string();
            }
            let path = percent_decode(target);
            let Some(full) = util::normalize_path(&util::join(base, &path)) else { return c[0].to_string() };
            if split_ext(&full).1.eq_ignore_ascii_case("md") {
                return c[0].to_string();
            }
            match attach(&full, &mut attachments, taken) {
                Some(name) => format!("{}[{}]({})", &c[1], &c[2], attachment_link_path(&name)),
                None => c[0].to_string(),
            }
        });
        out.push(line);
    }
    let mut result = out.join("\n");
    if !fm_title.is_empty() && !result.split('\n').any(|l| l.starts_with("# ")) {
        result = format!("# {}\n\n{}", fm_title, result.trim_start_matches('\n'));
    }
    let present: BTreeSet<String> = markdown::tags(&result).into_iter().collect();
    let missing: Vec<String> = fm_tags
        .iter()
        .map(|t| t.replace(' ', "-").trim_matches('#').to_string())
        .filter(|t| !t.is_empty() && !present.contains(&t.to_lowercase()))
        .collect();
    if !missing.is_empty() {
        if !result.ends_with('\n') {
            result.push('\n');
        }
        result.push('\n');
        result.push_str(&missing.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "));
        result.push('\n');
    }
    ImportedNote { stem: stem.to_string(), body: format!("{}{}", fm.raw, result), attachments, modified_ms: None, group: String::new() }
}

/// Whether a path is hidden (a component starts with ".") or Apple archive clutter.
fn hidden(path: &str) -> bool {
    path.split('/').any(|c| c.starts_with('.') || c == "__MACOSX")
}

/// Every note file of a folder (Mac `importFolder`): hidden files and folders (`.obsidian`, `.trash`) are
/// skipped, as are text files inside `attachments` folders; other files are only linked targets.
pub fn import_folder(files: &[ImportFile]) -> Vec<ImportedNote> {
    let index: BTreeMap<String, &ImportFile> =
        files.iter().filter(|f| !hidden(&f.path)).map(|f| (f.path.trim_matches('/').to_string(), f)).collect();
    let mut taken = BTreeSet::new();
    let mut out = Vec::new();
    for (path, f) in &index {
        let (stem_path, ext) = split_ext(path);
        if !TEXT_EXTENSIONS.contains(&ext.to_lowercase().as_str()) {
            continue;
        }
        let dir = util::parent_dir(path);
        if dir.split('/').any(|c| c.eq_ignore_ascii_case("attachments")) {
            continue;
        }
        let stem = util::file_name(stem_path);
        let mut n = convert_markdown(&decode_text(&f.data), stem, Some(dir), &index, &mut taken);
        n.modified_ms = f.modified_ms;
        n.group = dir.to_string();
        out.push(n);
    }
    out
}

/// One text file as a note (no attachments are resolved outside `files`).
pub fn import_text_file(file: &ImportFile, taken: &mut BTreeSet<String>) -> ImportedNote {
    let index: BTreeMap<String, &ImportFile> = BTreeMap::new();
    let stem = util::file_name(split_ext(&file.path).0).to_string();
    let mut n = convert_markdown(&decode_text(&file.data), &stem, None, &index, taken);
    n.modified_ms = file.modified_ms;
    n
}

// MARK: Evernote

#[derive(Default)]
struct RawEnex {
    title: String,
    content: String,
    tags: Vec<String>,
    created: Option<i64>,
    updated: Option<i64>,
    resources: Vec<(String, String, String)>, // base64, mime, file name
}

/// "20261201T101500Z" → ms.
fn enex_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 15 || s.as_bytes()[8] != b'T' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<u32>().ok());
    Some(util::utc_ms(i64::from(n(0..4)?), n(4..6)?, n(6..8)?, n(9..11)?, n(11..13)?, n(13..15)?))
}

/// The file extension of a MIME type (for resources without a file name).
fn mime_extension(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "image/tiff" => "tiff",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/html" => "html",
        "audio/mpeg" => "mp3",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "application/zip" => "zip",
        _ => "bin",
    }
}

/// Parses an Evernote export (Mac `NotENEXImport.parse`): each note becomes "# Title", its ENML as Markdown,
/// attachments named by file name (or MD5 prefix) and its tags as #tags.
pub fn parse_enex(data: &[u8]) -> Vec<ImportedNote> {
    let text = decode_text(data);
    let mut notes: Vec<RawEnex> = Vec::new();
    let mut cur: Option<RawEnex> = None;
    let mut res: Option<(String, String, String)> = None;
    let mut buf = String::new();
    for t in xml::tokenize(&text) {
        match t {
            Token::Start { name, self_closing, .. } => {
                buf.clear();
                if name == "note" {
                    cur = Some(RawEnex::default());
                }
                if name == "resource" && !self_closing {
                    res = Some(Default::default());
                }
            }
            Token::Text(s) | Token::CData(s) => buf.push_str(&s),
            Token::End { name } => {
                let v = buf.trim().to_string();
                match name.as_str() {
                    "title" if res.is_none() => {
                        if let Some(c) = cur.as_mut() {
                            c.title = v
                        }
                    }
                    "content" => {
                        if let Some(c) = cur.as_mut() {
                            c.content = buf.clone()
                        }
                    }
                    "tag" => {
                        if let Some(c) = cur.as_mut() {
                            c.tags.push(v)
                        }
                    }
                    "created" => {
                        if let Some(c) = cur.as_mut() {
                            c.created = enex_date(&v)
                        }
                    }
                    "updated" => {
                        if let Some(c) = cur.as_mut() {
                            c.updated = enex_date(&v)
                        }
                    }
                    "data" => {
                        if let Some(r) = res.as_mut() {
                            r.0 = buf.clone()
                        }
                    }
                    "mime" => {
                        if let Some(r) = res.as_mut() {
                            r.1 = v
                        }
                    }
                    "file-name" => {
                        if let Some(r) = res.as_mut() {
                            r.2 = v
                        }
                    }
                    "resource" => {
                        if let (Some(r), Some(c)) = (res.take(), cur.as_mut()) {
                            c.resources.push(r);
                        }
                    }
                    "note" => {
                        if let Some(c) = cur.take() {
                            notes.push(c);
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
    }
    let mut taken = BTreeSet::new();
    notes
        .into_iter()
        .map(|n| {
            let title = if n.title.is_empty() { "Evernote".to_string() } else { n.title.clone() };
            let mut by_hash: BTreeMap<String, (String, bool)> = BTreeMap::new();
            let mut attachments = Vec::new();
            for (b64, mime, fname) in &n.resources {
                let d = util::base64_decode(b64);
                if d.is_empty() && !b64.trim().is_empty() {
                    continue;
                }
                let hash = util::md5_hex(&d);
                let name = if fname.is_empty() { format!("{}.{}", &hash[..8], mime_extension(mime)) } else { fname.clone() };
                let name = free_attachment_name(&name, &mut taken);
                attachments.push(ImportedAttachment { name: name.clone(), data: d });
                by_hash.insert(hash, (name, mime.to_ascii_lowercase().starts_with("image/")));
            }
            let md = enml_to_markdown(&n.content, &mut |hash, mime| match by_hash.get(&hash.to_lowercase()) {
                Some((name, _)) => {
                    let path = attachment_link_path(name);
                    if mime.starts_with("image/") {
                        format!("![{name}]({path})")
                    } else {
                        format!("[{name}]({path})")
                    }
                }
                None => String::new(),
            });
            let mut body = format!("# {}\n\n{}\n", title, md.trim());
            if !n.tags.is_empty() {
                body.push('\n');
                body.push_str(&n.tags.iter().map(|t| format!("#{}", t.replace(' ', "-"))).collect::<Vec<_>>().join(" "));
                body.push('\n');
            }
            ImportedNote { stem: title, body, attachments, modified_ms: n.updated.or(n.created), group: String::new() }
        })
        .collect()
}

/// ENML (Evernote's XHTML) → Markdown (Mac `ENMLToMarkdown`): paragraphs, headings, bold/italic/strike, code,
/// links, lists, checkboxes, rules, table rows and media (`media(hash, mime)` gives the link text).
pub fn enml_to_markdown(enml: &str, media: &mut dyn FnMut(&str, &str) -> String) -> String {
    let start = enml.find("<en-note").unwrap_or(0);
    let s = &enml[start..];
    let mut out = String::new();
    let mut lists: Vec<(bool, i64)> = Vec::new();
    let mut links: Vec<String> = Vec::new();
    let mut in_pre = false;
    fn newline(out: &mut String) {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    }
    fn blank(out: &mut String) {
        newline(out);
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
    }
    for t in xml::tokenize(s) {
        match &t {
            Token::Start { name, self_closing, .. } => {
                match name.as_str() {
                    "div" | "p" => newline(&mut out),
                    "br" => out.push('\n'),
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        blank(&mut out);
                        let n: usize = name[1..].parse().unwrap_or(1);
                        out.push_str(&"#".repeat(n));
                        out.push(' ');
                    }
                    "b" | "strong" => out.push_str("**"),
                    "i" | "em" => out.push('*'),
                    "s" | "strike" | "del" => out.push_str("~~"),
                    "code" if !in_pre => out.push('`'),
                    "pre" => {
                        blank(&mut out);
                        out.push_str("```\n");
                        in_pre = true;
                    }
                    "hr" => {
                        blank(&mut out);
                        out.push_str("---\n");
                    }
                    "ul" | "ol" => {
                        newline(&mut out);
                        lists.push((name == "ol", 0));
                    }
                    "li" => {
                        newline(&mut out);
                        let depth = lists.len().saturating_sub(1);
                        if let Some(l) = lists.last_mut() {
                            l.1 += 1;
                            out.push_str(&"  ".repeat(depth));
                            if l.0 {
                                out.push_str(&format!("{}. ", l.1));
                            } else {
                                out.push_str("- ");
                            }
                        } else {
                            out.push_str("- ");
                        }
                    }
                    "en-todo" => {
                        if out.ends_with("- ") {
                            out.truncate(out.len() - 2);
                        } else {
                            newline(&mut out);
                        }
                        out.push_str(if t.attr("checked") == Some("true") { "- [x] " } else { "- [ ] " });
                    }
                    "a" => {
                        out.push('[');
                        links.push(t.attr("href").unwrap_or("").to_string());
                    }
                    "en-media" => out.push_str(&media(t.attr("hash").unwrap_or(""), t.attr("type").unwrap_or(""))),
                    "img" => {
                        if let Some(src) = t.attr("src") {
                            out.push_str(&format!("![]({src})"));
                        }
                    }
                    "tr" => {
                        newline(&mut out);
                        out.push_str("| ");
                    }
                    "en-crypt" => out.push_str("[encrypted]"),
                    _ => {}
                }
                if *self_closing {
                    end_tag(name, &mut out, &mut lists, &mut links, &mut in_pre);
                }
            }
            Token::End { name } => end_tag(name, &mut out, &mut lists, &mut links, &mut in_pre),
            Token::Text(x) | Token::CData(x) => {
                if in_pre {
                    out.push_str(x);
                } else if !(x.contains('\n') && x.trim().is_empty()) {
                    out.push_str(&x.replace('\n', " "));
                }
            }
        }
    }
    static BLANKS: OnceLock<Regex> = OnceLock::new();
    re(&BLANKS, r"\n{3,}").replace_all(&out, "\n\n").replace('\u{00A0}', " ")
}

fn end_tag(name: &str, out: &mut String, lists: &mut Vec<(bool, i64)>, links: &mut Vec<String>, in_pre: &mut bool) {
    let newline = |out: &mut String| {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    };
    match name {
        "div" | "p" => newline(out),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => out.push_str("\n\n"),
        "b" | "strong" => out.push_str("**"),
        "i" | "em" => out.push('*'),
        "s" | "strike" | "del" => out.push_str("~~"),
        "code" if !*in_pre => out.push('`'),
        "pre" => {
            newline(out);
            out.push_str("```\n");
            *in_pre = false;
        }
        "ul" | "ol" => {
            lists.pop();
            newline(out);
        }
        "a" => out.push_str(&format!("]({})", links.pop().unwrap_or_default())),
        "td" | "th" => out.push_str(" | "),
        _ => {}
    }
}

// MARK: Zip archives

/// Files of a zip archive. Directory entries, unsafe paths and `__MACOSX` are left out; when everything is in one
/// top-level folder (hidden entries aside), that folder is removed from the paths. Returns (files, top folder name).
pub fn read_zip(data: &[u8]) -> NotResult<(Vec<ImportFile>, String)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i)?;
        if f.is_dir() {
            continue;
        }
        let Some(path) = f.enclosed_name() else { continue };
        let path: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let path = path.join("/");
        if path.split('/').any(|c| c == "__MACOSX") {
            continue;
        }
        let modified_ms = f.last_modified().map(|d| {
            util::utc_ms(i64::from(d.year()), u32::from(d.month()), u32::from(d.day()), u32::from(d.hour()), u32::from(d.minute()), u32::from(d.second()))
        });
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf)?;
        files.push(ImportFile { path, data: buf, modified_ms });
    }
    let visible: Vec<&ImportFile> = files.iter().filter(|f| !f.path.starts_with('.')).collect();
    let tops: BTreeSet<&str> = visible.iter().map(|f| f.path.split('/').next().unwrap_or("")).collect();
    let single_dir = tops.len() == 1 && visible.iter().all(|f| f.path.contains('/'));
    let mut top = String::new();
    if single_dir {
        top = tops.into_iter().next().unwrap_or("").to_string();
        let prefix = format!("{top}/");
        files.retain(|f| f.path.starts_with(&prefix));
        for f in files.iter_mut() {
            f.path = f.path[prefix.len()..].to_string();
        }
    }
    Ok((files, top))
}

/// Writes files into a zip archive (deflate).
pub fn write_zip(files: &[(String, Vec<u8>)]) -> NotResult<Vec<u8>> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (path, data) in files {
        w.start_file(path.as_str(), opts)?;
        w.write_all(data).map_err(crate::NotError::from)?;
    }
    Ok(w.finish()?.into_inner())
}

// MARK: NOT42 archive manifest (iOS `NotArchiveManifest`, `.not42/wall.json`)

/// A card in an archive manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestCard {
    /// Wall title.
    pub wall: String,
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<NoteKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Tint>,
    #[serde(rename = "linkURL", default, skip_serializing_if = "Option::is_none")]
    pub link_url: Option<String>,
    /// Path of the card's file in the archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// A group frame in an archive manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestFrame {
    pub wall: String,
    pub title: String,
    pub tint: Tint,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// `.not42/wall.json`: the layout of an exported wall (cards keyed by their path in the archive).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveManifest {
    #[serde(default = "one")]
    pub version: i64,
    #[serde(default)]
    pub walls: Vec<String>,
    #[serde(default)]
    pub cards: BTreeMap<String, ManifestCard>,
    #[serde(default)]
    pub links: Vec<Vec<String>>,
    #[serde(default)]
    pub frames: Vec<ManifestFrame>,
}

fn one() -> i64 {
    1
}

impl Default for ArchiveManifest {
    fn default() -> Self {
        ArchiveManifest { version: 1, walls: Vec::new(), cards: BTreeMap::new(), links: Vec::new(), frames: Vec::new() }
    }
}

/// The path of the manifest inside an archive folder.
pub const MANIFEST_PATH: &str = ".not42/wall.json";

/// Kind of an import source, by file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportFormat {
    Markdown,
    Enex,
    Zip,
    /// Not a notes file (the store can still attach it as a file card).
    Other,
}

/// Detects the format from a file name.
pub fn detect_format(name: &str) -> ImportFormat {
    let ext = split_ext(name).1.to_lowercase();
    match ext.as_str() {
        "enex" => ImportFormat::Enex,
        "zip" => ImportFormat::Zip,
        e if TEXT_EXTENSIONS.contains(&e) => ImportFormat::Markdown,
        _ => ImportFormat::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, data: &[u8]) -> ImportFile {
        ImportFile { path: path.into(), data: data.to_vec(), modified_ms: Some(7) }
    }

    #[test]
    fn obsidian_vault_like_the_mac_selftest() {
        let plan = "---\ntitle: План запуска\ntags: [launch, q1]\naliases:\n  - Plan\n---\nСвязано с [[Идеи|идеями]] и [[Бюджет#Итог]].\n\n* [ ] Первое\n+ [x] Второе\n![[diagram.png|400]]\n[Spec](img/spec%20sheet.pdf \"spec\")\n#two words# and #ready\n\n```\n* [ ] not a task, code\n```";
        let files = vec![
            file("Assets/diagram.png", &[0x89, 0x50, 0x4E, 0x47]),
            file("Projects/img/spec sheet.pdf", b"pdf"),
            file(".obsidian/app.json", b"{}"),
            file("Projects/Plan.md", plan.as_bytes()),
            file("Notes.txt", "Просто текст.\nВторая строка.".as_bytes()),
            file("Projects/attachments/skip.md", b"# no"),
        ];
        let imported = import_folder(&files);
        assert_eq!(imported.len(), 2);
        let p = imported.iter().find(|n| n.stem == "Plan").unwrap();
        assert_eq!(p.group, "Projects");
        assert_eq!(p.modified_ms, Some(7));
        let b = &p.body;
        assert!(b.starts_with("---\ntitle: План запуска") && b.contains("# План запуска\n"));
        assert!(b.contains("- [ ] Первое") && b.contains("- [x] Второе") && b.contains("* [ ] not a task, code"));
        assert!(b.contains("![diagram.png](attachments/diagram.png)") && b.contains("[Spec](attachments/spec%20sheet.pdf)"));
        assert_eq!(p.attachments.len(), 2);
        assert!(b.contains("[[Идеи|идеями]]") && b.contains("#two-words") && b.contains("#launch #q1"));
        let t = imported.iter().find(|n| n.stem == "Notes").unwrap();
        assert_eq!(t.group, "");
    }

    #[test]
    fn evernote_like_the_mac_selftest() {
        let png = [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A];
        let b64 = "iVBORw0K";
        assert_eq!(util::base64_decode(b64), png);
        let enex = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE en-export SYSTEM \"http://xml.evernote.com/pub/evernote-export3.dtd\">\n<en-export><note><title>Встреча &amp; итоги</title>\n<content><![CDATA[<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE en-note SYSTEM \"http://xml.evernote.com/pub/enml2.dtd\">\n<en-note><h1>Итоги</h1><div>Обсудили <b>бюджет</b>&nbsp;и <i>сроки</i>.</div><div><en-todo checked=\"true\"/>Отправить письмо</div>\n<div><en-todo/>Позвонить</div><ul><li>Один</li><li>Два</li></ul><div><a href=\"https://off42.example\">Сайт</a></div>\n<en-media hash=\"HASH\" type=\"image/png\"/></en-note>]]></content>\n<created>20261201T101500Z</created><tag>work</tag><tag>q1 plan</tag>\n<resource><data encoding=\"base64\">B64</data><mime>image/png</mime>\n<resource-attributes><file-name>photo.png</file-name></resource-attributes></resource></note></en-export>"
            .replace("HASH", &util::md5_hex(&png))
            .replace("B64", b64);
        let notes = parse_enex(enex.as_bytes());
        assert_eq!(notes.len(), 1);
        let e = &notes[0];
        assert_eq!(e.stem, "Встреча & итоги");
        assert_eq!(e.attachments[0].name, "photo.png");
        assert_eq!(e.attachments[0].data, png);
        assert_eq!(e.modified_ms, Some(util::utc_ms(2026, 12, 1, 10, 15, 0)));
        let b = &e.body;
        assert!(b.starts_with("# Встреча & итоги\n"), "{b}");
        for part in ["# Итоги", "**бюджет**", "*сроки*", "- [x] Отправить письмо", "- [ ] Позвонить", "- Один\n- Два", "[Сайт](https://off42.example)", "![photo.png](attachments/photo.png)", "#work #q1-plan"] {
            assert!(b.contains(part), "missing {part:?} in {b}");
        }
        assert!(!b.contains("## "));
    }

    #[test]
    fn zip_round_trip_strips_single_top_folder() {
        let z = write_zip(&[("Top/a.md".into(), b"# A".to_vec()), ("Top/.not42/wall.json".into(), b"{}".to_vec()), ("Top/sub/b.md".into(), b"b".to_vec())]).unwrap();
        let (files, top) = read_zip(&z).unwrap();
        assert_eq!(top, "Top");
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["a.md", ".not42/wall.json", "sub/b.md"]);
        let z2 = write_zip(&[("a.md".into(), b"a".to_vec()), ("b/c.md".into(), b"c".to_vec())]).unwrap();
        assert_eq!(read_zip(&z2).unwrap().1, "");
        assert!(read_zip(b"not a zip").is_err());
    }

    #[test]
    fn manifest_json_matches_ios_keys() {
        let mut m = ArchiveManifest::default();
        m.cards.insert("A.md".into(), ManifestCard { wall: "W".into(), x: 1.0, y: 2.0, kind: Some(NoteKind::Link), tint: None, link_url: Some("https://a".into()), attachment: None, pinned: None });
        let v: serde_json::Value = serde_json::to_value(&m).unwrap();
        assert_eq!(v["cards"]["A.md"]["linkURL"], "https://a");
        assert_eq!(v["cards"]["A.md"]["kind"], "link");
        assert!(v["cards"]["A.md"].get("tint").is_none());
        assert_eq!(detect_format("x.ENEX"), ImportFormat::Enex);
        assert_eq!(detect_format("x.markdown"), ImportFormat::Markdown);
    }
}
