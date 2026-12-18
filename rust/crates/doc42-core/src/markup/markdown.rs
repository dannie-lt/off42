//! Markdown blocks from pulldown-cmark's offset events: every rendered character keeps its exact source range.
use super::{u16_len, Block, Cell, Index, ListLevel, Piece, PieceKind, Span, SpanKind, Style, Syntax};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::ops::Range as Bytes;

pub(crate) const BULLETS: [&str; 3] = ["\u{2022}", "\u{25E6}", "\u{25AA}"];

pub(crate) fn options() -> Options {
    let mut o = Options::empty();
    o.insert(Options::ENABLE_TABLES);
    o.insert(Options::ENABLE_STRIKETHROUGH);
    o.insert(Options::ENABLE_TASKLISTS);
    o
}

enum Container {
    Quote,
    List { ordered: bool, next: u64 },
    Item { ordered: bool, number: u64, first: bool, start: usize },
}

struct Frame {
    kind: SpanKind,
    href: Option<String>,
    range: Bytes<usize>,
    rendered: usize,
    first_child: Option<usize>,
    last_end: usize,
}

#[derive(PartialEq)]
enum Mode {
    Inline,
    Verbatim,
}

struct Leaf {
    block: Block,
    event: Option<Bytes<usize>>,
    frames: Vec<Frame>,
    mode: Mode,
    image: Option<(Bytes<usize>, String)>,
    row: usize,
    column: usize,
    header: bool,
    cell_start: Option<usize>,
}

struct Builder<'a> {
    src: &'a str,
    idx: &'a Index,
    blocks: Vec<Block>,
    containers: Vec<Container>,
    leaf: Option<Leaf>,
}

pub(crate) fn parse(src: &str, idx: &Index) -> Vec<Block> {
    let mut b = Builder { src, idx, blocks: vec![], containers: vec![], leaf: None };
    for (event, range) in Parser::new_ext(src, options()).into_offset_iter() {
        b.event(event, range);
    }
    b.finish_leaf();
    b.blocks
}

fn empty_block(style: Style) -> Block {
    Block {
        style,
        level: 0,
        quote: 0,
        lists: vec![],
        marker: false,
        source: [0, 0],
        content: [0, 0],
        text: String::new(),
        pieces: vec![],
        spans: vec![],
        cells: vec![],
        syntax: Syntax::default(),
    }
}

impl<'a> Builder<'a> {
    fn event(&mut self, event: Event<'_>, range: Bytes<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag, range),
            Event::Text(t) => self.text(&t, range),
            Event::Code(t) => self.code(&t, range),
            Event::SoftBreak => self.atom(" ", range),
            Event::HardBreak => self.atom("\u{2028}", range),
            Event::InlineHtml(t) | Event::Html(t) => {
                if self.leaf.as_ref().is_some_and(|l| l.mode == Mode::Verbatim) {
                    self.text(&t, range);
                } else if t.trim().to_ascii_lowercase().starts_with("<br") {
                    self.atom("\u{2028}", range);
                } else {
                    self.ensure_leaf(range.start);
                    self.touch(range);
                }
            }
            Event::TaskListMarker(checked) => self.atom(if checked { "\u{2611}" } else { "\u{2610}" }, range),
            Event::Rule => {
                self.finish_leaf();
                let mut leaf = self.begin(Style::Rule, None);
                let r = self.trim_newline(range);
                leaf.block.source = self.idx.range(r.clone());
                self.leaf = Some(leaf);
                self.push(PieceKind::Atom, "\u{2E3B}", r, None);
                self.finish_leaf();
            }
            _ => {
                self.ensure_leaf(range.start);
                self.touch(range);
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: Bytes<usize>) {
        match tag {
            Tag::Paragraph => {
                self.finish_leaf();
                let loose = matches!(self.containers.last(), Some(Container::Item { .. }));
                let mut leaf = self.begin(Style::Paragraph, Some(range));
                leaf.block.syntax.loose = loose;
                self.leaf = Some(leaf);
                self.marker();
            }
            Tag::Heading { level, .. } => {
                self.finish_leaf();
                let mut leaf = self.begin(Style::Heading, Some(range));
                leaf.block.level = level as u8;
                self.leaf = Some(leaf);
                self.marker();
            }
            Tag::CodeBlock(kind) => {
                self.finish_leaf();
                let mut leaf = self.begin(Style::Code, Some(range));
                leaf.mode = Mode::Verbatim;
                if let CodeBlockKind::Fenced(_) = kind {
                    leaf.block.syntax.tag = "fence".into();
                }
                self.leaf = Some(leaf);
                self.marker();
            }
            Tag::HtmlBlock => {
                self.finish_leaf();
                let mut leaf = self.begin(Style::Raw, Some(range));
                leaf.mode = Mode::Verbatim;
                self.leaf = Some(leaf);
                self.marker();
            }
            Tag::Table(_) => {
                self.finish_leaf();
                let leaf = self.begin(Style::Table, Some(range));
                self.leaf = Some(leaf);
                self.marker();
            }
            Tag::TableHead => {
                if let Some(l) = &mut self.leaf {
                    l.header = true;
                    l.column = 0;
                }
            }
            Tag::TableRow => {
                if let Some(l) = &mut self.leaf {
                    l.row += 1;
                    l.header = false;
                    l.column = 0;
                }
            }
            Tag::TableCell => {
                let first = self.leaf.as_ref().is_some_and(|l| l.block.cells.is_empty());
                if !first {
                    self.push(PieceKind::Generated, "\n", range.start..range.start, None);
                }
                if let Some(l) = &mut self.leaf {
                    l.cell_start = Some(u16_len(&l.block.text));
                }
                // A cell's content may start after its padding: the cell itself is not a span.
                if let Some(l) = &mut self.leaf {
                    l.block.cells.push(Cell { row: l.row, column: l.column, header: l.header, rendered: [0, 0] });
                }
            }
            Tag::BlockQuote(_) => {
                self.finish_leaf();
                self.containers.push(Container::Quote);
            }
            Tag::List(start) => {
                self.finish_leaf();
                self.containers.push(Container::List { ordered: start.is_some(), next: start.unwrap_or(1) });
            }
            Tag::Item => {
                self.finish_leaf();
                let (ordered, number) = match self.containers.last_mut() {
                    Some(Container::List { ordered, next }) => {
                        let n = *next;
                        *next += 1;
                        (*ordered, n)
                    }
                    _ => (false, 1),
                };
                self.containers.push(Container::Item { ordered, number, first: true, start: range.start });
            }
            Tag::Emphasis => self.open_span(SpanKind::Emphasis, None, range),
            Tag::Strong => self.open_span(SpanKind::Strong, None, range),
            Tag::Strikethrough => self.open_span(SpanKind::Strike, None, range),
            Tag::Link { dest_url, .. } => self.open_span(SpanKind::Link, Some(dest_url.to_string()), range),
            Tag::Image { dest_url, .. } => {
                self.ensure_leaf(range.start);
                self.touch(range.clone());
                if let Some(l) = &mut self.leaf {
                    l.image = Some((range, dest_url.to_string()));
                }
            }
            _ => {
                self.ensure_leaf(range.start);
                self.touch(range);
            }
        }
    }

    fn end(&mut self, tag: TagEnd, range: Bytes<usize>) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::Table => self.finish_leaf(),
            TagEnd::TableCell => {
                // An empty cell gets an empty text piece inside its padding, so the caret and typing can go there.
                if self.leaf.as_ref().is_some_and(|l| l.cell_start == Some(u16_len(&l.block.text))) {
                    let cell = &self.src[range.clone()];
                    let lead = cell.len() - cell.trim_start_matches(' ').len();
                    let at = range.start + lead.min(1).min(cell.len());
                    let source = self.idx.range(at..at);
                    if let Some(l) = &mut self.leaf {
                        let k = u16_len(&l.block.text);
                        l.block.pieces.push(Piece { kind: PieceKind::Text, rendered: [k, k], source, src: None });
                    }
                }
                if let Some(l) = &mut self.leaf {
                    let end = u16_len(&l.block.text);
                    if let (Some(start), Some(cell)) = (l.cell_start.take(), l.block.cells.last_mut()) {
                        cell.rendered = [start, end];
                    }
                    l.column += 1;
                }
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => {
                self.finish_leaf();
                self.containers.pop();
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => self.close_span(range),
            TagEnd::Image => {
                let image = self.leaf.as_mut().and_then(|l| l.image.take());
                if let Some((r, url)) = image {
                    self.push(PieceKind::Atom, "\u{FFFC}", r, Some(url));
                }
            }
            _ => self.touch(range),
        }
    }

    fn begin(&self, style: Style, event: Option<Bytes<usize>>) -> Leaf {
        let mut block = empty_block(style);
        block.quote = self.containers.iter().filter(|c| matches!(c, Container::Quote)).count() as u8;
        block.lists = self
            .containers
            .iter()
            .filter_map(|c| match c {
                Container::Item { ordered, number, .. } => Some(ListLevel { ordered: *ordered, number: *number }),
                _ => None,
            })
            .collect();
        if let Some(r) = &event {
            block.source = self.idx.range(self.trim_newline(r.clone()));
        }
        Leaf { block, event, frames: vec![], mode: Mode::Inline, image: None, row: 0, column: 0, header: false, cell_start: None }
    }

    /// The list marker of an item's first paragraph, rendered as "\t•\t" and anchored to the marker's source.
    fn marker(&mut self) {
        let Some(Container::Item { ordered, number, first, start }) = self.containers.last_mut() else { return };
        if !*first {
            return;
        }
        *first = false;
        let (ordered, number, start) = (*ordered, *number, *start);
        let bytes = self.src.as_bytes();
        let mut a = start;
        while a < bytes.len() && (bytes[a] == b' ' || bytes[a] == b'\t') {
            a += 1;
        }
        let mut e = a;
        while e < bytes.len() && bytes[e].is_ascii_digit() {
            e += 1;
        }
        if e < bytes.len() && matches!(bytes[e], b'-' | b'*' | b'+' | b'.' | b')') {
            e += 1;
        }
        while e < bytes.len() && (bytes[e] == b' ' || bytes[e] == b'\t') {
            e += 1;
        }
        let depth = self.containers.iter().filter(|c| matches!(c, Container::Item { .. })).count();
        let label = if ordered { format!("{number}.") } else { BULLETS[(depth.max(1) - 1) % BULLETS.len()].to_string() };
        if let Some(l) = &mut self.leaf {
            l.block.marker = true;
            l.block.syntax.list_marker = Some(self.idx.range(a..e));
        }
        self.push(PieceKind::Generated, &format!("\t{label}\t"), a..e, None);
    }

    /// Text directly inside a tight list item has no paragraph event: it is a paragraph of its own.
    fn ensure_leaf(&mut self, at: usize) {
        if self.leaf.is_none() {
            let mut leaf = self.begin(Style::Paragraph, None);
            leaf.block.source = [self.idx.u16(at); 2];
            self.leaf = Some(leaf);
            self.marker();
        }
    }

    fn trim_newline(&self, mut r: Bytes<usize>) -> Bytes<usize> {
        let b = self.src.as_bytes();
        while r.end > r.start && (b[r.end - 1] == b'\n' || b[r.end - 1] == b'\r') {
            r.end -= 1;
        }
        r
    }

    fn touch(&mut self, range: Bytes<usize>) {
        if let Some(l) = &mut self.leaf {
            for f in &mut l.frames {
                if f.first_child.is_none() && range.start >= f.range.start {
                    f.first_child = Some(range.start);
                }
                if range.end <= f.range.end {
                    f.last_end = f.last_end.max(range.end);
                }
            }
        }
    }

    fn push(&mut self, kind: PieceKind, text: &str, range: Bytes<usize>, src: Option<String>) {
        if kind != PieceKind::Generated {
            self.ensure_leaf(range.start);
            self.touch(range.clone());
        }
        let source = self.idx.range(range);
        if let Some(l) = &mut self.leaf {
            let start = u16_len(&l.block.text);
            l.block.text.push_str(text);
            let end = u16_len(&l.block.text);
            l.block.pieces.push(Piece { kind, rendered: [start, end], source, src });
        }
    }

    fn atom(&mut self, text: &str, range: Bytes<usize>) {
        if self.leaf.as_ref().is_some_and(|l| l.image.is_some()) {
            self.touch(range);
            return;
        }
        self.push(PieceKind::Atom, text, range, None);
    }

    fn text(&mut self, t: &str, range: Bytes<usize>) {
        self.ensure_leaf(range.start);
        if let Some(l) = &mut self.leaf {
            if let Some((_, _)) = &l.image {
                // Alternative text of a picture: part of the picture atom.
                self.touch(range);
                return;
            }
        }
        let verbatim = self.leaf.as_ref().is_some_and(|l| l.mode == Mode::Verbatim);
        let slice = &self.src[range.clone()];
        if verbatim && slice == t {
            // Code and HTML blocks: line breaks render as line separators within one paragraph.
            let mut at = range.start;
            for part in slice.split_inclusive('\n') {
                let line = part.trim_end_matches('\n');
                if !line.is_empty() {
                    self.push(PieceKind::Text, line, at..at + line.len(), None);
                }
                if part.ends_with('\n') {
                    let nl = at + line.len();
                    self.push(PieceKind::Atom, "\u{2028}", nl..nl + 1, None);
                }
                at += part.len();
            }
        } else if slice == t {
            self.push(PieceKind::Text, t, range, None);
        } else {
            self.push(PieceKind::Atom, t, range, None);
        }
    }

    fn code(&mut self, t: &str, range: Bytes<usize>) {
        let slice = &self.src[range.clone()];
        let open = slice.bytes().take_while(|&c| c == b'`').count();
        let close = slice.bytes().rev().take_while(|&c| c == b'`').count().min(slice.len() - open);
        let inner = range.start + open..range.end - close;
        self.ensure_leaf(range.start);
        let rendered = self.leaf.as_ref().map(|l| u16_len(&l.block.text)).unwrap_or(0);
        self.touch(range.start..inner.start);
        let content = &self.src[inner.clone()];
        if content == t {
            self.push(PieceKind::Text, t, inner.clone(), None);
        } else if content.len() >= 2 && content.starts_with(' ') && content.ends_with(' ') && &content[1..content.len() - 1] == t {
            self.push(PieceKind::Text, t, inner.start + 1..inner.end - 1, None);
        } else if !t.is_empty() {
            self.push(PieceKind::Atom, t, inner.clone(), None);
        }
        self.touch(inner.end..range.end);
        let (open_r, close_r) = (self.idx.range(range.start..inner.start), self.idx.range(inner.end..range.end));
        if let Some(l) = &mut self.leaf {
            let end = u16_len(&l.block.text);
            l.block.spans.push(Span { kind: SpanKind::Code, href: None, open: open_r, close: close_r, content: [rendered, end] });
        }
    }

    fn open_span(&mut self, kind: SpanKind, href: Option<String>, range: Bytes<usize>) {
        self.ensure_leaf(range.start);
        self.touch(range.clone());
        if let Some(l) = &mut self.leaf {
            if l.image.is_some() {
                return;
            }
            let rendered = u16_len(&l.block.text);
            l.frames.push(Frame { kind, href, range: range.clone(), rendered, first_child: None, last_end: range.start });
        }
    }

    fn close_span(&mut self, range: Bytes<usize>) {
        let idx = self.idx;
        let Some(l) = &mut self.leaf else { return };
        if l.image.is_some() {
            return;
        }
        let Some(f) = l.frames.pop() else { return };
        let open_end = f.first_child.unwrap_or(f.range.end).min(f.range.end);
        let close_start = f.last_end.max(open_end).min(f.range.end);
        let end = u16_len(&l.block.text);
        l.block.spans.push(Span {
            kind: f.kind,
            href: f.href,
            open: idx.range(f.range.start..open_end),
            close: idx.range(close_start..f.range.end),
            content: [f.rendered, end],
        });
        self.touch(range);
    }

    fn finish_leaf(&mut self) {
        let Some(mut l) = self.leaf.take() else { return };
        let idx = self.idx;
        // Code and HTML blocks end with a line break that is not part of their text.
        if l.mode == Mode::Verbatim {
            while let Some(last) = l.block.pieces.last() {
                if last.kind == PieceKind::Atom && l.block.text.ends_with('\u{2028}') && last.rendered[1] == u16_len(&l.block.text) {
                    l.block.text.pop();
                    l.block.pieces.pop();
                } else {
                    break;
                }
            }
        }
        let b = &mut l.block;
        let real: Vec<&Piece> = b.pieces.iter().filter(|p| p.kind != PieceKind::Generated).collect();
        let mut start = real.first().map(|p| p.source[0]);
        let mut end = real.last().map(|p| p.source[1]);
        for s in &b.spans {
            start = Some(start.map_or(s.open[0], |v: usize| v.min(s.open[0])));
            end = Some(end.map_or(s.close[1], |v: usize| v.max(s.close[1])));
        }
        match l.event {
            None => {
                let s = start.unwrap_or(b.source[0]);
                b.content = [s, end.unwrap_or(s)];
                b.source = b.content;
            }
            Some(ref event) => {
                let ev = self.idx.range(event.clone());
                let src = b.source;
                match b.style {
                    Style::Heading => {
                        let atx = self.src.as_bytes().get(event.start) == Some(&b'#');
                        let text_start = if atx {
                            let mut k = event.start;
                            let bytes = self.src.as_bytes();
                            while k < bytes.len() && bytes[k] == b'#' {
                                k += 1;
                            }
                            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                                k += 1;
                            }
                            idx.u16(k)
                        } else {
                            ev[0]
                        };
                        let s = start.unwrap_or(text_start);
                        let e = end.unwrap_or(s);
                        b.content = [s, e];
                        if atx {
                            b.syntax.own_open = Some([ev[0], s]);
                        }
                        if src[1] > e {
                            b.syntax.own_close = Some([e, src[1]]);
                        }
                    }
                    Style::Code if b.syntax.tag == "fence" => {
                        let line_end = self.src[event.clone()].find('\n').map(|k| idx.u16(event.start + k + 1)).unwrap_or(src[1]);
                        let s = start.unwrap_or(line_end);
                        let e = end.unwrap_or(s);
                        b.content = [s, e];
                        b.syntax.own_open = Some([src[0], s]);
                        if src[1] > e {
                            b.syntax.own_close = Some([e, src[1]]);
                        }
                    }
                    _ => {
                        let s = start.unwrap_or(src[0]);
                        b.content = [s, end.unwrap_or(s).max(s)];
                    }
                }
            }
        }
        // Spaces at the end of a paragraph are not rendered by CommonMark; the editor shows them, so a space typed
        // there keeps the caret after it and the next word is not glued on.
        if b.style == Style::Paragraph && l.event.is_some() {
            let e = b.content[1];
            let bytes = self.src.as_bytes();
            let (from, mut k) = (idx.byte(e), idx.byte(e));
            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                k += 1;
            }
            if k > from && (k == bytes.len() || bytes[k] == b'\n' || bytes[k] == b'\r') {
                let start = u16_len(&b.text);
                b.text.push_str(&self.src[from..k]);
                let end = u16_len(&b.text);
                b.pieces.push(Piece { kind: PieceKind::Text, rendered: [start, end], source: [e, idx.u16(k)], src: None });
                b.content[1] = idx.u16(k);
                if b.source[1] < b.content[1] {
                    b.source[1] = b.content[1];
                }
            }
        }
        // Comment-only HTML blocks show nothing: they stay in the source between blocks.
        if b.style == Style::Raw {
            let raw = self.src[idx.byte(b.source[0])..idx.byte(b.source[1])].trim();
            if raw.is_empty()
                || raw == "<!-->"
                || raw == "<!--->"
                || (raw.len() >= 7 && raw.starts_with("<!--") && raw.ends_with("-->") && !raw[4..raw.len() - 3].contains("-->"))
            {
                return;
            }
        }
        self.blocks.push(l.block);
    }
}
