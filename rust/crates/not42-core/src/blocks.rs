//! A small Markdown → blocks representation for renderers (egui, Win32, Android, web) and the HTML export.
//!
//! Blocks: headings, paragraphs, list items (bulleted/numbered), tasks, quotes, fenced code and rules. Inline
//! text is a flat list of [`Span`]s with style flags (bold, italic, strike, code), links, `[[wiki links]]`,
//! #tags and images. It is deliberately smaller than CommonMark: no tables, HTML blocks, setext headings,
//! reference links or footnotes (their text is kept as paragraphs).

use crate::markdown::{heading_parts, split_front_matter, wiki_link_target};
use crate::util::{html_escape, is_image_name};
use serde::{Deserialize, Serialize};

/// What a block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind {
    Heading,
    Paragraph,
    ListItem,
    Task,
    Quote,
    Code,
    Rule,
}

/// A run of inline text with one style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Span {
    /// Visible text (an image's alt text, a wiki link's alias or target).
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Link target: a URL, a path, or for a wiki link the note name ("" when not a link).
    pub link: String,
    /// `[[wiki link]]` to another note (`link` holds the target note name).
    pub wiki: bool,
    /// A #tag (`text` includes the "#").
    pub tag: bool,
    /// An image (`link` is its source, `text` the alt text).
    pub image: bool,
}

/// One block of a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub kind: BlockKind,
    /// Heading level 1–6; list and task nesting depth (0 = top level); otherwise 0.
    pub level: i64,
    /// A numbered list item.
    pub ordered: bool,
    /// The number of a numbered list item (0 otherwise).
    pub number: i64,
    /// A task's state.
    pub checked: bool,
    /// The task's index for [`crate::markdown::toggle_task`] (-1 for other blocks).
    pub task_index: i64,
    /// Info string of a code block ("" when none).
    pub language: String,
    /// Text of a code block (lines joined with "\n").
    pub code: String,
    /// Inline content (empty for code blocks and rules).
    pub spans: Vec<Span>,
    /// First line of the block in the note text.
    pub line: i64,
}

impl Block {
    fn new(kind: BlockKind, line: usize) -> Block {
        Block {
            kind,
            level: 0,
            ordered: false,
            number: 0,
            checked: false,
            task_index: -1,
            language: String::new(),
            code: String::new(),
            spans: Vec::new(),
            line: line as i64,
        }
    }

    /// The block's text without styles.
    pub fn plain(&self) -> String {
        if self.kind == BlockKind::Code {
            return self.code.clone();
        }
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

fn is_rule(t: &str) -> bool {
    let compact: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.chars().all(|c| c == '-') || compact.chars().all(|c| c == '*') || compact.chars().all(|c| c == '_'))
}

/// (depth, ordered, number, checked-if-task, content) of a list line.
fn list_parts(line: &str) -> Option<(i64, bool, i64, Option<bool>, &str)> {
    let t = line.trim_start_matches([' ', '\t']);
    let indent: i64 = line[..line.len() - t.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
    let depth = indent / 2;
    let (ordered, number, rest) = if let Some(r) = t.strip_prefix("- ").or(t.strip_prefix("* ")).or(t.strip_prefix("+ ")) {
        (false, 0, r)
    } else {
        let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() || digits.len() > 9 {
            return None;
        }
        let after = &t[digits.len()..];
        let r = after.strip_prefix(". ").or(after.strip_prefix(") "))?;
        (true, digits.parse().unwrap_or(0), r)
    };
    let b = rest.as_bytes();
    if !ordered && b.len() >= 3 && b[0] == b'[' && b[2] == b']' && (b.len() == 3 || b[3] == b' ') {
        let checked = match b[1] {
            b' ' => Some(false),
            b'x' | b'X' => Some(true),
            _ => None,
        };
        if let Some(c) = checked {
            return Some((depth, false, 0, Some(c), rest[3..].trim_start()));
        }
    }
    Some((depth, ordered, number, None, rest))
}

/// Parses note text into blocks (front matter is skipped).
pub fn parse_blocks(text: &str) -> Vec<Block> {
    let fm = split_front_matter(text);
    let skip = if fm.raw.is_empty() { 0 } else { fm.raw.split('\n').count() - 1 };
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut out: Vec<Block> = Vec::new();
    let mut para: Option<(usize, String)> = None;
    let mut quote: Option<(usize, String)> = None;
    let mut task_index = 0i64;
    let mut i = skip;

    fn flush(out: &mut Vec<Block>, para: &mut Option<(usize, String)>, quote: &mut Option<(usize, String)>) {
        if let Some((line, t)) = para.take() {
            let mut b = Block::new(BlockKind::Paragraph, line);
            b.spans = parse_inline(&t);
            out.push(b);
        }
        if let Some((line, t)) = quote.take() {
            let mut b = Block::new(BlockKind::Quote, line);
            b.spans = parse_inline(&t);
            out.push(b);
        }
    }

    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        // Fenced code.
        let ts = line.trim_start();
        if ts.starts_with("```") || ts.starts_with("~~~") {
            flush(&mut out, &mut para, &mut quote);
            let fence: String = ts.chars().take_while(|&c| c == ts.chars().next().unwrap_or('`')).collect();
            let mut b = Block::new(BlockKind::Code, i);
            b.language = ts[fence.len()..].trim().to_string();
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() {
                let lt = lines[i].trim();
                if lt.starts_with(&fence) && lt.chars().all(|c| c == fence.chars().next().unwrap_or('`')) {
                    break;
                }
                code.push(lines[i]);
                i += 1;
            }
            b.code = code.join("\n");
            out.push(b);
            i += 1;
            continue;
        }
        if t.is_empty() {
            flush(&mut out, &mut para, &mut quote);
            i += 1;
            continue;
        }
        if let Some((level, h)) = heading_parts(line) {
            flush(&mut out, &mut para, &mut quote);
            let mut b = Block::new(BlockKind::Heading, i);
            b.level = level as i64;
            b.spans = parse_inline(h);
            out.push(b);
            i += 1;
            continue;
        }
        if is_rule(t) && para.is_none() {
            flush(&mut out, &mut para, &mut quote);
            out.push(Block::new(BlockKind::Rule, i));
            i += 1;
            continue;
        }
        if let Some(q) = ts.strip_prefix('>') {
            if para.is_some() {
                flush(&mut out, &mut para, &mut quote);
            }
            let q = q.strip_prefix(' ').unwrap_or(q);
            match quote.as_mut() {
                Some((_, s)) => {
                    s.push(' ');
                    s.push_str(q);
                }
                None => quote = Some((i, q.to_string())),
            }
            i += 1;
            continue;
        }
        if let Some((depth, ordered, number, task, content)) = list_parts(line) {
            flush(&mut out, &mut para, &mut quote);
            let mut b = Block::new(if task.is_some() { BlockKind::Task } else { BlockKind::ListItem }, i);
            b.level = depth;
            b.ordered = ordered;
            b.number = number;
            if let Some(c) = task {
                b.checked = c;
                b.task_index = task_index;
                task_index += 1;
            }
            b.spans = parse_inline(content);
            out.push(b);
            i += 1;
            continue;
        }
        if quote.is_some() {
            flush(&mut out, &mut para, &mut quote);
        }
        match para.as_mut() {
            Some((_, s)) => {
                s.push(' ');
                s.push_str(t);
            }
            None => para = Some((i, t.to_string())),
        }
        i += 1;
    }
    flush(&mut out, &mut para, &mut quote);
    out
}

#[derive(Default, Clone, Copy)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
}

struct InlineOut {
    spans: Vec<Span>,
    buf: String,
    style: Style,
}

impl InlineOut {
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            self.spans.push(Span {
                text: std::mem::take(&mut self.buf),
                bold: self.style.bold,
                italic: self.style.italic,
                strike: self.style.strike,
                ..Span::default()
            });
        }
    }
    fn push(&mut self, mut s: Span) {
        self.flush();
        s.bold |= self.style.bold;
        s.italic |= self.style.italic;
        s.strike |= self.style.strike;
        self.spans.push(s);
    }
}

fn find_from(chars: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    if p.is_empty() || chars.len() < p.len() {
        return None;
    }
    (from..=chars.len() - p.len()).find(|&i| chars[i..i + p.len()] == p[..])
}

fn starts(chars: &[char], at: usize, pat: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    at + p.len() <= chars.len() && chars[at..at + p.len()] == p[..]
}

/// `[text](url "title")` starting at `at` (pointing at "["): (text, url, index after ")").
fn bracket_link(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    let mut depth = 0;
    let mut close = None;
    for (j, &c) in chars.iter().enumerate().skip(at) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = (close + 2..chars.len()).find(|&j| chars[j] == ')')?;
    let text: String = chars[at + 1..close].iter().collect();
    let inner: String = chars[close + 2..end].iter().collect();
    let url = inner.split_whitespace().next().unwrap_or("").trim_matches(['<', '>']).to_string();
    Some((text, url, end + 1))
}

/// Parses inline Markdown into styled spans.
pub fn parse_inline(text: &str) -> Vec<Span> {
    let c: Vec<char> = text.chars().collect();
    let mut o = InlineOut { spans: Vec::new(), buf: String::new(), style: Style::default() };
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let prev = if i > 0 { Some(c[i - 1]) } else { None };
        let word_start = prev.is_none_or(|p| p.is_whitespace() || p == '(');
        // Escapes.
        if ch == '\\' && i + 1 < c.len() && c[i + 1].is_ascii_punctuation() {
            o.buf.push(c[i + 1]);
            i += 2;
            continue;
        }
        // Code spans.
        if ch == '`' {
            let n = c[i..].iter().take_while(|&&x| x == '`').count();
            let ticks: String = "`".repeat(n);
            let mut j = i + n;
            let mut found = None;
            while let Some(k) = find_from(&c, j, &ticks) {
                let run = c[k..].iter().take_while(|&&x| x == '`').count();
                if run == n {
                    found = Some(k);
                    break;
                }
                j = k + run;
            }
            if let Some(k) = found {
                let mut code: String = c[i + n..k].iter().collect();
                if code.len() >= 2 && code.starts_with(' ') && code.ends_with(' ') && code.trim() != "" {
                    code = code[1..code.len() - 1].to_string();
                }
                o.push(Span { text: code, code: true, ..Span::default() });
                i = k + n;
                continue;
            }
            o.buf.push_str(&ticks);
            i += n;
            continue;
        }
        // Wiki links and embeds.
        let embed = ch == '!' && starts(&c, i + 1, "[[");
        if embed || starts(&c, i, "[[") {
            let open = if embed { i + 3 } else { i + 2 };
            if let Some(end) = find_from(&c, open, "]]") {
                let inner: String = c[open..end].iter().collect();
                let target = wiki_link_target(&inner);
                let alias = inner.split_once('|').map(|x| x.1.trim().to_string());
                if embed && is_image_name(&target) {
                    o.push(Span { text: target.clone(), link: target, image: true, ..Span::default() });
                } else {
                    let shown = alias.filter(|a| !a.is_empty() && !embed).unwrap_or_else(|| inner.split('|').next().unwrap_or("").trim().to_string());
                    o.push(Span { text: shown, link: target, wiki: true, ..Span::default() });
                }
                i = end + 2;
                continue;
            }
        }
        // Images and links.
        if ch == '!' && c.get(i + 1) == Some(&'[') {
            if let Some((alt, url, next)) = bracket_link(&c, i + 1) {
                o.push(Span { text: alt, link: url, image: true, ..Span::default() });
                i = next;
                continue;
            }
        }
        if ch == '[' {
            if let Some((t, url, next)) = bracket_link(&c, i) {
                let saved = o.style;
                for mut s in parse_inline(&t) {
                    if s.link.is_empty() {
                        s.link = url.clone();
                    }
                    o.push(s);
                }
                o.style = saved;
                i = next;
                continue;
            }
        }
        // Autolinks.
        if ch == '<' {
            if let Some(end) = find_from(&c, i + 1, ">") {
                let inner: String = c[i + 1..end].iter().collect();
                if (inner.starts_with("http://") || inner.starts_with("https://") || inner.starts_with("mailto:"))
                    && !inner.contains(' ')
                {
                    o.push(Span { text: inner.clone(), link: inner, ..Span::default() });
                    i = end + 1;
                    continue;
                }
            }
        }
        if word_start && (starts(&c, i, "http://") || starts(&c, i, "https://")) {
            let mut end = i;
            while end < c.len() && !c[end].is_whitespace() {
                end += 1;
            }
            while end > i && ".,;:!?)\"'".contains(c[end - 1]) {
                end -= 1;
            }
            let url: String = c[i..end].iter().collect();
            o.push(Span { text: url.clone(), link: url, ..Span::default() });
            i = end;
            continue;
        }
        // Tags.
        if ch == '#' && word_start && c.get(i + 1).is_some_and(|n| n.is_alphanumeric() || *n == '_') {
            let mut end = i + 1;
            while end < c.len() && (c[end].is_alphanumeric() || c[end] == '_' || c[end] == '-') {
                end += 1;
            }
            o.push(Span { text: c[i..end].iter().collect(), tag: true, ..Span::default() });
            i = end;
            continue;
        }
        // Emphasis.
        if starts(&c, i, "**") || (starts(&c, i, "__") && word_start_or_close(&c, i, 2, o.style.bold)) {
            let d: String = c[i..i + 2].iter().collect();
            if o.style.bold || find_from(&c, i + 2, &d).is_some() {
                o.flush();
                o.style.bold = !o.style.bold;
                i += 2;
                continue;
            }
        }
        if starts(&c, i, "~~") && (o.style.strike || find_from(&c, i + 2, "~~").is_some()) {
            o.flush();
            o.style.strike = !o.style.strike;
            i += 2;
            continue;
        }
        if (ch == '*' || (ch == '_' && word_start_or_close(&c, i, 1, o.style.italic)))
            && (o.style.italic
                || (c.get(i + 1).is_some_and(|n| !n.is_whitespace()) && find_from(&c, i + 1, &ch.to_string()).is_some()))
        {
            o.flush();
            o.style.italic = !o.style.italic;
            i += 1;
            continue;
        }
        o.buf.push(ch);
        i += 1;
    }
    o.flush();
    // Merge neighbours with identical style.
    let mut merged: Vec<Span> = Vec::new();
    for s in o.spans {
        if let Some(last) = merged.last_mut() {
            let plain = |x: &Span| x.link.is_empty() && !x.wiki && !x.tag && !x.image && !x.code;
            if plain(last) && plain(&s) && last.bold == s.bold && last.italic == s.italic && last.strike == s.strike {
                last.text.push_str(&s.text);
                continue;
            }
        }
        merged.push(s);
    }
    merged
}

/// "_" emphasis opens only at a word start and closes only at a word end.
fn word_start_or_close(c: &[char], i: usize, n: usize, open: bool) -> bool {
    if open {
        c.get(i + n).is_none_or(|x| !x.is_alphanumeric())
    } else {
        i == 0 || !c[i - 1].is_alphanumeric()
    }
}

/// Whether a link target is safe in exported HTML (web, mail, anchors and relative paths only).
fn safe_href(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") || lower.starts_with('#') {
        return true;
    }
    match (lower.find(':'), lower.find('/')) {
        (None, _) => true,
        (Some(colon), Some(slash)) => slash < colon,
        (Some(_), None) => false,
    }
}

/// HTML of inline spans (escaped).
pub fn spans_to_html(spans: &[Span]) -> String {
    let mut out = String::new();
    for s in spans {
        let text = html_escape(&s.text);
        let mut h = if s.image {
            let src = if safe_href(&s.link) { html_escape(&s.link) } else { String::new() };
            format!("<img src=\"{src}\" alt=\"{text}\">")
        } else if s.code {
            format!("<code>{text}</code>")
        } else if s.wiki {
            format!("<span class=\"wikilink\" data-note=\"{}\">{text}</span>", html_escape(&s.link))
        } else if s.tag {
            format!("<span class=\"tag\">{text}</span>")
        } else {
            text
        };
        if s.strike {
            h = format!("<del>{h}</del>");
        }
        if s.italic {
            h = format!("<em>{h}</em>");
        }
        if s.bold {
            h = format!("<strong>{h}</strong>");
        }
        if !s.link.is_empty() && !s.image && !s.wiki {
            let href = if safe_href(&s.link) { html_escape(&s.link) } else { "#".into() };
            h = format!("<a href=\"{href}\">{h}</a>");
        }
        out.push_str(&h);
    }
    out
}

/// An HTML fragment of blocks (escaped; lists nested by indentation, tasks as disabled checkboxes).
pub fn blocks_to_html(blocks: &[Block]) -> String {
    let mut out = String::new();
    // Open lists: (depth, tag).
    let mut stack: Vec<(i64, &'static str)> = Vec::new();
    for b in blocks {
        let is_item = matches!(b.kind, BlockKind::ListItem | BlockKind::Task);
        let tag: &'static str = if b.ordered { "ol" } else { "ul" };
        if is_item {
            while let Some(&(d, t)) = stack.last() {
                if d > b.level || (d == b.level && t != tag) {
                    out.push_str(&format!("</li></{t}>\n"));
                    stack.pop();
                } else {
                    break;
                }
            }
            match stack.last() {
                Some(&(d, _)) if d == b.level => out.push_str("</li>\n"),
                _ => {
                    let class = if b.kind == BlockKind::Task { " class=\"tasks\"" } else { "" };
                    if tag == "ol" && b.number > 1 {
                        out.push_str(&format!("<ol start=\"{}\">\n", b.number));
                    } else {
                        out.push_str(&format!("<{tag}{class}>\n"));
                    }
                    stack.push((b.level, tag));
                }
            }
            if b.kind == BlockKind::Task {
                let checked = if b.checked { " checked" } else { "" };
                out.push_str(&format!(
                    "<li class=\"task\"><input type=\"checkbox\" disabled{checked}> {}",
                    spans_to_html(&b.spans)
                ));
            } else {
                out.push_str(&format!("<li>{}", spans_to_html(&b.spans)));
            }
            continue;
        }
        while let Some((_, t)) = stack.pop() {
            out.push_str(&format!("</li></{t}>\n"));
        }
        match b.kind {
            BlockKind::Heading => {
                let l = b.level.clamp(1, 6);
                out.push_str(&format!("<h{l}>{}</h{l}>\n", spans_to_html(&b.spans)));
            }
            BlockKind::Paragraph => out.push_str(&format!("<p>{}</p>\n", spans_to_html(&b.spans))),
            BlockKind::Quote => out.push_str(&format!("<blockquote><p>{}</p></blockquote>\n", spans_to_html(&b.spans))),
            BlockKind::Code => {
                let class = if b.language.is_empty() {
                    String::new()
                } else {
                    format!(" class=\"language-{}\"", html_escape(&b.language))
                };
                out.push_str(&format!("<pre><code{class}>{}</code></pre>\n", html_escape(&b.code)));
            }
            BlockKind::Rule => out.push_str("<hr>\n"),
            BlockKind::ListItem | BlockKind::Task => {}
        }
    }
    while let Some((_, t)) = stack.pop() {
        out.push_str(&format!("</li></{t}>\n"));
    }
    out
}

/// A complete HTML document of a note (UTF-8, escaped, a small built-in style sheet).
pub fn note_to_html(text: &str, title: &str) -> String {
    let body = blocks_to_html(&parse_blocks(text));
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\nbody{{font-family:system-ui,-apple-system,\"Segoe UI\",Roboto,sans-serif;max-width:760px;margin:2em auto;padding:0 1em;line-height:1.5}}\npre{{background:#f4f4f4;padding:.75em;overflow:auto}}\ncode{{font-family:ui-monospace,Menlo,Consolas,monospace}}\nblockquote{{border-left:3px solid #ccc;margin-left:0;padding-left:1em;color:#555}}\nul.tasks{{list-style:none;padding-left:1.2em}}\n.tag{{color:#b5650d}}\n.wikilink{{color:#0a58ca}}\nimg{{max-width:100%}}\n</style>\n</head>\n<body>\n{}</body>\n</html>\n",
        html_escape(title),
        body
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_of_a_note() {
        let md = "---\ntitle: X\n---\n# Title\n\nOne **bold** and *it* and `co*de`.\nsecond line\n\n- item\n  - nested\n1. first\n- [ ] task a\n- [x] task b\n> quoted\n> more\n\n```rust\nlet x = 1;\n```\n---\n";
        let b = parse_blocks(md);
        let kinds: Vec<BlockKind> = b.iter().map(|x| x.kind).collect();
        use BlockKind::*;
        assert_eq!(kinds, vec![Heading, Paragraph, ListItem, ListItem, ListItem, Task, Task, Quote, Code, Rule]);
        assert_eq!(b[0].line, 3);
        assert_eq!(b[1].plain(), "One bold and it and co*de. second line");
        assert!(b[1].spans.iter().any(|s| s.bold && s.text == "bold"));
        assert!(b[1].spans.iter().any(|s| s.italic && s.text == "it"));
        assert!(b[1].spans.iter().any(|s| s.code && s.text == "co*de"));
        assert_eq!(b[3].level, 1);
        assert!(b[4].ordered && b[4].number == 1);
        assert_eq!((b[5].task_index, b[5].checked, b[6].checked), (0, false, true));
        assert_eq!(b[7].plain(), "quoted more");
        assert_eq!((b[8].language.as_str(), b[8].code.as_str()), ("rust", "let x = 1;"));
    }

    #[test]
    fn inline_links_tags_images() {
        let s = parse_inline("See [[Note|alias]] [site](https://a.b \"t\") ![p](p.png) #tag https://x.y/z. a*b");
        assert!(s.iter().any(|x| x.wiki && x.text == "alias" && x.link == "Note"));
        assert!(s.iter().any(|x| x.text == "site" && x.link == "https://a.b"));
        assert!(s.iter().any(|x| x.image && x.link == "p.png"));
        assert!(s.iter().any(|x| x.tag && x.text == "#tag"));
        assert!(s.iter().any(|x| x.link == "https://x.y/z" && x.text == "https://x.y/z"));
        assert!(s.last().unwrap().text.ends_with("a*b"));
        let snake = parse_inline("snake_case_name stays");
        assert_eq!(snake.len(), 1);
    }

    #[test]
    fn html_is_escaped_and_structured() {
        let html = note_to_html("# A <b>&\n\n- [x] done\n- [ ] open\n\n[x](javascript:alert(1))\n", "T<");
        assert!(html.contains("<title>T&lt;</title>"));
        assert!(html.contains("<h1>A &lt;b&gt;&amp;</h1>"));
        assert!(html.contains("<input type=\"checkbox\" disabled checked> done"));
        assert!(html.contains("<ul class=\"tasks\">"));
        assert!(html.contains("<a href=\"#\">x</a>"));
        assert!(!html.contains("javascript:"));
    }
}
