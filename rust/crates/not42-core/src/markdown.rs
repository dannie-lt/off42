//! Markdown helpers on note text: front matter, title, #tags, [[wiki links]], tasks, outline, excerpt and plain
//! text. Pure functions on strings; line numbers count from 0 over the whole text (front matter included).
//!
//! Rules follow the Mac's `NoteStore.parseNote` and iOS `NotStore.parseNote`, with one tightening: fenced code
//! blocks and `code spans` never yield tags, links or tasks.

use crate::model::NoteKind;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// YAML front matter (`---` … `---` at the very top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FrontMatter {
    /// The block itself including both fences and the newline after it ("" when there is none).
    pub raw: String,
    /// The text after the block.
    pub body: String,
    /// Simple fields (`key: value`, `key: [a, b]`, `key:` followed by `- item` lines); keys lower case.
    pub fields: BTreeMap<String, Vec<String>>,
}

fn unquote(s: &str) -> String {
    let v = s.trim();
    let b = v.as_bytes();
    if b.len() >= 2 && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\'')) {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

/// Splits off the front matter (iOS `NotFrontMatter.split`).
pub fn split_front_matter(text: &str) -> FrontMatter {
    if !(text.starts_with("---\n") || text.starts_with("---\r\n")) {
        return FrontMatter { raw: String::new(), body: text.to_string(), fields: BTreeMap::new() };
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let end = (1..lines.len()).find(|&i| {
        let t = lines[i].trim();
        t == "---" || t == "..."
    });
    let Some(end) = end else {
        return FrontMatter { raw: String::new(), body: text.to_string(), fields: BTreeMap::new() };
    };
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for l in &lines[1..end] {
        let t = l.trim();
        if let (Some(item), Some(c)) = (t.strip_prefix("- "), current.as_ref()) {
            fields.entry(c.clone()).or_default().push(unquote(item));
            continue;
        }
        let Some(colon) = t.find(':') else { continue };
        let key = t[..colon].trim().to_lowercase();
        let value = t[colon + 1..].trim();
        current = Some(key.clone());
        let vals = if value.is_empty() {
            Vec::new()
        } else if value.starts_with('[') && value.ends_with(']') {
            value[1..value.len() - 1].split(',').map(unquote).filter(|s| !s.is_empty()).collect()
        } else {
            vec![unquote(value)]
        };
        fields.insert(key, vals);
    }
    let raw = lines[..=end].join("\n") + "\n";
    let body = if end + 1 < lines.len() { lines[end + 1..].join("\n") } else { String::new() };
    FrontMatter { raw, body, fields }
}

/// `tags`, `tag` and `keywords` of front matter, without "#"; space- or comma-separated values are split.
pub fn front_matter_tags(fields: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["tags", "tag", "keywords"] {
        for v in fields.get(key).into_iter().flatten() {
            for part in v.split([' ', ',']) {
                let t = part.trim_start_matches('#');
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
        }
    }
    out
}

/// One line of a note with its absolute number and whether it is front matter or inside fenced code.
struct Line<'a> {
    no: usize,
    text: &'a str,
    /// Front matter, a fence line or fenced code.
    skip: bool,
}

fn scan(text: &str) -> Vec<Line<'_>> {
    let fm_lines = {
        let fm = split_front_matter(text);
        if fm.raw.is_empty() {
            0
        } else {
            fm.raw.split('\n').count() - 1
        }
    };
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    for (no, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if no < fm_lines {
            out.push(Line { no, text: line, skip: true });
            continue;
        }
        let t = line.trim_start();
        let marker = if t.starts_with("```") {
            Some("```")
        } else if t.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        match (&fence, marker) {
            (None, Some(m)) => {
                fence = Some(m.to_string());
                out.push(Line { no, text: line, skip: true });
            }
            (Some(f), Some(m)) if f == m && t.trim_end().chars().all(|c| c == m.chars().next().unwrap_or('`')) => {
                fence = None;
                out.push(Line { no, text: line, skip: true });
            }
            (Some(_), _) => out.push(Line { no, text: line, skip: true }),
            (None, None) => out.push(Line { no, text: line, skip: false }),
        }
    }
    out
}

/// The line with `code spans` blanked out (so their content yields no tags or links).
pub fn strip_code_spans(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = chars.clone();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let mut n = 0;
        while i + n < chars.len() && chars[i + n] == '`' {
            n += 1;
        }
        // Find a closing run of exactly n backticks.
        let mut j = i + n;
        let mut close = None;
        while j < chars.len() {
            if chars[j] == '`' {
                let mut m = 0;
                while j + m < chars.len() && chars[j + m] == '`' {
                    m += 1;
                }
                if m == n {
                    close = Some(j);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match close {
            Some(c) => {
                for ch in out.iter_mut().take(c + n).skip(i) {
                    *ch = ' ';
                }
                i = c + n;
            }
            None => i += n,
        }
    }
    out.into_iter().collect()
}

/// #tags of one line (lower case, Mac rules: a word starting with one "#", then letters, digits, "_" or "-").
fn line_tags(line: &str, into: &mut BTreeSet<String>) {
    for word in strip_code_spans(line).split_whitespace() {
        if !word.starts_with('#') || word.starts_with("##") {
            continue;
        }
        let clean: String =
            word[1..].chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
        if !clean.is_empty() {
            into.insert(clean.to_lowercase());
        }
    }
}

/// Lower-case tags of a note: #tags outside code plus front-matter tags, sorted.
pub fn tags(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for t in front_matter_tags(&split_front_matter(text).fields) {
        set.insert(t.to_lowercase());
    }
    for l in scan(text).iter().filter(|l| !l.skip) {
        line_tags(l.text, &mut set);
    }
    set.into_iter().collect()
}

/// The note a `[[link]]` names: the text before "|" (alias) and "#" (heading), trimmed.
pub fn wiki_link_target(inner: &str) -> String {
    let t = inner.split('|').next().unwrap_or("");
    let t = t.split('#').next().unwrap_or("");
    t.trim().to_string()
}

/// A `[[wiki link]]` occurrence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiLink {
    /// The linked note's name (see [`wiki_link_target`]).
    pub target: String,
    /// The text after "|" ("" when none).
    pub alias: String,
    /// The text after "#" ("" when none).
    pub heading: String,
    pub line: i64,
}

/// Every `[[link]]` outside code, in order. File embeds (`![[photo.png]]`) are not links to notes.
pub fn wiki_link_list(text: &str) -> Vec<WikiLink> {
    let mut out = Vec::new();
    for l in scan(text).iter().filter(|l| !l.skip) {
        let line = strip_code_spans(l.text);
        let mut rest = line.as_str();
        let mut offset = 0;
        while let Some(s) = rest.find("[[") {
            let after = &rest[s + 2..];
            let Some(e) = after.find("]]") else { break };
            let inner = &after[..e];
            let abs = offset + s;
            let embed = abs > 0 && line.as_bytes()[abs - 1] == b'!';
            let target = wiki_link_target(inner);
            let ext = crate::util::split_ext(&target).1.to_ascii_lowercase();
            let is_file = embed && !ext.is_empty() && ext != "md";
            if !target.is_empty() && !is_file {
                let alias = inner.split_once('|').map(|x| x.1.trim().to_string()).unwrap_or_default();
                let before_alias = inner.split('|').next().unwrap_or("");
                let heading = before_alias.split_once('#').map(|x| x.1.trim().to_string()).unwrap_or_default();
                out.push(WikiLink { target, alias, heading, line: l.no as i64 });
            }
            let consumed = s + 2 + e + 2;
            offset += consumed;
            rest = &rest[consumed..];
        }
    }
    out
}

/// Distinct `[[link]]` targets of a note, sorted.
pub fn wiki_links(text: &str) -> Vec<String> {
    let set: BTreeSet<String> = wiki_link_list(text).into_iter().map(|l| l.target).collect();
    set.into_iter().collect()
}

/// A `- [ ]` / `- [x]` task (also `*` and `+` bullets, any indentation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskItem {
    /// Position among the note's tasks (0-based): the index [`toggle_task`] takes.
    pub index: i64,
    /// Line number in the text.
    pub line: i64,
    pub checked: bool,
    /// The task's text after the checkbox.
    pub text: String,
    /// Leading spaces (a tab counts as 4).
    pub indent: i64,
}

/// (indent, byte offset of the box character, checked, text) when the line is a task.
fn task_parts(line: &str) -> Option<(i64, usize, bool, String)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let lead = line.len() - trimmed.len();
    let indent: i64 = line[..lead].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
    let b = trimmed.as_bytes();
    if b.len() < 5 || !matches!(b[0], b'-' | b'*' | b'+') || b[1] != b' ' || b[2] != b'[' || b[4] != b']' {
        return None;
    }
    let checked = match b[3] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    let rest = &trimmed[5..];
    if !(rest.is_empty() || rest.starts_with(' ') || rest == "\r") {
        return None;
    }
    Some((indent, lead + 3, checked, rest.trim().to_string()))
}

/// Every task outside code, in order.
pub fn tasks(text: &str) -> Vec<TaskItem> {
    let mut out = Vec::new();
    for l in scan(text).iter().filter(|l| !l.skip) {
        if let Some((indent, _, checked, t)) = task_parts(l.text) {
            out.push(TaskItem { index: out.len() as i64, line: l.no as i64, checked, text: t, indent });
        }
    }
    out
}

/// (open, done) task counts.
pub fn task_counts(text: &str) -> (i64, i64) {
    let t = tasks(text);
    let done = t.iter().filter(|x| x.checked).count() as i64;
    (t.len() as i64 - done, done)
}

fn set_box(text: &str, line_no: usize, checked: Option<bool>) -> Option<String> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let line = lines.get(line_no)?;
    let (_, at, was, _) = task_parts(line)?;
    let now = checked.unwrap_or(!was);
    let mut bytes = line.clone().into_bytes();
    bytes[at] = if now { b'x' } else { b' ' };
    lines[line_no] = String::from_utf8(bytes).ok()?;
    Some(lines.join("\n"))
}

/// The text with task number `index` checked or unchecked (only its box character changes). `None` when there
/// is no such task.
pub fn toggle_task(text: &str, index: i64) -> Option<String> {
    let t = tasks(text).into_iter().find(|t| t.index == index)?;
    set_box(text, t.line as usize, None)
}

/// The text with task number `index` set to `checked`.
pub fn set_task(text: &str, index: i64, checked: bool) -> Option<String> {
    let t = tasks(text).into_iter().find(|t| t.index == index)?;
    set_box(text, t.line as usize, Some(checked))
}

/// Toggles the task on line `line` (the Mac's `toggleTaskLine`). `None` when that line is not a task.
pub fn toggle_task_line(text: &str, line: i64) -> Option<String> {
    let l = scan(text).into_iter().find(|l| l.no as i64 == line && !l.skip)?;
    set_box(text, l.no, None)
}

/// Appends "- [ ] task" as the Mac does (trailing newlines trimmed, one task line, final newline).
pub fn append_task(text: &str, task: &str) -> String {
    let clean = task.trim();
    if clean.is_empty() {
        return text.to_string();
    }
    format!("{}\n- [ ] {}\n", text.trim_end_matches(['\n', '\r']), clean)
}

/// A heading of the outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    pub level: i64,
    pub text: String,
    pub line: i64,
}

/// (level, text) of an ATX heading line.
pub(crate) fn heading_parts(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let level = t.chars().take_while(|&c| c == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &t[level..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut h = rest.trim();
    // Closing hashes ("## Title ##").
    let stripped = h.trim_end_matches('#');
    if stripped.len() != h.len() && (stripped.is_empty() || stripped.ends_with(' ')) {
        h = stripped.trim_end();
    }
    Some((level, h))
}

/// The headings outside code, in order.
pub fn outline(text: &str) -> Vec<Heading> {
    scan(text)
        .iter()
        .filter(|l| !l.skip)
        .filter_map(|l| {
            heading_parts(l.text)
                .filter(|(_, t)| !t.is_empty())
                .map(|(lv, t)| Heading { level: lv as i64, text: t.to_string(), line: l.no as i64 })
        })
        .collect()
}

/// The note's title: front-matter `title`, else the first `# ` heading, else `stem` (the file name without
/// `.md`).
pub fn title(text: &str, stem: &str) -> String {
    title_line(text).map(|(t, _)| t).unwrap_or_else(|| stem.to_string())
}

/// (title, line of the `# ` heading or `None` for a front-matter title).
fn title_line(text: &str) -> Option<(String, Option<usize>)> {
    let fm = split_front_matter(text);
    if let Some(t) = fm.fields.get("title").and_then(|v| v.first()) {
        if !t.is_empty() {
            return Some((t.clone(), None));
        }
    }
    for l in scan(text).iter().filter(|l| !l.skip) {
        let t = l.text.trim();
        if let Some(h) = t.strip_prefix("# ") {
            let h = h.trim();
            if !h.is_empty() {
                return Some((h.to_string(), Some(l.no)));
            }
        }
    }
    None
}

/// The text with its title replaced: the front-matter title, the first `# ` heading, or a new heading on top.
pub fn set_title(text: &str, new_title: &str) -> String {
    let new_title = new_title.trim();
    let fm = split_front_matter(text);
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    match title_line(text) {
        Some((_, Some(no))) => {
            let indent = lines[no].len() - lines[no].trim_start().len();
            lines[no] = format!("{}# {}", &lines[no][..indent], new_title);
            lines.join("\n")
        }
        Some((_, None)) => {
            let n = fm.raw.split('\n').count() - 1;
            for l in lines.iter_mut().take(n).skip(1) {
                if l.trim_start().to_lowercase().starts_with("title:") {
                    *l = format!("title: {new_title}");
                    break;
                }
            }
            lines.join("\n")
        }
        None => format!("{}# {}\n\n{}", fm.raw, new_title, fm.body.trim_start_matches('\n')),
    }
}

/// The first line that starts with http:// or https:// (its first word), as the Mac detects bookmarks.
pub fn first_url(text: &str) -> Option<String> {
    scan(text).iter().filter(|l| !l.skip).find_map(|l| {
        let t = l.text.trim();
        (t.starts_with("https://") || t.starts_with("http://")).then(|| t.split(' ').next().unwrap_or(t).to_string())
    })
}

/// The kind a note without a stored kind has (Mac `inferKind`).
pub fn infer_kind(text: &str, has_attachment: bool, link_url: &str) -> NoteKind {
    if has_attachment {
        return NoteKind::File;
    }
    if !link_url.is_empty() {
        return NoteKind::Link;
    }
    let lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).map(str::trim).collect();
    let task_count = lines
        .iter()
        .filter(|l| l.starts_with("- [ ] ") || l.starts_with("- [x] ") || l.starts_with("- [X] "))
        .count();
    if task_count >= 2 && lines.len() <= task_count + 4 {
        NoteKind::Checklist
    } else {
        NoteKind::Note
    }
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid regex"))
}

/// Markdown without its marks (the Mac's `NotExport.plainText`, plus front matter, wiki links, italics and quotes
/// as on iOS): headings lose "#", tasks become ☐/☑, images "[alt]", web links "text (url)", other links their text.
pub fn plain_text(markdown: &str) -> String {
    static HEAD: OnceLock<Regex> = OnceLock::new();
    static DONE: OnceLock<Regex> = OnceLock::new();
    static OPEN: OnceLock<Regex> = OnceLock::new();
    static EMBED: OnceLock<Regex> = OnceLock::new();
    static WIKI_ALIAS: OnceLock<Regex> = OnceLock::new();
    static WIKI: OnceLock<Regex> = OnceLock::new();
    static IMG: OnceLock<Regex> = OnceLock::new();
    static WEB: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();
    static MARKS: OnceLock<Regex> = OnceLock::new();
    static ITALIC: OnceLock<Regex> = OnceLock::new();
    static QUOTE: OnceLock<Regex> = OnceLock::new();
    let body = split_front_matter(markdown).body;
    let mut out = Vec::new();
    for line in body.split('\n') {
        let mut l = re(&HEAD, r"^#{1,6}\s+").replace(line, "").into_owned();
        l = re(&DONE, r"^(\s*)[-*+] \[[xX]\] ").replace(&l, "${1}☑ ").into_owned();
        l = re(&OPEN, r"^(\s*)[-*+] \[ \] ").replace(&l, "${1}☐ ").into_owned();
        l = re(&EMBED, r"!\[\[([^\]|]+)(\|[^\]]*)?\]\]").replace_all(&l, "$1").into_owned();
        l = re(&WIKI_ALIAS, r"\[\[([^\]|]+)\|([^\]]+)\]\]").replace_all(&l, "$2").into_owned();
        l = re(&WIKI, r"\[\[([^\]]+)\]\]").replace_all(&l, "$1").into_owned();
        l = re(&IMG, r"!\[([^\]]*)\]\([^)]*\)").replace_all(&l, "[$1]").into_owned();
        l = re(&WEB, r"\[([^\]]+)\]\((https?://[^)]+)\)").replace_all(&l, "$1 ($2)").into_owned();
        l = re(&LINK, r"\[([^\]]+)\]\([^)]*\)").replace_all(&l, "$1").into_owned();
        l = re(&MARKS, r"(\*\*|__|~~|`)").replace_all(&l, "").into_owned();
        l = re(&ITALIC, r"\*([^\s*][^*]*)\*").replace_all(&l, "$1").into_owned();
        l = re(&QUOTE, r"^>\s?").replace(&l, "").into_owned();
        out.push(l);
    }
    out.join("\n")
}

/// The start of the note as one line of plain text: no front matter, no title heading, no blank lines; cut at
/// `max_chars` characters with "…".
pub fn excerpt(text: &str, max_chars: usize) -> String {
    let title_no = title_line(text).and_then(|(_, n)| n);
    let mut parts: Vec<String> = Vec::new();
    let mut len = 0;
    for l in scan(text) {
        if Some(l.no) == title_no || l.skip {
            continue;
        }
        let p = plain_text(l.text);
        let p = p.trim();
        if p.is_empty() || p.chars().all(|c| c == '-' || c == '*' || c == '_') {
            continue;
        }
        len += p.chars().count() + 1;
        parts.push(p.to_string());
        if len > max_chars {
            break;
        }
    }
    let joined = parts.join(" ");
    if joined.chars().count() > max_chars {
        let cut: String = joined.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    } else {
        joined
    }
}

/// What the store needs from a note's text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteSummary {
    pub title: String,
    pub tags: Vec<String>,
    pub links: Vec<String>,
    pub open_tasks: i64,
    pub done_tasks: i64,
    /// First http(s) line ("" when none).
    pub first_url: String,
    pub excerpt: String,
}

/// Title, tags, links, task counts, first web address and excerpt of a note.
pub fn summarize(text: &str, stem: &str) -> NoteSummary {
    let (open, done) = task_counts(text);
    NoteSummary {
        title: title(text, stem),
        tags: tags(text),
        links: wiki_links(text),
        open_tasks: open,
        done_tasks: done,
        first_url: first_url(text).unwrap_or_default(),
        excerpt: excerpt(text, 160),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntitle: Plan\ntags: [launch, q1]\naliases:\n  - P\n---\n# Heading One\n\nText #ready and #Two-Words, not ##x.\nSee [[Ideas|my ideas]] and [[Budget#Total]], ![[pic.png]].\n`#code [[Nope]]` here\n- [ ] first\n  * [x] second\n+ [X] third\n- [ ]no box\n\n```\n- [ ] in code #codetag [[CodeLink]]\n```\n## Sub ##\nhttps://example.com/page more\n";

    #[test]
    fn front_matter_fields() {
        let fm = split_front_matter(NOTE);
        assert_eq!(fm.fields["title"], vec!["Plan"]);
        assert_eq!(fm.fields["tags"], vec!["launch", "q1"]);
        assert_eq!(fm.fields["aliases"], vec!["P"]);
        assert!(fm.body.starts_with("# Heading One"));
        assert!(fm.raw.ends_with("---\n"));
        assert!(split_front_matter("---\nno end").raw.is_empty());
    }

    #[test]
    fn title_tags_links() {
        assert_eq!(title(NOTE, "file"), "Plan");
        assert_eq!(title("# A\n# B", "f"), "A");
        assert_eq!(title("no heading", "stem"), "stem");
        assert_eq!(tags(NOTE), vec!["launch", "q1", "ready", "two-words"]);
        assert_eq!(wiki_links(NOTE), vec!["Budget", "Ideas"]);
        let l = wiki_link_list(NOTE);
        assert_eq!(l[0].alias, "my ideas");
        assert_eq!(l[1].heading, "Total");
        assert_eq!(tags("see https://x.org/#frag and a#b"), Vec::<String>::new());
    }

    #[test]
    fn tasks_and_toggle() {
        let t = tasks(NOTE);
        assert_eq!(t.len(), 3);
        assert_eq!((t[1].checked, t[1].indent, t[1].text.as_str()), (true, 2, "second"));
        let toggled = toggle_task(NOTE, 0).unwrap();
        assert!(toggled.contains("- [x] first"));
        assert_eq!(toggled.len(), NOTE.len());
        let back = toggle_task(&toggled, 0).unwrap();
        assert_eq!(back, NOTE);
        assert!(toggle_task(NOTE, 3).is_none());
        let unchecked = set_task(NOTE, 2, false).unwrap();
        assert!(unchecked.contains("+ [ ] third"));
        assert_eq!(task_counts(NOTE), (1, 2));
        let line = t[0].line;
        assert_eq!(toggle_task_line(NOTE, line).unwrap(), toggled);
        assert!(toggle_task_line(NOTE, 0).is_none());
        assert_eq!(append_task("# T\n\n", " new "), "# T\n- [ ] new\n");
        assert_eq!(toggle_task("- [ ] a\r\n- [ ] b\r\n", 1).unwrap(), "- [ ] a\r\n- [x] b\r\n");
    }

    #[test]
    fn outline_url_kind() {
        let o = outline(NOTE);
        assert_eq!(o.iter().map(|h| (h.level, h.text.as_str())).collect::<Vec<_>>(), vec![(1, "Heading One"), (2, "Sub")]);
        assert_eq!(first_url(NOTE).as_deref(), Some("https://example.com/page"));
        assert_eq!(infer_kind("# L\n\n- [ ] a\n- [x] b\n", false, ""), NoteKind::Checklist);
        assert_eq!(infer_kind("# L\n", false, "https://a"), NoteKind::Link);
        assert_eq!(infer_kind("# L\n", true, ""), NoteKind::File);
        assert_eq!(infer_kind("# L\n- [ ] a\n", false, ""), NoteKind::Note);
    }

    #[test]
    fn plain_text_matches_mac() {
        let txt = plain_text("# T\n- [x] Done **bold**\n[Site](https://a.example) and ![p](attachments/p.png)");
        assert_eq!(txt, "T\n☑ Done bold\nSite (https://a.example) and [p]");
        assert_eq!(plain_text("> [[A|b]] *it*"), "b it");
    }

    #[test]
    fn excerpt_and_set_title() {
        assert_eq!(excerpt("# Title\n\nFirst **line**.\n\n- [ ] task\n", 160), "First line. ☐ task");
        let long = format!("# T\n{}", "word ".repeat(100));
        let e = excerpt(&long, 20);
        assert!(e.ends_with('…') && e.chars().count() <= 20);
        assert_eq!(set_title("# Old\n\nbody", "New"), "# New\n\nbody");
        assert_eq!(set_title("body", "New"), "# New\n\nbody");
        assert_eq!(set_title("---\ntitle: Old\n---\nx", "New"), "---\ntitle: New\n---\nx");
    }
}
