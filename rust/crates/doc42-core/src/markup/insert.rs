//! Links, pictures, tables and table rows inserted into Markdown or HTML source.
use super::edit::{apply_edits, escape_html, escape_markdown, replace, Edits};
use super::{u16_len, Block, Error, Kind, Session, SpanKind, Style};

fn markdown_href(href: &str) -> String {
    if href.chars().any(|c| c.is_whitespace() || c == '(' || c == ')' || c == '<' || c == '>') {
        format!("<{}>", href.replace('<', "%3C").replace('>', "%3E"))
    } else {
        href.to_owned()
    }
}

fn attribute(value: &str) -> String {
    value.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

fn rendered_text(b: &Block, a: usize, e: usize) -> String {
    let t: Vec<u16> = b.text.encode_utf16().collect();
    String::from_utf16_lossy(&t[a.min(t.len())..e.min(t.len())])
}

/// Link command: wraps the range, inserts a new link at the caret, changes or removes the link there.
pub(super) fn link(s: &mut Session, from: usize, to: usize, href: &str, text: Option<&str>) -> Result<usize, Error> {
    let href = href.trim();
    let (i, mut a) = s.locate(from).ok_or(Error::OutOfRange)?;
    let (j, mut e) = s.locate(to).ok_or(Error::OutOfRange)?;
    if i != j {
        return Err(Error::Unsupported("a link across paragraphs"));
    }
    let b = s.block(i).clone();
    if matches!(b.style, Style::Code | Style::Raw | Style::Rule) {
        return Err(Error::Unsupported("a link here"));
    }
    let md = s.kind() == Kind::Markdown;
    // An existing link: new address, or removed.
    if let Some(sp) = b.spans.iter().find(|sp| sp.kind == SpanKind::Link && sp.content[0] <= a && e <= sp.content[1]).cloned() {
        let mut edits: Edits = vec![];
        if href.is_empty() {
            edits.push((sp.open, String::new()));
            edits.push((sp.close, String::new()));
        } else if md {
            if s.slice(sp.open) != "[" {
                return Err(Error::Unsupported("changing this kind of link"));
            }
            edits.push((sp.close, format!("]({})", markdown_href(href))));
        } else {
            let open = s.slice(sp.open).to_owned();
            let new = match find_html_attr(&open, "href") {
                Some((k, end)) => format!("{}href=\"{}\"{}", &open[..k], attribute(href), &open[end..]),
                None => format!("{} href=\"{}\">", open.trim_end_matches('>'), attribute(href)),
            };
            edits.push((sp.open, new));
        }
        let caret = sp.close[1];
        let (new, c) = apply_edits(s, edits, caret, false);
        s.reparse(new, None);
        return Ok(c);
    }
    if href.is_empty() {
        return Err(Error::Unsupported("no link here"));
    }
    if a == e {
        // A new link at the caret: its text, or the address itself.
        let text = text.filter(|t| !t.is_empty()).unwrap_or(href);
        let at = s.insertion_point(i, a);
        let inserted = if md {
            let table = b.style == Style::Table;
            format!("[{}]({})", escape_markdown(text, Some('['), Some(']'), false, table, false), markdown_href(href))
        } else {
            format!("<a href=\"{}\">{}</a>", attribute(href), escape_html(text, false, false))
        };
        let (new, c) = apply_edits(s, vec![([at, at], inserted)], at, true);
        s.reparse(new, None);
        return Ok(c);
    }
    // Different text for the selection: replace it first, then link the new text.
    if let Some(t) = text.filter(|t| !t.is_empty() && *t != rendered_text(&b, a, e)) {
        replace(s, from, to, t)?;
        let (i2, a2) = s.locate(from).ok_or(Error::OutOfRange)?;
        if i2 != i {
            return Err(Error::Unsupported("a link here"));
        }
        a = a2;
        e = a2 + u16_len(t);
    }
    let b = s.block(i).clone();
    let open_at = s.source_right(i, a);
    let close_at = s.source_left(i, e);
    let (open, close) = if md {
        ("[".to_owned(), format!("]({})", markdown_href(href)))
    } else {
        (format!("<a href=\"{}\">", attribute(href)), "</a>".to_owned())
    };
    // Links inside links are not allowed: the range must not touch another link.
    if b.spans.iter().any(|sp| sp.kind == SpanKind::Link && sp.content[0] < e && a < sp.content[1]) {
        return Err(Error::Unsupported("a link inside a link"));
    }
    let (new, c) = apply_edits(s, vec![([open_at, open_at], open), ([close_at, close_at], close)], close_at, true);
    s.reparse(new, None);
    Ok(c)
}

/// Where a new block goes after the paragraph at rendered `at`: after the whole list, quote or table holding it.
/// Returns the source position and, for HTML, the indentation of that element's line.
fn after_block(s: &Session, at: usize) -> Result<(usize, String), Error> {
    let (mut i, _) = s.locate(at).ok_or(Error::OutOfRange)?;
    let blocks = s.blocks();
    match s.kind() {
        Kind::Markdown => {
            while i + 1 < blocks.len()
                && (!blocks[i].lists.is_empty() || blocks[i].quote > 0)
                && (!blocks[i + 1].lists.is_empty() || blocks[i + 1].quote > 0)
            {
                i += 1;
            }
            let end = blocks[i].source[1].max(blocks[i].content[1]);
            Ok((s.line_end(end.saturating_sub(if end > blocks[i].source[0] { 1 } else { 0 }).max(blocks[i].source[0])), String::new()))
        }
        Kind::Html => {
            let b = &blocks[i];
            let (start, end) = match (b.syntax.list_element, b.syntax.quote_element) {
                (Some((open, close)), _) => (open[0], close[1].max(open[1])),
                (None, Some((open, close))) => (open[0], close[1].max(open[1])),
                _ => (b.source[0], b.source[1]),
            };
            let line = s.line_start(start);
            let indent: String = s.slice([line, start]).chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            Ok((end, indent))
        }
    }
}

/// A Markdown block inserted at `p` (a line end) needs a blank line after it when the next line has text, or that
/// line would join it (a paragraph becomes a table row or continues the picture's paragraph).
fn markdown_trail(s: &Session, p: usize) -> &'static str {
    let rest = s.slice([p, s.len16()]);
    let mut lines = rest.split('\n');
    match (lines.next().map(|l| l.trim_end_matches('\r')), lines.next()) {
        (Some(""), Some(next)) if !next.trim().is_empty() => "\n",
        _ => "",
    }
}

/// Image command: a picture paragraph after the paragraph at `at`.
pub(super) fn image(s: &mut Session, at: usize, src: &str, alt: &str) -> Result<usize, Error> {
    if src.trim().is_empty() {
        return Err(Error::Unsupported("a picture without a file"));
    }
    let (p, indent) = if s.blocks().is_empty() { (s.len16(), String::new()) } else { after_block(s, at)? };
    let text = match s.kind() {
        Kind::Markdown => {
            let alt = alt.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
            let lead = if p == 0 { "" } else { "\n\n" };
            format!("{lead}![{alt}]({}){}", markdown_href(src.trim()), markdown_trail(s, p))
        }
        Kind::Html => format!("\n{indent}<p><img src=\"{}\" alt=\"{}\"></p>", attribute(src.trim()), attribute(alt)),
    };
    let (new, c) = apply_edits(s, vec![([p, p], text)], p, true);
    s.reparse(new, None);
    Ok(c)
}

/// Table command: `rows` rows (the header row included) of `columns` cells after the paragraph at `at`.
pub(super) fn table(s: &mut Session, at: usize, rows: usize, columns: usize, header: &[String]) -> Result<usize, Error> {
    if rows == 0 || columns == 0 || rows > 1000 || columns > 64 {
        return Err(Error::Unsupported("a table of this size"));
    }
    let (p, indent) = if s.blocks().is_empty() { (s.len16(), String::new()) } else { after_block(s, at)? };
    let name = |k: usize| header.get(k).map(|h| h.trim().to_owned()).unwrap_or_default();
    let (text, caret_offset) = match s.kind() {
        Kind::Markdown => {
            let lead = if p == 0 { "" } else { "\n\n" };
            let cell = |t: String| {
                let t = t.replace('|', "\\|");
                if t.is_empty() { "   ".to_owned() } else { format!(" {t} ") }
            };
            let mut t = String::from(lead);
            t.push('|');
            for k in 0..columns {
                t.push_str(&cell(name(k)));
                t.push('|');
            }
            t.push_str("\n|");
            for _ in 0..columns {
                t.push_str(" --- |");
            }
            for _ in 1..rows {
                t.push_str("\n|");
                for _ in 0..columns {
                    t.push_str("   |");
                }
            }
            // Caret in the first body cell (or the first header cell for a one-row table), after "| ".
            let lines: Vec<&str> = t[lead.len()..].split('\n').collect();
            let caret = if rows > 1 { u16_len(lead) + u16_len(lines[0]) + u16_len(lines[1]) + 2 + 2 } else { u16_len(lead) + 2 };
            t.push_str(markdown_trail(s, p));
            (t, caret)
        }
        Kind::Html => {
            let inner = format!("{indent}  ");
            let mut t = format!("\n{indent}<table>");
            let has_header = !header.is_empty();
            for r in 0..rows {
                t.push_str(&format!("\n{inner}<tr>"));
                for k in 0..columns {
                    if r == 0 && has_header {
                        t.push_str(&format!("<th>{}</th>", escape_html(&name(k), true, true)));
                    } else {
                        t.push_str("<td></td>");
                    }
                }
                t.push_str("</tr>");
            }
            t.push_str(&format!("\n{indent}</table>"));
            let first_cell = if has_header && rows > 1 {
                let k = t.find("<td>").unwrap_or(0) + 4;
                u16_len(&t[..k])
            } else {
                let k = t.find("<td>").or_else(|| t.find("<th>")).unwrap_or(0) + 4;
                u16_len(&t[..k])
            };
            (t, first_cell)
        }
    };
    let (new, _) = apply_edits(s, vec![([p, p], text)], p, true);
    s.reparse(new, None);
    Ok(p + caret_offset)
}

/// Enter inside a table cell: a new empty row after the caret's row. Returns the source caret in its first cell.
pub(super) fn table_row(s: &mut Session, b: &Block, at: usize) -> Result<usize, Error> {
    let columns = b.cells.iter().map(|c| c.column + 1).max().unwrap_or(0).max(1);
    match s.kind() {
        Kind::Markdown => {
            let mut end = s.line_end(at);
            let start = s.line_start(at);
            let prefix: String = s.slice([start, end]).chars().take_while(|c| matches!(c, ' ' | '\t' | '>')).collect();
            // From the header row, the new row goes after the delimiter row.
            if end < s.len16() {
                let next_end = s.line_end(end + 1);
                let next = s.slice([end + 1, next_end]).trim().trim_start_matches('>').trim();
                if !next.is_empty() && next.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t')) && next.contains('-') {
                    end = next_end;
                }
            }
            let row = format!("\n{prefix}|{}", "   |".repeat(columns));
            let (new, _) = apply_edits(s, vec![([end, end], row)], end, false);
            s.reparse(new, None);
            Ok(end + 1 + u16_len(&prefix) + 2)
        }
        Kind::Html => {
            let byte = s.index.byte(at);
            let source = s.source();
            let lower = source.to_ascii_lowercase();
            let open = lower[..byte].rfind("<tr").ok_or(Error::Unsupported("a new row here"))?;
            if open < s.index.byte(b.source[0]) {
                return Err(Error::Unsupported("a new row here"));
            }
            let close = lower[byte..].find("</tr>").map(|k| byte + k + 5).ok_or(Error::Unsupported("a new row in a table without </tr>"))?;
            let line = lower[..open].rfind('\n').map(|k| k + 1).unwrap_or(0);
            let indent: String = source[line..open].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let row = format!("\n{indent}<tr>{}</tr>", "<td></td>".repeat(columns));
            let pos = s.index.u16(close);
            let (new, _) = apply_edits(s, vec![([pos, pos], row)], pos, false);
            s.reparse(new, None);
            Ok(pos + 1 + u16_len(&indent) + "<tr><td>".len())
        }
    }
}

/// Finds an attribute by ASCII case-insensitive name in an HTML opening tag, returning its byte range.
fn find_html_attr(open: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = open.as_bytes();
    let mut i = bytes.iter().position(|&b| b == b'<')? + 1;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/' {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            break;
        }
        let attr_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'>' && bytes[i] != b'/' {
            i += 1;
        }
        let attr_name = &open[attr_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let attr_end = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                i
            } else {
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                i
            }
        } else {
            attr_start + attr_name.len()
        };
        if attr_name.eq_ignore_ascii_case(name) {
            return Some((attr_start, attr_end));
        }
    }
    None
}
