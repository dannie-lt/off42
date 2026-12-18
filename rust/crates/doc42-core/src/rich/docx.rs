//! Strict WordprocessingML subset: paragraphs, direct run formatting and page geometry.
use super::*;
mod comments;
mod headers;
mod images;
mod layout;
mod links;
mod nested;
mod notes;
mod numbering;
mod sections;
mod styles;
mod toc;
use std::io::{Cursor, Read, Write};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Tracked-change marks found while reading paragraphs: (paragraph, byte range or
/// None for the paragraph mark, insertion, author, date).
type RevisionMark = (u64, Option<(usize, usize)>, bool, String, Option<String>);
/// Per-paragraph revision spans used while writing: (range, insertion, author, date).
#[derive(Clone, Default)]
struct ParagraphRevisions {
    spans: Vec<(std::ops::Range<usize>, bool, String, Option<String>)>,
    mark: Option<(bool, String, Option<String>)>,
}
thread_local! {
    static READ_REVISIONS: std::cell::RefCell<Vec<RevisionMark>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The paragraph being read had its anchored drawings read already (body paragraphs only).
    static ANCHORS_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WRITE_REVISIONS: std::cell::RefCell<(std::collections::HashMap<u64, ParagraphRevisions>, u64)> =
        std::cell::RefCell::new(Default::default());
}
fn revision_attributes(author: &str, date: &Option<String>) -> String {
    let id = WRITE_REVISIONS.with(|w| {
        let mut w = w.borrow_mut();
        w.1 += 1;
        w.1
    });
    format!(
        " w:id=\"{id}\" w:author=\"{}\"{}",
        esc(if author.is_empty() { "DOC42" } else { author }),
        date.as_ref()
            .map(|d| format!(" w:date=\"{}\"", esc(d)))
            .unwrap_or_default()
    )
}
/// Write one run piece, wrapping the parts inside tracked changes in w:ins / w:del.
fn write_tracked(
    body: &mut String,
    run: &Run,
    text: &str,
    offset: usize,
    revisions: Option<&ParagraphRevisions>,
) -> Result<(), Error> {
    let Some(revisions) = revisions.filter(|r| !r.spans.is_empty()) else {
        return write_run(body, run, text);
    };
    let end = offset + text.len();
    let mut cuts = vec![offset, end];
    for (range, ..) in &revisions.spans {
        for cut in [range.start, range.end] {
            if cut > offset && cut < end && text.is_char_boundary(cut - offset) {
                cuts.push(cut);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let piece = &text[a - offset..b - offset];
        let span = revisions
            .spans
            .iter()
            .find(|(range, ..)| range.start <= a && b <= range.end);
        let Some((_, insertion, author, date)) = span else {
            write_run(body, run, piece)?;
            continue;
        };
        let mut xml = String::new();
        write_run(&mut xml, run, piece)?;
        if xml.is_empty() {
            continue;
        }
        if !insertion {
            xml = xml
                .replace("<w:t xml:space=\"preserve\">", "<w:delText xml:space=\"preserve\">")
                .replace("</w:t>", "</w:delText>");
        }
        let tag = if *insertion { "ins" } else { "del" };
        let open = xml.find("<w:r>").ok_or_else(|| bad("DOCX tracked run"))?;
        let close = xml.rfind("</w:r>").ok_or_else(|| bad("DOCX tracked run"))? + "</w:r>".len();
        xml.insert_str(close, &format!("</w:{tag}>"));
        xml.insert_str(open, &format!("<w:{tag}{}>", revision_attributes(author, date)));
        body.push_str(&xml);
    }
    Ok(())
}
/// Keep word/settings.xml w:trackRevisions in step with the document.
fn track_setting(parts: &mut std::collections::BTreeMap<String, Vec<u8>>, on: bool) -> Result<(), Error> {
    const BEFORE: &[&str] = &[
        "writeProtection", "view", "zoom", "removePersonalInformation", "removeDateAndTime",
        "doNotDisplayPageBoundaries", "displayBackgroundShape", "printPostScriptOverText",
        "printFractionalCharacterWidth", "printFormsData", "embedTrueTypeFonts",
        "embedSystemFonts", "saveSubsetFonts", "saveFormsData", "mirrorMargins",
        "alignBordersAndEdges", "bordersDoNotSurroundHeader", "bordersDoNotSurroundFooter",
        "gutterAtTop", "hideSpellingErrors", "hideGrammaticalErrors", "activeWritingStyle",
        "proofState", "formsDesign", "attachedTemplate", "linkStyles",
        "stylePaneFormatFilter", "stylePaneSortMethod", "documentType", "mailMerge",
        "revisionView",
    ];
    flag_setting(parts, "trackRevisions", BEFORE, on)
}
/// Keep an on/off element of word/settings.xml in step with the document; `before` names the settings that
/// precede it in the schema's order.
fn flag_setting(
    parts: &mut std::collections::BTreeMap<String, Vec<u8>>,
    name: &str,
    before: &[&str],
    on: bool,
) -> Result<(), Error> {
    const PATH: &str = "word/settings.xml";
    let Some(bytes) = parts.get(PATH) else {
        if !on {
            return Ok(());
        }
        parts.insert(PATH.into(), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:settings xmlns:w=\"{W}\"><w:{name}/></w:settings>").into_bytes());
        let rels = "word/_rels/document.xml.rels";
        let mut xml = String::from_utf8(parts.get(rels).cloned().unwrap_or_else(|| b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_vec())).map_err(bad)?;
        let close = xml.rfind("</").ok_or_else(|| bad("DOCX relationships"))?;
        xml.insert_str(close, "<Relationship Id=\"rIdDoc42Settings\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>");
        parts.insert(rels.into(), xml.into_bytes());
        if let Some(types) = parts.get("[Content_Types].xml") {
            let mut types = String::from_utf8(types.clone()).map_err(bad)?;
            if !types.contains("/word/settings.xml") {
                let close = types.rfind("</").ok_or_else(|| bad("DOCX content types"))?;
                types.insert_str(close, "<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>");
                parts.insert("[Content_Types].xml".into(), types.into_bytes());
            }
        }
        return Ok(());
    };
    let xml = String::from_utf8(bytes.clone()).map_err(bad)?;
    let doc = roxmltree::Document::parse(&xml).map_err(bad)?;
    let root = doc.root_element();
    let existing = root.children().find(|n| n.has_tag_name((W, name)));
    let edited = match (existing, on) {
        (Some(node), false) => {
            let range = node.range();
            format!("{}{}", &xml[..range.start], &xml[range.end..])
        }
        (None, true) => {
            let at = root
                .children()
                .filter(|n| n.is_element() && before.iter().any(|name| n.has_tag_name((W, *name))))
                .last()
                .map(|n| n.range().end)
                .or_else(|| {
                    let start = root.range().start;
                    xml[start..].find('>').map(|i| start + i + 1)
                })
                .ok_or_else(|| bad("DOCX settings"))?;
            if xml[..at].ends_with("/>") && at == root.range().end {
                return Err(bad("DOCX settings"));
            }
            format!("{}<w:{name}/>{}", &xml[..at], &xml[at..])
        }
        _ => return Ok(()),
    };
    parts.insert(PATH.into(), edited.into_bytes());
    Ok(())
}
fn bad(e: impl std::fmt::Display) -> Error {
    Error::Invalid(e.to_string())
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn package(files: &std::collections::BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, Error> {
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        out.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .map_err(bad)?;
        out.write_all(content).map_err(bad)?;
    }
    Ok(out.finish().map_err(bad)?.into_inner())
}
pub(super) fn encode(s: &State) -> Result<Vec<u8>, Error> {
    // Page fields with a number format of their own are written with their switch (`PAGE \* roman`).
    let with_switches;
    let s = if s.layout.field_formats.is_empty() {
        s
    } else {
        with_switches = extras::unsettle_page_fields(s);
        &with_switches
    };
    let media_slots = images::media_slots(s)?;
    // A section break block is written only where a section begins after it (the section's w:sectPr ends it).
    if s.blocks.iter().enumerate().any(|(index, b)| {
        matches!(b, Block::SectionBreak) && !s.sections.iter().any(|sec| sec.start_block == index + 1)
    }) {
        return Err(Error::Unsupported("DOCX section break".into()));
    }
    let extras = &s.layout;
    if extras.section_headers.keys().any(|k| *k >= s.sections.len()) {
        return Err(Error::Unsupported("DOCX section headers".into()));
    }
    let header_ids: std::collections::HashSet<_> = s
        .sections
        .iter()
        .flat_map(|sec| sec.header.iter().chain(&sec.footer))
        .chain(extras.paragraphs())
        .map(|p| p.id)
        .collect();
    let written_ids: std::collections::HashSet<u64> = s
        .blocks
        .iter()
        .flat_map(|b| match b {
            Block::Paragraph(p) => vec![p.id],
            Block::Table(t) => t.rows.iter().flatten().flat_map(|c| c.paragraphs.iter().map(|p| p.id)).collect(),
            _ => vec![],
        })
        .chain(header_ids.iter().copied())
        .collect();
    if s.fields.iter().any(|f| !written_ids.contains(&f.at.paragraph) || layout::instruction(&f.kind).is_none()) {
        return Err(Error::Unsupported("DOCX fields other than page, date, time and document fields".into()));
    }
    let body_ids: std::collections::HashSet<_> = s
        .blocks
        .iter()
        .flat_map(|b| match b {
            Block::Paragraph(p) => vec![p.id],
            Block::Table(t) => t
                .rows
                .iter()
                .flatten()
                .flat_map(|c| c.paragraphs.iter().map(|p| p.id))
                .collect(),
            _ => vec![],
        })
        .collect();
    if s.comments
        .iter()
        .any(|c| !body_ids.contains(&c.start.paragraph) || !body_ids.contains(&c.end.paragraph))
    {
        return Err(Error::Unsupported("DOCX comments outside body text".into()));
    }
    if s.footnotes
        .iter()
        .any(|n| !body_ids.contains(&n.at.paragraph))
    {
        return Err(Error::Unsupported("DOCX note anchors outside body".into()));
    }
    if s.bookmarks.iter().any(|b| {
        !body_ids.contains(&b.start.paragraph)
            || !body_ids.contains(&b.end.paragraph)
            || b.name.len() > 40
            || !b
                .name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            || !b
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || s.tables_of_contents
                .iter()
                .flat_map(|t| &t.entries)
                .any(|e| {
                    b.name == format!("DOC42_H{}", e.heading)
                        && (b.start.paragraph != e.heading || b.start.offset != 0)
                })
    }) {
        return Err(Error::Unsupported(
            "DOCX bookmark name, target or conflict".into(),
        ));
    }
    if s.sections
        .iter()
        .flat_map(|sec| sec.header.iter().chain(&sec.footer))
        .chain(s.footnotes.iter().flat_map(|n| &n.paragraphs))
        .any(|p| p.runs.iter().any(|r| r.link.is_some()))
    {
        return Err(Error::Unsupported("DOCX links in headers or notes".into()));
    }
    let mut tracked: std::collections::HashMap<u64, ParagraphRevisions> = Default::default();
    for revision in &s.revisions {
        let parts = super::revisions::segments(s, &revision.start, &revision.end)?;
        let last = parts.len() - 1;
        for (index, (id, range)) in parts.into_iter().enumerate() {
            if !body_ids.contains(&id) {
                return Err(Error::Unsupported("DOCX tracked changes outside body text".into()));
            }
            let entry = tracked.entry(id).or_default();
            if !range.is_empty() {
                entry.spans.push((range, revision.insertion, revision.author.clone(), revision.date.clone()));
            }
            if index < last {
                entry.mark = Some((revision.insertion, revision.author.clone(), revision.date.clone()));
            }
        }
    }
    WRITE_REVISIONS.with(|w| *w.borrow_mut() = (tracked, 0));
    struct ClearRevisions;
    impl Drop for ClearRevisions {
        fn drop(&mut self) {
            WRITE_REVISIONS.with(|w| *w.borrow_mut() = Default::default());
        }
    }
    let _clear = ClearRevisions;
    // Drawings anchored in table cells, headers, footers and notes, which write_paragraph puts in place.
    let _drawings = nested::prepare(s, |out, p| write_paragraph(out, p, &s.fields, &[], &[], &[]))?;
    let mut body = String::new();
    let mut parts = s.docx_parts.clone();
    // Floating pictures go into the paragraph that follows them (Word anchors them to a paragraph).
    let mut floating = String::new();
    // Where the properties of the last body paragraph end, while nothing follows it: a section that ends there
    // keeps its w:sectPr in that paragraph.
    let mut last_properties: Option<usize> = None;
    for (index, b) in s.blocks.iter().enumerate() {
        // The last block of a section other than the last: its w:sectPr goes into the last paragraph.
        if let Some(ending) = s.sections.iter().position(|sec| sec.start_block == index).filter(|k| *k > 0).map(|k| k - 1) {
            let properties = sections::write(&mut parts, s, ending)?;
            if !floating.is_empty() {
                body.push_str(&format!("<w:p><w:pPr>{properties}</w:pPr>{}</w:p>", std::mem::take(&mut floating)));
            } else if let Some(at) = last_properties.take() {
                body.insert_str(at, &properties);
            } else {
                body.push_str(&format!("<w:p><w:pPr>{properties}</w:pPr></w:p>"));
            }
        }
        if !floating.is_empty() && !matches!(b, Block::Paragraph(_) | Block::Image(_) | Block::SectionBreak) {
            body.push_str(&format!("<w:p>{}</w:p>", std::mem::take(&mut floating)));
        }
        let block_start = body.len();
        match b {
            Block::Image(image) if extras.floats.contains_key(&image.id) => {
                floating.push_str(&layout::picture_run(
                    image,
                    media_slots[&image.id],
                    &extras.floats[&image.id],
                    extras.crops.get(&image.id),
                )?);
            }
            Block::Paragraph(p) => {
                if super::cached_toc_paragraph(s, p.id)
                    && (s
                        .comments
                        .iter()
                        .any(|c| c.start.paragraph == p.id || c.end.paragraph == p.id)
                        || s.footnotes.iter().any(|n| n.at.paragraph == p.id)
                        || s.bookmarks
                            .iter()
                            .any(|b| b.start.paragraph == p.id || b.end.paragraph == p.id)
                        || s.fields.iter().any(|f| f.at.paragraph == p.id))
                {
                    return Err(Error::Unsupported("annotations in cached Word TOC".into()));
                }
                if let Some(raw) = s.tables_of_contents.iter().find_map(|toc| {
                    let index = toc.entries.iter().position(|e| e.paragraph == p.id)?;
                    toc.docx_cached.as_ref()?.get(index)
                }) {
                    body.push_str(raw);
                    last_properties = None;
                    continue;
                }
                let entry = s
                    .tables_of_contents
                    .iter()
                    .flat_map(|t| &t.entries)
                    .find(|e| e.paragraph == p.id);
                let mut copy = p.clone();
                if entry.is_some() {
                    if s.comments
                        .iter()
                        .any(|c| c.start.paragraph == p.id || c.end.paragraph == p.id)
                        || s.footnotes.iter().any(|n| n.at.paragraph == p.id)
                        || s.fields.iter().any(|f| f.at.paragraph == p.id)
                    {
                        return Err(Error::Unsupported("annotations on DOCX TOC entries".into()));
                    }
                    for run in &mut copy.runs {
                        run.link = None;
                    }
                }
                let mut xml = String::new();
                write_paragraph(
                    &mut xml,
                    &copy,
                    &s.fields,
                    &s.comments,
                    &s.footnotes,
                    &s.bookmarks,
                )?;
                let pos = xml
                    .find("</w:pPr>")
                    .ok_or_else(|| bad("DOCX paragraph properties"))?
                    + "</w:pPr>".len();
                if s.tables_of_contents
                    .iter()
                    .filter(|t| t.docx_cached.is_none())
                    .flat_map(|t| &t.entries)
                    .any(|e| e.heading == p.id)
                    && !s.bookmarks.iter().any(|b| {
                        b.name == format!("DOC42_H{}", p.id)
                            && b.start.paragraph == p.id
                            && b.start.offset == 0
                    })
                {
                    xml.insert_str(pos, &format!("<w:bookmarkStart w:id=\"{}\" w:name=\"DOC42_H{}\"/><w:bookmarkEnd w:id=\"{}\"/>", p.id, p.id, p.id));
                }
                if let Some(entry) = entry {
                    xml.insert_str(
                        pos,
                        &format!("<w:hyperlink w:anchor=\"DOC42_H{}\">", entry.heading),
                    );
                    let close = xml.rfind("</w:p>").ok_or_else(|| bad("DOCX paragraph"))?;
                    xml.insert_str(close, "</w:hyperlink>");
                    if !floating.is_empty() || extras.shapes.iter().any(|shape| shape.anchor == p.id) {
                        return Err(Error::Unsupported("DOCX drawing on a table of contents entry".into()));
                    }
                    if let Some(toc) = s
                        .tables_of_contents
                        .iter()
                        .find(|t| t.entries.first().is_some_and(|e| e.paragraph == p.id))
                    {
                        if toc.max_level > 8 {
                            return Err(Error::Unsupported("Word TOC outline level 10".into()));
                        }
                        xml.insert_str(pos, &format!("<w:r><w:fldChar w:fldCharType=\"begin\" w:dirty=\"1\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> TOC \\o &quot;{}-{}&quot; \\h \\z \\u </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>", toc.min_level + 1, toc.max_level + 1));
                    }
                    if s.tables_of_contents
                        .iter()
                        .any(|t| t.entries.last().is_some_and(|e| e.paragraph == p.id))
                    {
                        let close = xml.rfind("</w:p>").ok_or_else(|| bad("DOCX paragraph"))?;
                        xml.insert_str(close, "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
                    }
                }
                let mut drawings = std::mem::take(&mut floating);
                for shape in extras.shapes.iter().filter(|shape| shape.anchor == p.id) {
                    drawings.push_str(&layout::shape_run(shape, |out, text| {
                        write_paragraph(out, text, &s.fields, &[], &[], &[])
                    })?);
                }
                if !drawings.is_empty() {
                    xml.insert_str(pos, &drawings);
                }
                body.push_str(&xml);
            }
            Block::Table(t) => {
                body.push_str("<w:tbl>");
                let header_rows = usize::from(extras.header_rows.get(&t.id).copied().unwrap_or(0));
                if !t.column_widths_twips.is_empty() {
                    body.push_str("<w:tblGrid>");
                    for width in &t.column_widths_twips {
                        body.push_str(&format!("<w:gridCol w:w=\"{width}\"/>"));
                    }
                    body.push_str("</w:tblGrid>");
                }
                let layout = super::table_edit::table_layout(t)?;
                for (row_index, row) in t.rows.iter().enumerate() {
                    body.push_str("<w:tr>");
                    if row_index < header_rows {
                        body.push_str("<w:trPr><w:tblHeader/></w:trPr>");
                    }
                    for (index, cell) in row.iter().enumerate() {
                        let (owner_row, owner_col) = layout[row_index][index];
                        if index != owner_col {
                            continue;
                        }
                        let visual = &t.rows[owner_row][owner_col];
                        if cell.paragraphs.is_empty() {
                            return Err(Error::Unsupported(
                                "DOCX merged, bordered, shaded or empty table cells".into(),
                            ));
                        }
                        body.push_str("<w:tc>");
                        if visual.col_span > 1
                            || visual.row_span > 1
                            || visual.fill.is_some()
                            || visual.border.is_some()
                        {
                            body.push_str("<w:tcPr>");
                            if visual.col_span > 1 {
                                body.push_str(&format!(
                                    "<w:gridSpan w:val=\"{}\"/>",
                                    visual.col_span
                                ));
                            }
                            if visual.row_span > 1 {
                                body.push_str(if row_index == owner_row {
                                    "<w:vMerge w:val=\"restart\"/>"
                                } else {
                                    "<w:vMerge/>"
                                });
                            }
                            if let Some(fill) = visual.fill {
                                if fill > 0xffffff {
                                    return Err(bad("invalid cell background"));
                                }
                                body.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill:06X}\"/>"));
                            }
                            if let Some(border) = &visual.border {
                                if border.width_twips == 0
                                    || border.width_twips % 5 != 0
                                    || border.color > 0xffffff
                                {
                                    return Err(Error::Unsupported(
                                        "DOCX table border width or color".into(),
                                    ));
                                }
                                body.push_str("<w:tcBorders>");
                                for edge in ["top", "left", "bottom", "right"] {
                                    let bottom = owner_row + visual.row_span as usize - 1;
                                    if edge == "top" && row_index != owner_row
                                        || edge == "bottom" && row_index != bottom
                                    {
                                        continue;
                                    }
                                    body.push_str(&format!("<w:{edge} w:val=\"single\" w:sz=\"{}\" w:space=\"0\" w:color=\"{:06X}\"/>", u32::from(border.width_twips) * 2 / 5, border.color));
                                }
                                body.push_str("</w:tcBorders>");
                            }
                            body.push_str("</w:tcPr>");
                        }
                        if row_index == owner_row {
                            for p in &cell.paragraphs {
                                write_paragraph(
                                    &mut body,
                                    p,
                                    &s.fields,
                                    &s.comments,
                                    &s.footnotes,
                                    &s.bookmarks,
                                )?;
                            }
                        } else {
                            body.push_str("<w:p/>");
                        }
                        body.push_str("</w:tc>");
                    }
                    body.push_str("</w:tr>");
                }
                body.push_str("</w:tbl>");
            }
            Block::Image(image) => body.push_str(&images::paragraph(image, media_slots[&image.id], extras.crops.get(&image.id))?),
            Block::SectionBreak => {}
        }
        if body.len() > block_start {
            last_properties = match b {
                Block::Paragraph(_) => body[block_start..].find("</w:pPr>").map(|at| block_start + at),
                _ => None,
            };
        }
    }
    if !floating.is_empty() {
        body.push_str(&format!("<w:p>{floating}</w:p>"));
    }
    body.push_str(&sections::write(&mut parts, s, s.sections.len() - 1)?);
    let doc=format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"{W}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:wps=\"{}\"><w:body>{body}</w:body></w:document>", layout::SHAPE_NAMESPACE);
    let ct="<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".to_owned();
    let rel="<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".to_owned();
    for name in parts.keys() {
        if !safe_part_name(name) {
            return Err(Error::Unsupported(format!("DOCX package part {name}")));
        }
    }
    parts
        .entry("[Content_Types].xml".into())
        .or_insert_with(|| ct.into_bytes());
    parts
        .entry("_rels/.rels".into())
        .or_insert_with(|| rel.into_bytes());
    numbering::add_parts(&mut parts, s)?;
    images::add_parts(&mut parts, &s.blocks, &media_slots)?;
    links::write_rels(&mut parts, s)?;
    comments::write(&mut parts, &s.comments)?;
    notes::write(&mut parts, &s.footnotes)?;
    track_setting(&mut parts, s.track_changes)?;
    flag_setting(&mut parts, "evenAndOddHeaders", layout::BEFORE_EVEN_AND_ODD, extras.even_and_odd_headers)?;
    parts.insert("word/document.xml".into(), doc.into_bytes());
    nested::add_relationships(&mut parts, s)?;
    package(&parts)
}
/// Writes a paragraph, with the drawings anchored to it when it is outside the body (see [`nested`]).
fn write_paragraph(
    body: &mut String,
    p: &Paragraph,
    fields: &[Field],
    comments: &[Annotation],
    notes: &[Footnote],
    bookmarks: &[Bookmark],
) -> Result<(), Error> {
    let start = body.len();
    write_paragraph_text(body, p, fields, comments, notes, bookmarks)?;
    if let Some(runs) = nested::runs(p.id) {
        let at = body[start..].find("</w:pPr>").ok_or_else(|| bad("DOCX paragraph properties"))? + start + "</w:pPr>".len();
        body.insert_str(at, &runs);
    }
    Ok(())
}
fn write_paragraph_text(
    body: &mut String,
    p: &Paragraph,
    fields: &[Field],
    comments: &[Annotation],
    notes: &[Footnote],
    bookmarks: &[Bookmark],
) -> Result<(), Error> {
    if !p.style.odt_extra.is_empty() || p.runs.iter().any(|r| !extras::only_text_position(&r.style)) {
        return Err(Error::Unsupported(
            "DOCX cannot preserve OpenDocument style attributes".into(),
        ));
    }
    let list_ref = p
        .style
        .list
        .as_ref()
        .map(|list| {
            format!(
                "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{}\"/></w:numPr>",
                list.level, list.id
            )
        })
        .unwrap_or_default();
    let a = match p.style.alignment {
        Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
        Alignment::Justify => "both",
    };
    let style_ref = p
        .style
        .source_style
        .as_ref()
        .map(|name| format!("<w:pStyle w:val=\"{}\"/>", esc(name)))
        .unwrap_or_default();
    let extras = format!(
        "<w:keepNext w:val=\"{}\"/><w:keepLines w:val=\"{}\"/><w:pageBreakBefore w:val=\"{}\"/>{}",
        u8::from(p.style.keep_with_next),
        u8::from(p.style.keep_lines),
        u8::from(p.style.page_break_before),
        p.style
            .outline_level
            .map(|v| format!("<w:outlineLvl w:val=\"{v}\"/>"))
            .unwrap_or_default()
    );
    let tabs = if p.style.tabs_twips.is_empty() {
        String::new()
    } else {
        format!(
            "<w:tabs>{}</w:tabs>",
            p.style
                .tabs_twips
                .iter()
                .map(|n| format!("<w:tab w:val=\"left\" w:pos=\"{n}\"/>"))
                .collect::<String>()
        )
    };
    let first = if p.style.first_line_twips < 0 {
        format!(
            "w:hanging=\"{}\"",
            i64::from(p.style.first_line_twips).unsigned_abs()
        )
    } else {
        format!("w:firstLine=\"{}\"", p.style.first_line_twips)
    };
    let revisions = WRITE_REVISIONS.with(|w| w.borrow().0.get(&p.id).cloned());
    let mark = revisions
        .as_ref()
        .and_then(|r| r.mark.as_ref())
        .map(|(insertion, author, date)| {
            let tag = if *insertion { "ins" } else { "del" };
            format!("<w:rPr><w:{tag}{}/></w:rPr>", revision_attributes(author, date))
        })
        .unwrap_or_default();
    let spacing = if p.style.line_multiple_240 != 0 {
        format!(r#"w:line="{}" w:lineRule="auto""#, p.style.line_multiple_240)
    } else if p.style.line_twips == 0 {
        r#"w:line="240" w:lineRule="auto""#.to_owned()
    } else {
        format!(r#"w:line="{}" w:lineRule="exact""#, p.style.line_twips)
    };
    body.push_str(&format!("<w:p><w:pPr>{style_ref}{list_ref}{extras}{tabs}<w:jc w:val=\"{a}\"/><w:ind w:left=\"{}\" w:right=\"{}\" {first}/><w:spacing w:before=\"{}\" w:after=\"{}\" {spacing}/>{mark}</w:pPr>",p.style.left_twips,p.style.right_twips,p.style.before_twips,p.style.after_twips));
    enum Marker<'a> {
        Field(&'a Field),
        Start(u64),
        End(u64),
        Note(&'a Footnote),
        BookmarkStart(&'a Bookmark),
        BookmarkEnd(u64),
    }
    let mut markers: Vec<(usize, u8, Marker<'_>)> = fields
        .iter()
        .filter(|f| f.at.paragraph == p.id)
        .map(|f| (f.at.offset, 1, Marker::Field(f)))
        .collect();
    for comment in comments {
        if comment.start.paragraph == p.id {
            markers.push((comment.start.offset, 0, Marker::Start(comment.id)));
        }
        if comment.end.paragraph == p.id {
            markers.push((comment.end.offset, 2, Marker::End(comment.id)));
        }
    }
    for bookmark in bookmarks {
        if bookmark.start.paragraph == p.id {
            markers.push((bookmark.start.offset, 0, Marker::BookmarkStart(bookmark)));
        }
        if bookmark.end.paragraph == p.id {
            markers.push((bookmark.end.offset, 2, Marker::BookmarkEnd(bookmark.id)));
        }
    }
    for note in notes {
        if note.at.paragraph == p.id {
            markers.push((note.at.offset, 1, Marker::Note(note)));
        }
    }
    markers.sort_by_key(|(offset, priority, _)| (*offset, *priority));
    let mut index = 0;
    let mut base = 0;
    let emit = |body: &mut String, marker: &Marker<'_>| -> Result<(), Error> {
        match marker {
            Marker::Field(field) => write_field(body, &field.kind)?,
            Marker::Start(id) => body.push_str(&format!("<w:commentRangeStart w:id=\"{id}\"/>")),
            Marker::End(id) => body.push_str(&format!(
                "<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:commentReference w:id=\"{id}\"/></w:r>"
            )),
            Marker::BookmarkStart(bookmark) => body.push_str(&format!(
                "<w:bookmarkStart w:id=\"{}\" w:name=\"{}\"/>",
                bookmark.id,
                esc(&bookmark.name)
            )),
            Marker::BookmarkEnd(id) => body.push_str(&format!("<w:bookmarkEnd w:id=\"{id}\"/>")),
            Marker::Note(note) => {
                let tag = if note.endnote {
                    "endnoteReference"
                } else {
                    "footnoteReference"
                };
                body.push_str(&format!("<w:r><w:{tag} w:id=\"{}\"/></w:r>", note.id));
            }
        }
        Ok(())
    };
    for run in &p.runs {
        let end = base + run.text.len();
        let mut cursor = base;
        while index < markers.len() && markers[index].0 <= end {
            let at = markers[index].0;
            let piece = run
                .text
                .get(cursor - base..at - base)
                .ok_or_else(|| bad("DOCX anchor boundary"))?;
            write_tracked(body, run, piece, cursor, revisions.as_ref())?;
            emit(body, &markers[index].2)?;
            cursor = at;
            index += 1;
        }
        write_tracked(
            body,
            run,
            run.text
                .get(cursor - base..)
                .ok_or_else(|| bad("DOCX anchor boundary"))?,
            cursor,
            revisions.as_ref(),
        )?;
        base = end;
    }
    while index < markers.len() {
        if markers[index].0 != base {
            return Err(bad("DOCX anchor position"));
        }
        emit(body, &markers[index].2)?;
        index += 1;
    }
    body.push_str("</w:p>");
    Ok(())
}
fn write_field(body: &mut String, kind: &FieldKind) -> Result<(), Error> {
    // A page field with a number format of its own is written with its instruction (see `encode`).
    let page = match kind {
        FieldKind::Custom(instruction) => extras::page_field_instruction(instruction).map(|(count, format)| (instruction.clone(), count, format)),
        _ => None,
    };
    if let Some((instruction, _, format)) = page {
        let shown = format.unwrap_or_default().format(1);
        body.push_str(&format!(
            "<w:fldSimple w:instr=\"{}\"><w:r><w:t>{shown}</w:t></w:r></w:fldSimple>",
            esc(&instruction)
        ));
        return Ok(());
    }
    let instruction = layout::instruction(kind).ok_or_else(|| Error::Unsupported("DOCX field".into()))?;
    if matches!(kind, FieldKind::PageNumber | FieldKind::PageCount) {
        body.push_str(&format!(
            "<w:fldSimple w:instr=\"{instruction}\"><w:r><w:t>1</w:t></w:r></w:fldSimple>"
        ));
    } else {
        // Word fills in the date, time and document properties when it opens or prints the document.
        body.push_str(&format!("<w:fldSimple w:instr=\"{instruction}\"/>"));
    }
    Ok(())
}
fn write_run(body: &mut String, r: &Run, text: &str) -> Result<(), Error> {
    if text.is_empty() {
        return Ok(());
    }
    if let Some(link) = &r.link {
        if let Some(anchor) = link.strip_prefix('#') {
            body.push_str(&format!("<w:hyperlink w:anchor=\"{}\">", esc(anchor)));
        } else {
            body.push_str(&format!(
                "<w:hyperlink r:id=\"{}\">",
                links::relation_id(link)
            ));
        }
    }
    if r.text
        .chars()
        .any(|c| c == '\0' || (c.is_control() && !matches!(c, '\t' | '\n' | '\r')))
    {
        return Err(Error::Unsupported("XML control character".into()));
    }
    let t = &r.style;
    let style_ref = t
        .source_style
        .as_ref()
        .map(|name| format!("<w:rStyle w:val=\"{}\"/>", esc(name)))
        .unwrap_or_default();
    let color = if let Some(value) = t.color {
        format!(
            "<w:color w:val=\"{value:06X}\"{}{}{} />",
            t.theme_color
                .as_ref()
                .map(|v| format!(" w:themeColor=\"{}\"", esc(v)))
                .unwrap_or_default(),
            t.theme_tint
                .as_ref()
                .map(|v| format!(" w:themeTint=\"{}\"", esc(v)))
                .unwrap_or_default(),
            t.theme_shade
                .as_ref()
                .map(|v| format!(" w:themeShade=\"{}\"", esc(v)))
                .unwrap_or_default()
        )
    } else {
        String::new()
    };
    body.push_str(&format!("<w:r><w:rPr>{style_ref}<w:rFonts w:ascii=\"{}\" w:hAnsi=\"{}\"/><w:sz w:val=\"{}\"/><w:b w:val=\"{}\"/><w:i w:val=\"{}\"/><w:u w:val=\"{}\"/><w:strike w:val=\"{}\"/>{color}{}{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",esc(&t.font),esc(&t.font),t.size_half_points,u8::from(t.bold),u8::from(t.italic),if t.underline {"single"} else {"none"},u8::from(t.strike),highlight_xml(t.highlight),match extras::vertical_position(t) { 1 => "<w:vertAlign w:val=\"superscript\"/>", -1 => "<w:vertAlign w:val=\"subscript\"/>", _ => "" },esc(text)));
    if r.link.is_some() {
        body.push_str("</w:hyperlink>");
    }
    Ok(())
}
/// Word's named highlight colours; other colours are written as run shading.
pub(super) const HIGHLIGHTS: [(&str, u32); 16] = [
    ("yellow", 0xFFFF00), ("green", 0x00FF00), ("cyan", 0x00FFFF), ("magenta", 0xFF00FF), ("blue", 0x0000FF),
    ("red", 0xFF0000), ("darkBlue", 0x000080), ("darkCyan", 0x008080), ("darkGreen", 0x008000),
    ("darkMagenta", 0x800080), ("darkRed", 0x800000), ("darkYellow", 0x808000), ("darkGray", 0x808080),
    ("lightGray", 0xC0C0C0), ("black", 0x000000), ("white", 0xFFFFFF),
];
fn highlight_xml(highlight: Option<u32>) -> String {
    match highlight {
        None => String::new(),
        Some(c) => match HIGHLIGHTS.iter().find(|(_, v)| *v == c & 0xFF_FFFF) {
            Some((name, _)) => format!("<w:highlight w:val=\"{name}\"/>"),
            None => format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{:06X}\"/>", c & 0xFF_FFFF),
        },
    }
}
fn val<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    n.attribute((W, name))
}
fn num<T: std::str::FromStr>(
    n: roxmltree::Node<'_, '_>,
    name: &str,
    default: T,
) -> Result<T, Error> {
    match val(n, name) {
        Some(x) => x.parse().map_err(|_| bad("invalid Word number")),
        None => Ok(default),
    }
}
fn allowed(n: roxmltree::Node<'_, '_>, names: &[&str]) -> Result<(), Error> {
    for c in n.children().filter(|x| x.is_element()) {
        if c.tag_name().namespace() != Some(W) || !names.contains(&c.tag_name().name()) {
            return Err(Error::Unsupported(format!(
                "DOCX element {}",
                c.tag_name().name()
            )));
        }
    }
    Ok(())
}
// A package producer can attach custom XML or binary data outside Word's model.
// These auxiliary parts travel in docx_parts together with their original OPC registry.
fn auxiliary_part(name: &str) -> bool {
    let first = name.split('/').next().unwrap_or_default();
    !["word", "_rels", "_xmlsignatures", "[content_types].xml"]
        .iter()
        .any(|reserved| first.eq_ignore_ascii_case(reserved))
}

fn safe_part_name(name: &str) -> bool {
    !name.contains("..")
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && !name.split('/').any(|p| p.is_empty() || p == ".")
        && !["%2e", "%2f", "%5c", "%00"]
            .iter()
            .any(|v| name.to_ascii_lowercase().contains(v))
        && (auxiliary_part(name)
            || [
                "[Content_Types].xml",
                "_rels/.rels",
                "word/document.xml",
                "word/styles.xml",
                "word/stylesWithEffects.xml",
                "word/numbering.xml",
                "word/settings.xml",
                "word/fontTable.xml",
                "word/webSettings.xml",
                "word/_rels/document.xml.rels",
            ]
            .contains(&name)
            || name.starts_with("docProps/")
            || name.starts_with("word/theme/")
            || name.starts_with("word/media/")
            || ((name.starts_with("word/footnotes") || name.starts_with("word/endnotes"))
                && name.ends_with(".xml")
                && !name[5..].contains('/'))
            || ((name.starts_with("word/comments") && name.ends_with(".xml"))
                && !name[5..].contains('/'))
            || ((name.starts_with("word/header") || name.starts_with("word/footer"))
                && name.ends_with(".xml")
                && !name[5..].contains('/'))
            // Relationships of headers, footers and notes (their pictures).
            || name.strip_prefix("word/_rels/").is_some_and(|rest| {
                ["header", "footer", "footnotes", "endnotes"].iter().any(|p| rest.starts_with(p))
                    && rest.ends_with(".xml.rels")
                    && !rest.contains('/')
            }))
}
pub(super) fn decode(bytes: &[u8]) -> Result<State, Error> {
    let mut z = ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    if z.len() > 128 {
        return Err(Error::Limit);
    }
    let mut parts = std::collections::BTreeMap::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(bad)?;
        let name = f.name().to_owned();
        if f.is_dir() {
            continue;
        }
        if !safe_part_name(&name) {
            return Err(Error::Unsupported(format!("DOCX package part {name}")));
        }
        if parts.contains_key(&name) {
            return Err(Error::Limit);
        }
        let remaining = (MAX_BYTES as u64).saturating_sub(total);
        let mut content = Vec::new();
        f.take(remaining.saturating_add(1))
            .read_to_end(&mut content)
            .map_err(bad)?;
        total = total.checked_add(content.len() as u64).ok_or(Error::Limit)?;
        if total > MAX_BYTES as u64 {
            return Err(Error::Limit);
        }
        parts.insert(name, content);
    }
    let xml = String::from_utf8(
        parts
            .remove("word/document.xml")
            .ok_or_else(|| bad("missing document"))?,
    )
    .map_err(bad)?;
    if let Some(rels) = parts.get("word/_rels/document.xml.rels") {
        let text = std::str::from_utf8(rels).map_err(bad)?;
        let d = roxmltree::Document::parse(text).map_err(bad)?;
        for r in d
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
        {
            let t = r.attribute("Type").unwrap_or("");
            if r.attribute("TargetMode").unwrap_or("Internal") == "Internal" {
                if let Some(part) = r
                    .attribute("Target")
                    .and_then(|path| path.strip_prefix("../").or_else(|| path.strip_prefix('/')))
                {
                    if auxiliary_part(part) && parts.contains_key(part) {
                        continue;
                    }
                }
            }
            if ![
                "/styles",
                "/settings",
                "/fontTable",
                "/webSettings",
                "/theme",
                "/numbering",
                "/hyperlink",
                "/image",
                "/header",
                "/footer",
                "/comments",
                // Word 2013 comment states (done), read and written by `comments.rs`.
                "/commentsExtended",
                "/footnotes",
                "/endnotes",
                "/stylesWithEffects",
            ]
            .iter()
            .any(|suffix| t.ends_with(suffix))
                || (r.attribute("TargetMode").is_some()
                    && !(t.ends_with("/hyperlink")
                        && r.attribute("TargetMode") == Some("External")))
            {
                return Err(Error::Unsupported(format!("DOCX relationship {t}")));
            }
        }
    }
    let (xml, toc_scan) = toc::normalize(&xml)?;
    let (xml, link_scan) = links::normalize(&xml, &parts)?;
    let doc = roxmltree::Document::parse(&xml).map_err(bad)?;
    for n in doc.descendants().filter(|n| n.is_element()) {
        if n.has_tag_name((W, "drawing")) || n.ancestors().any(|a| a.has_tag_name((W, "drawing"))) {
            continue;
        }
        // Anchored drawings in mc:AlternateContent are read with their paragraph (`layout::anchored`); any other
        // use of it is refused there.
        const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
        if n.tag_name().namespace() == Some(MC) || n.ancestors().any(|a| a.tag_name().namespace() == Some(MC)) {
            continue;
        }
        let accepted: &[&str] = match n.tag_name().name() {
            "document" | "body" | "p" | "pPr" | "r" | "rPr" | "sectPr" | "tbl" | "tr" | "tc"
            | "numPr" | "tabs" | "tcPr" | "tcBorders" | "tblGrid" => &[],
            "headerReference" | "footerReference" => &["type", "id"],
            "gridCol" => &["w"],
            "vMerge" => &["val"],
            "fldSimple" => &["instr"],
            "commentRangeStart" | "commentRangeEnd" | "commentReference" | "footnoteReference"
            | "endnoteReference" => &["id"],
            "fldChar" => &["fldCharType", "dirty", "fldLock"],
            "instrText" => &["space"],
            "jc" | "sz" | "szCs" | "b" | "bCs" | "i" | "iCs" | "u" | "strike" | "pStyle" | "rStyle" | "ilvl" | "numId"
            | "keepNext" | "keepLines" | "pageBreakBefore" | "outlineLvl" | "gridSpan" | "titlePg" | "tblHeader" => &["val"],
            "trPr" => &[],
            "tab" => &["val", "pos"],
            "shd" => &["val", "color", "fill"],
            "highlight" | "vertAlign" => &["val"],
            "top" | "left" | "bottom" | "right" => &["val", "sz", "space", "color"],
            "color" => &["val", "themeColor", "themeTint", "themeShade"],
            "ind" => &["left", "right", "firstLine", "hanging"],
            "spacing" => &["before", "after", "line", "lineRule"],
            "rFonts" => &["ascii", "hAnsi", "eastAsia", "cs", "asciiTheme", "hAnsiTheme"],
            "pgSz" => &["w", "h", "orient"],
            "type" => &["val"],
            "pgNumType" => &["start", "fmt", "chapStyle"],
            "pgMar" => &["left", "right", "top", "bottom", "header", "footer", "gutter"],
            "cols" => &["num", "space", "equalWidth", "sep"],
            "col" => &["w", "space"],
            "docGrid" => &["type", "linePitch"],
            "t" | "delText" => &["space"],
            "ins" | "del" => &["id", "author", "date"],
            _ => {
                return Err(Error::Unsupported(format!(
                    "DOCX element {}",
                    n.tag_name().name()
                )))
            }
        };
        for a in n.attributes() {
            let word_revision = a.namespace() == Some(W)
                && matches!(
                    a.name(),
                    "rsidR" | "rsidRDefault" | "rsidP" | "rsidRPr" | "rsidSect" | "rsidDel"
                );
            let compat = a.namespace()
                == Some("http://schemas.openxmlformats.org/markup-compatibility/2006")
                && a.name() == "Ignorable"
                && n.has_tag_name((W, "document"));
            let tracking = a.namespace()
                == Some("http://schemas.microsoft.com/office/word/2010/wordml")
                && matches!(a.name(), "paraId" | "textId");
            if word_revision || compat || tracking {
                continue;
            }
            let expected_ns =
                if matches!(n.tag_name().name(), "headerReference" | "footerReference")
                    && a.name() == "id"
                {
                    Some("http://schemas.openxmlformats.org/officeDocument/2006/relationships")
                } else if matches!(n.tag_name().name(), "t" | "delText" | "instrText") && a.name() == "space" {
                    Some("http://www.w3.org/XML/1998/namespace")
                } else {
                    Some(W)
                };
            if a.namespace() != expected_ns || !accepted.contains(&a.name()) {
                return Err(Error::Unsupported(format!("DOCX attribute {}", a.name())));
            }
        }
        if matches!(n.tag_name().name(), "szCs" | "bCs" | "iCs") {
            let base = match n.tag_name().name() { "bCs" => "b", "iCs" => "i", _ => "sz" };
            let sibling = n.parent().and_then(|p| p.children().find(|s| s.has_tag_name((W, base))));
            let on = |e| !matches!(val(e, "val"), Some("0" | "false" | "off"));
            if !sibling.is_some_and(|s| if base == "sz" { val(n, "val") == val(s, "val") } else { on(n) == on(s) }) {
                return Err(Error::Unsupported("distinct complex-script formatting".into()));
            }
        }
        if n.has_tag_name((W, "pgMar")) && num(n, "gutter", 0u32)? != 0 {
            return Err(Error::Unsupported("DOCX binding gutter".into()));
        }
        if n.has_tag_name((W, "rFonts")) && (val(n, "ascii") != val(n, "hAnsi") ||
            ["eastAsia", "cs"].iter().filter_map(|attr| val(n, attr)).any(|v| Some(v) != val(n, "ascii"))) {
            return Err(Error::Unsupported("different script fonts".into()));
        }
        if n.has_tag_name((W, "u"))
            && !matches!(val(n, "val"), None | Some("single" | "none" | "0"))
        {
            return Err(Error::Unsupported("underline type".into()));
        }
    }
    let numbering = numbering::Numbering::read(&parts)?;
    let styles = styles::Styles::new(&parts, &numbering)?;
    let root = doc.root_element();
    if root.tag_name().namespace() != Some(W) || root.tag_name().name() != "document" {
        return Err(bad("not WordprocessingML"));
    }
    allowed(root, &["body"])?;
    let body = root
        .children()
        .find(|n| n.is_element())
        .ok_or_else(|| bad("missing body"))?;
    allowed(body, &["p", "tbl", "sectPr"])?;
    READ_REVISIONS.with(|r| r.borrow_mut().clear());
    nested::start_reading();
    let mut s = State {
        docx_parts: parts,
        ..State::default()
    };
    s.blocks.clear();
    let mut markers: Vec<(u64, usize, FieldKind)> = Vec::new();
    let mut comment_marks: Vec<(u64, usize, u64, u8)> = Vec::new();
    let mut note_marks: Vec<(u64, usize, u64, bool)> = Vec::new();
    let mut body_ids = std::collections::BTreeMap::new();
    let mut paragraph_positions = std::collections::BTreeMap::new();
    let mut section_ends: Vec<(roxmltree::Node<'_, '_>, usize)> = Vec::new();
    for (body_index, node) in body.children().filter(|n| n.is_element()).enumerate() {
        if node.has_tag_name((W, "p")) {
            body_ids.insert(body_index, s.next_id);
        }
        match node.tag_name().name() {
            "p" if !layout::anchored(node).is_empty() => {
                // Pictures and shapes placed at a position: the pictures become image blocks before the
                // paragraph, the shapes are anchored to it.
                let pid = s.next_id;
                s.next_id += 1;
                let mut shapes = Vec::new();
                for anchor in layout::anchored(node) {
                    let id = s.next_id;
                    s.next_id += 1;
                    if layout::is_picture(anchor) {
                        let image = images::read_container(anchor, id, &s.docx_parts)?;
                        s.layout.floats.insert(id, layout::position(anchor)?);
                        let crop = layout::crop(anchor);
                        if !crop.is_empty() {
                            s.layout.crops.insert(id, crop);
                        }
                        s.blocks.push(Block::Image(image));
                    } else {
                        let next_id = &mut s.next_id;
                        let shape = layout::shape(anchor, id, pid, |content| {
                            allowed(content, &["p"])?;
                            // Pictures and shapes in the text box are read with the other nested drawings.
                            let _part = nested::Part::new("word/_rels/document.xml.rels");
                            let mut paragraphs = Vec::new();
                            for p in content.children().filter(|n| n.is_element()) {
                                let text_id = *next_id;
                                *next_id += 1;
                                let (mut comments, mut notes) = (Vec::new(), Vec::new());
                                paragraphs.push(read_paragraph(p, text_id, &styles, &numbering, &mut markers, &mut comments, &mut notes)?);
                                if !comments.is_empty() || !notes.is_empty() {
                                    return Err(Error::Unsupported("DOCX comments or notes in a text box".into()));
                                }
                            }
                            Ok(paragraphs)
                        })?;
                        shapes.push(shape);
                    }
                }
                if layout::has_content(node) || !shapes.is_empty() {
                    paragraph_positions.insert(node.range().start, pid);
                    ANCHORS_READ.with(|a| a.set(true));
                    let paragraph = read_paragraph(
                        node,
                        pid,
                        &styles,
                        &numbering,
                        &mut markers,
                        &mut comment_marks,
                        &mut note_marks,
                    );
                    ANCHORS_READ.with(|a| a.set(false));
                    s.blocks.push(Block::Paragraph(paragraph?));
                }
                s.layout.shapes.extend(shapes);
            }
            "p" if node.descendants().any(|n| n.has_tag_name((W, "drawing"))) => {
                let id = s.next_id;
                s.next_id += 1;
                s.blocks
                    .push(Block::Image(images::read(node, id, &s.docx_parts)?));
            }
            "p" => {
                paragraph_positions.insert(node.range().start, s.next_id);
                let id = s.next_id;
                s.next_id += 1;
                s.blocks.push(Block::Paragraph(read_paragraph(
                    node,
                    id,
                    &styles,
                    &numbering,
                    &mut markers,
                    &mut comment_marks,
                    &mut note_marks,
                )?));
            }
            "tbl" => {
                allowed(node, &["tr", "tblGrid"])?;
                let mut widths = Vec::new();
                if let Some(grid) = node.children().find(|n| n.has_tag_name((W, "tblGrid"))) {
                    allowed(grid, &["gridCol"])?;
                    for column in grid.children().filter(|n| n.is_element()) {
                        let width = num(column, "w", 0u32)?;
                        if width == 0 || width > 2_000_000 {
                            return Err(bad("invalid table column width"));
                        }
                        widths.push(width);
                    }
                }
                let id = s.next_id;
                s.next_id += 1;
                let mut rows = Vec::new();
                let mut vertical = Vec::new();
                let mut border_rows = Vec::new();
                let mut header_rows = 0u16;
                for row in node.children().filter(|n| n.has_tag_name((W, "tr"))) {
                    allowed(row, &["tc", "trPr"])?;
                    if let Some(properties) = row.children().find(|n| n.has_tag_name((W, "trPr"))) {
                        allowed(properties, &["tblHeader"])?;
                        let repeated = properties
                            .children()
                            .find(|n| n.has_tag_name((W, "tblHeader")))
                            .is_some_and(|n| !matches!(val(n, "val"), Some("0" | "false" | "off")));
                        if repeated && usize::from(header_rows) == rows.len() {
                            header_rows += 1;
                        }
                    }
                    let mut cells = Vec::new();
                    let mut vertical_row = Vec::new();
                    let mut border_row = Vec::new();
                    for cell in row.children().filter(|n| n.has_tag_name((W, "tc"))) {
                        allowed(cell, &["p", "tcPr"])?;
                        let properties = cell.children().find(|n| n.has_tag_name((W, "tcPr")));
                        if let Some(p) = properties {
                            allowed(p, &["gridSpan", "shd", "tcBorders", "vMerge"])?;
                        }
                        let span = properties
                            .and_then(|p| p.children().find(|n| n.has_tag_name((W, "gridSpan"))))
                            .map(|n| num(n, "val", 1u16))
                            .transpose()?
                            .unwrap_or(1);
                        let vertical_flag = if let Some(v) = properties
                            .and_then(|p| p.children().find(|n| n.has_tag_name((W, "vMerge"))))
                        {
                            match val(v, "val") {
                                Some("restart") => 1,
                                None | Some("continue") => 2,
                                _ => {
                                    return Err(Error::Unsupported(
                                        "DOCX vertical merge marker".into(),
                                    ))
                                }
                            }
                        } else {
                            0
                        };
                        let mut edge_values: [Option<Border>; 4] = Default::default();
                        if let Some(borders) = properties
                            .and_then(|p| p.children().find(|n| n.has_tag_name((W, "tcBorders"))))
                        {
                            allowed(borders, &["top", "left", "bottom", "right"])?;
                            for (index, name) in
                                ["top", "left", "bottom", "right"].into_iter().enumerate()
                            {
                                let Some(edge) =
                                    borders.children().find(|n| n.has_tag_name((W, name)))
                                else {
                                    continue;
                                };
                                if val(edge, "val") != Some("single")
                                    || val(edge, "space").is_some_and(|v| v != "0")
                                {
                                    return Err(Error::Unsupported(
                                        "DOCX cell border style".into(),
                                    ));
                                }
                                let eighths = num(edge, "sz", 0u16)?;
                                if eighths == 0 || eighths % 2 != 0 {
                                    return Err(Error::Unsupported(
                                        "DOCX fractional cell border".into(),
                                    ));
                                }
                                let width_twips = u16::try_from(u32::from(eighths) * 5 / 2)
                                    .map_err(|_| Error::Limit)?;
                                let raw =
                                    val(edge, "color").ok_or_else(|| bad("cell border color"))?;
                                if raw.len() != 6 {
                                    return Err(Error::Unsupported(
                                        "DOCX cell border color".into(),
                                    ));
                                }
                                edge_values[index] = Some(Border {
                                    width_twips,
                                    color: u32::from_str_radix(raw, 16).map_err(bad)?,
                                });
                            }
                        }
                        let fill = if let Some(shading) = properties
                            .and_then(|p| p.children().find(|n| n.has_tag_name((W, "shd"))))
                        {
                            if val(shading, "val").is_some_and(|v| v != "clear")
                                || val(shading, "color").is_some_and(|v| v != "auto")
                            {
                                return Err(Error::Unsupported(
                                    "DOCX patterned table shading".into(),
                                ));
                            }
                            match val(shading, "fill") {
                                None | Some("auto") => None,
                                Some(v) if v.len() == 6 => {
                                    Some(u32::from_str_radix(v, 16).map_err(bad)?)
                                }
                                _ => return Err(bad("invalid cell background")),
                            }
                        } else {
                            None
                        };
                        if span == 0 || span > 256 {
                            return Err(bad("invalid table cell span"));
                        }
                        let mut paragraphs = Vec::new();
                        let _part = nested::Part::new("word/_rels/document.xml.rels");
                        for p in cell.children().filter(|n| n.has_tag_name((W, "p"))) {
                            paragraph_positions.insert(p.range().start, s.next_id);
                            let pid = s.next_id;
                            s.next_id += 1;
                            paragraphs.push(read_paragraph(
                                p,
                                pid,
                                &styles,
                                &numbering,
                                &mut markers,
                                &mut comment_marks,
                                &mut note_marks,
                            )?);
                        }
                        if paragraphs.is_empty() {
                            return Err(bad("empty table cell"));
                        }
                        cells.push(Cell {
                            paragraphs,
                            row_span: 1,
                            col_span: span,
                            border: None,
                            fill,
                        });
                        for i in 0..span as usize {
                            border_row.push([
                                edge_values[0].clone(),
                                if i == 0 { edge_values[1].clone() } else { None },
                                edge_values[2].clone(),
                                if i + 1 == span as usize {
                                    edge_values[3].clone()
                                } else {
                                    None
                                },
                            ]);
                        }
                        vertical_row.extend(std::iter::repeat_n(vertical_flag, span as usize));
                        for _ in 1..span {
                            let pid = s.next_id;
                            s.next_id = s.next_id.checked_add(1).ok_or(Error::Limit)?;
                            cells.push(Cell {
                                paragraphs: vec![Paragraph {
                                    id: pid,
                                    style: ParagraphStyle::default(),
                                    runs: vec![Run {
                                        text: String::new(),
                                        style: TextStyle::default(),
                                        link: None,
                                    }],
                                }],
                                row_span: 1,
                                col_span: 1,
                                border: None,
                                fill: None,
                            });
                        }
                    }
                    rows.push(cells);
                    vertical.push(vertical_row);
                    border_rows.push(border_row);
                }
                if !widths.is_empty() && rows.iter().any(|row| row.len() != widths.len()) {
                    return Err(Error::Unsupported(
                        "DOCX table grid does not match cells".into(),
                    ));
                }
                let mut table = Table {
                    id,
                    rows,
                    column_widths_twips: widths,
                };
                super::table_edit::resolve_vertical(&mut table, &vertical)?;
                super::table_edit::apply_perimeter_borders(&mut table, &border_rows)?;
                if header_rows > 0 {
                    s.layout.header_rows.insert(id, header_rows);
                }
                s.blocks.push(Block::Table(table));
            }
            "sectPr" => {}
            _ => unreachable!(),
        }
        // A paragraph whose properties hold a w:sectPr ends a section.
        if let Some(properties) = node
            .children()
            .find(|n| n.has_tag_name((W, "pPr")))
            .and_then(|p| p.children().find(|n| n.has_tag_name((W, "sectPr"))))
        {
            section_ends.push((properties, s.blocks.len()));
        }
    }
    if s.blocks.is_empty() {
        return Err(bad("empty body"));
    }
    let mut finals = body.children().filter(|n| n.has_tag_name((W, "sectPr")));
    if let Some(last) = finals.next() {
        if finals.next().is_some() {
            return Err(Error::Unsupported("DOCX section break".into()));
        }
        section_ends.push((last, s.blocks.len()));
    }
    sections::read_all(&mut s, &section_ends, &styles, &numbering, &mut markers)?;
    s.layout.even_and_odd_headers = layout::even_and_odd_headers(&s.docx_parts)?;
    let mut note_data = notes::read(&s.docx_parts, &styles, &numbering, &mut s.next_id)?;
    for (paragraph, offset, external, endnote) in note_marks {
        let paragraphs = note_data
            .remove(&(endnote, external))
            .ok_or_else(|| bad("missing DOCX note"))?;
        let id = s.next_id;
        s.next_id = s.next_id.checked_add(1).ok_or(Error::Limit)?;
        s.footnotes.push(Footnote {
            id,
            at: Position { paragraph, offset },
            paragraphs,
            endnote,
            citation: None,
        });
    }
    if !note_data.is_empty() {
        return Err(Error::Unsupported("unanchored DOCX notes".into()));
    }
    nested::finish(&mut s, &styles, &numbering, &mut markers)?;
    let mut data = comments::read(&s.docx_parts)?;
    let mut grouped: std::collections::BTreeMap<
        u64,
        (Option<Position>, Option<Position>, Option<Position>),
    > = std::collections::BTreeMap::new();
    for (paragraph, offset, external, kind) in comment_marks {
        let entry = grouped.entry(external).or_default();
        let slot = match kind {
            0 => &mut entry.0,
            1 => &mut entry.1,
            _ => &mut entry.2,
        };
        if slot.replace(Position { paragraph, offset }).is_some() {
            return Err(bad("duplicate DOCX comment marker"));
        }
    }
    for (external, (start, end, reference)) in grouped {
        let item = data
            .remove(&external)
            .ok_or_else(|| bad("comment marker without comment"))?;
        let (start, end) = match (start, end, reference) {
            (Some(start), Some(end), _) => (start, end),
            (None, None, Some(at)) => (at.clone(), at),
            _ => return Err(bad("incomplete DOCX comment range")),
        };
        let id = s.next_id;
        s.next_id = s.next_id.checked_add(1).ok_or(Error::Limit)?;
        s.comments.push(Annotation {
            id,
            start,
            end,
            author: item.author,
            text: item.text,
            resolved: item.resolved,
            date: item.date,
            initials: item.initials,
        });
    }
    if !data.is_empty() {
        return Err(Error::Unsupported("unanchored DOCX comments".into()));
    }
    for (paragraph, offset, kind) in markers {
        let id = s.next_id;
        s.next_id += 1;
        s.fields.push(Field {
            id,
            at: Position { paragraph, offset },
            kind,
        });
    }
    for (position, start, end, target) in link_scan.links {
        let id = *paragraph_positions
            .get(&position)
            .ok_or_else(|| bad("DOCX link paragraph"))?;
        let p = paragraph_mut(&mut s, id).ok_or_else(|| bad("DOCX link paragraph"))?;
        super::links::apply_link(p, start..end, Some(target))?;
    }
    for (name, start_para, start, end_para, end) in link_scan.bookmarks {
        let start = Position {
            paragraph: *paragraph_positions
                .get(&start_para)
                .ok_or_else(|| bad("DOCX bookmark start"))?,
            offset: start,
        };
        let end = Position {
            paragraph: *paragraph_positions
                .get(&end_para)
                .ok_or_else(|| bad("DOCX bookmark end"))?,
            offset: end,
        };
        let id = s.next_id;
        s.next_id = s.next_id.checked_add(1).ok_or(Error::Limit)?;
        s.bookmarks.push(Bookmark {
            id,
            name,
            start,
            end,
        });
    }
    if let Some(scan) = toc_scan {
        for ((table, cached), (min_level, max_level)) in
            scan.tables.into_iter().zip(scan.cached).zip(scan.levels)
        {
            let id = s.next_id;
            s.next_id = s.next_id.checked_add(1).ok_or(Error::Limit)?;
            let mut entries = Vec::new();
            for (index, name) in table {
                let paragraph = *body_ids
                    .get(&index)
                    .ok_or_else(|| bad("Word TOC paragraph"))?;
                let heading_index = scan
                    .bookmarks
                    .get(&name)
                    .ok_or_else(|| bad("Word TOC heading"))?;
                let heading = *body_ids
                    .get(heading_index)
                    .ok_or_else(|| bad("Word TOC heading paragraph"))?;
                let p = paragraph_mut(&mut s, paragraph).ok_or_else(|| bad("Word TOC entry"))?;
                for run in &mut p.runs {
                    run.link = Some(format!("#DOC42_H{heading}"));
                }
                entries.push(TocEntry { paragraph, heading });
            }
            s.tables_of_contents.push(TableOfContents {
                id,
                entries,
                min_level,
                max_level,
                docx_cached: cached,
                odt_cached: None,
            });
        }
    }
    numbering.fill_list_styles(&mut s);
    read_revisions(&mut s)?;
    extras::settle_page_fields(&mut s);
    Ok(s)
}
/// Turn collected w:ins / w:del marks into merged revision ranges.
fn read_revisions(s: &mut State) -> Result<(), Error> {
    let marks = READ_REVISIONS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    s.track_changes = s
        .docx_parts
        .get("word/settings.xml")
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|xml| roxmltree::Document::parse(xml).ok())
        .is_some_and(|doc| {
            doc.root_element()
                .children()
                .find(|n| n.has_tag_name((W, "trackRevisions")))
                .is_some_and(|n| !matches!(val(n, "val"), Some("0" | "false" | "off")))
        });
    if marks.is_empty() {
        return Ok(());
    }
    // Document order of body paragraphs: (paragraph, top-level block index, length).
    let mut order = Vec::new();
    for (index, block) in s.blocks.iter().enumerate() {
        match block {
            Block::Paragraph(p) => order.push((p.id, Some(index), p.runs.iter().map(|r| r.text.len()).sum::<usize>())),
            Block::Table(t) => {
                for p in t.rows.iter().flatten().flat_map(|c| &c.paragraphs) {
                    order.push((p.id, None, p.runs.iter().map(|r| r.text.len()).sum()));
                }
            }
            _ => {}
        }
    }
    let rank = |id: u64| order.iter().position(|(p, ..)| *p == id);
    let mut ranges: Vec<(usize, Revision)> = Vec::new();
    for (paragraph, range, insertion, author, date) in marks {
        let index = rank(paragraph)
            .ok_or_else(|| Error::Unsupported("DOCX tracked changes in headers or notes".into()))?;
        let (start, end) = match range {
            Some((a, b)) => (Position { paragraph, offset: a }, Position { paragraph, offset: b }),
            None => {
                // A paragraph-mark change covers the break before the next body paragraph.
                let (_, Some(block), length) = order[index] else { continue };
                let Some(Block::Paragraph(next)) = s.blocks.get(block + 1) else { continue };
                (Position { paragraph, offset: length }, Position { paragraph: next.id, offset: 0 })
            }
        };
        ranges.push((index, Revision { id: 0, start, end, author, insertion, date }));
    }
    ranges.sort_by_key(|(index, r)| (*index, r.start.offset));
    let mut merged: Vec<Revision> = Vec::new();
    for (_, revision) in ranges {
        if let Some(last) = merged.last_mut() {
            if last.insertion == revision.insertion
                && last.author == revision.author
                && last.date == revision.date
                && last.end == revision.start
            {
                last.end = revision.end;
                continue;
            }
        }
        merged.push(revision);
    }
    for mut revision in merged {
        revision.id = s.next_id;
        s.next_id = s.next_id.checked_add(1).ok_or(Error::Limit)?;
        s.revisions.push(revision);
    }
    Ok(())
}

fn page_field(instruction: &str) -> Result<FieldKind, Error> {
    if let Some(kind) = layout::field(instruction) {
        return Ok(kind);
    }
    if !matches!(instruction.split_whitespace().next().unwrap_or("").to_ascii_uppercase().as_str(), "PAGE" | "NUMPAGES") {
        return Err(Error::Unsupported("DOCX field instruction".into()));
    }
    // A number format switch (`\* roman`, `\* ALPHABETIC`, `\* Arabic`) stays with the field: the instruction is
    // kept until the document is read, then the field becomes a page field with its format
    // (`extras::settle_page_fields`).
    let (count, format) =
        extras::page_field_instruction(instruction).ok_or_else(|| Error::Unsupported("DOCX field switches".into()))?;
    Ok(match format {
        Some(format) => FieldKind::Custom(extras::page_instruction(count, Some(format))),
        None if count => FieldKind::PageCount,
        None => FieldKind::PageNumber,
    })
}
fn read_paragraph(
    p: roxmltree::Node<'_, '_>,
    id: u64,
    styles: &styles::Styles,
    numbering: &numbering::Numbering,
    markers: &mut Vec<(u64, usize, FieldKind)>,
    comment_marks: &mut Vec<(u64, usize, u64, u8)>,
    note_marks: &mut Vec<(u64, usize, u64, bool)>,
) -> Result<Paragraph, Error> {
    allowed(
        p,
        &[
            "pPr",
            "r",
            "fldSimple",
            "commentRangeStart",
            "commentRangeEnd",
            "ins",
            "del",
        ],
    )?;
    let props = p.children().find(|n| n.has_tag_name((W, "pPr")));
    let revision_of = |n: roxmltree::Node<'_, '_>| {
        (
            n.has_tag_name((W, "ins")),
            val(n, "author").unwrap_or("").to_owned(),
            val(n, "date").map(str::to_owned),
        )
    };
    if let Some(mark) = props.and_then(|n| n.children().find(|c| c.has_tag_name((W, "rPr")))) {
        allowed(mark, &["ins", "del"])?;
        for change in mark.children().filter(|c| c.is_element()) {
            allowed(change, &[])?;
            let (insertion, author, date) = revision_of(change);
            READ_REVISIONS.with(|r| r.borrow_mut().push((id, None, insertion, author, date)));
        }
    }
    if let Some(n) = props {
        allowed(
            n,
            &[
                "pStyle",
                "jc",
                "ind",
                "spacing",
                "numPr",
                "keepNext",
                "keepLines",
                "pageBreakBefore",
                "outlineLvl",
                "tabs",
                "rPr",
                "sectPr",
            ],
        )?;
    }
    let (base, mut style) = styles.paragraph(props, numbering)?;
    if let Some(numpr) = props.and_then(|n| n.children().find(|c| c.has_tag_name((W, "numPr")))) {
        allowed(numpr, &["ilvl", "numId"])?;
        let level = numpr
            .children()
            .find(|c| c.has_tag_name((W, "ilvl")))
            .map(|c| num(c, "val", 0u8))
            .transpose()?
            .unwrap_or(0);
        if let Some(id) = numpr
            .children()
            .find(|c| c.has_tag_name((W, "numId")))
            .map(|c| num(c, "val", 0u64))
            .transpose()?
        {
            if id != 0 {
                style.list = Some(numbering.marker(id, level)?);
            }
        }
    }
    let mut runs = Vec::new();
    // Word commonly stores fields as begin/instruction/separate/result/end runs.
    // Keep the field itself, not its cached result, as the authoritative content.
    let mut field: Option<(String, bool)> = None;
    let mut items = Vec::new();
    for n in p
        .children()
        .filter(|n| n.is_element() && !n.has_tag_name((W, "pPr")))
    {
        if n.has_tag_name((W, "ins")) || n.has_tag_name((W, "del")) {
            allowed(n, &["r"])?;
            let change = revision_of(n);
            for r in n.children().filter(|c| c.is_element()) {
                items.push((r, Some(change.clone())));
            }
        } else {
            items.push((n, None));
        }
    }
    for (r, change) in items {
        if r.has_tag_name((W, "r")) && layout::anchored_run(r) {
            if ANCHORS_READ.with(|a| a.get()) && change.is_none() {
                continue;
            }
            // In a table cell, header, footer or note: read once the document's ids are given out.
            if change.is_none() && nested::capture(r, id) {
                continue;
            }
            return Err(Error::Unsupported("DOCX floating drawing outside the body text".into()));
        }
        let change_start: usize = runs.iter().map(|r: &Run| r.text.len()).sum();
        if r.has_tag_name((W, "commentRangeStart")) || r.has_tag_name((W, "commentRangeEnd")) {
            allowed(r, &[])?;
            let external = val(r, "id")
                .ok_or_else(|| bad("comment id"))?
                .parse::<u64>()
                .map_err(bad)?;
            let offset = runs.iter().map(|r: &Run| r.text.len()).sum();
            comment_marks.push((
                id,
                offset,
                external,
                if r.has_tag_name((W, "commentRangeStart")) {
                    0
                } else {
                    1
                },
            ));
            continue;
        }
        if r.has_tag_name((W, "fldSimple")) {
            if field.is_some() {
                return Err(Error::Unsupported("nested DOCX field".into()));
            }
            allowed(r, &["r"])?;
            for cached in r.children().filter(|n| n.is_element()) {
                allowed(cached, &["rPr", "t"])?;
                if let Some(properties) = cached.children().find(|n| n.has_tag_name((W, "rPr"))) {
                    allowed(
                        properties,
                        &["rStyle", "rFonts", "sz", "szCs", "b", "bCs", "i", "iCs", "u", "strike", "color", "highlight", "shd", "vertAlign"],
                    )?;
                }
            }
            let kind = page_field(val(r, "instr").unwrap_or(""))?;
            let offset = runs.iter().map(|r: &Run| r.text.len()).sum();
            markers.push((id, offset, kind));
            continue;
        }
        allowed(
            r,
            &[
                "rPr",
                "t",
                "delText",
                "tab",
                "fldChar",
                "instrText",
                "commentReference",
                "footnoteReference",
                "endnoteReference",
                "footnoteRef",
                "endnoteRef",
            ],
        )?;
        let rp = r.children().find(|n| n.has_tag_name((W, "rPr")));
        if let Some(n) = rp {
            allowed(
                n,
                &["rStyle", "rFonts", "sz", "szCs", "b", "bCs", "i", "iCs", "u", "strike", "color", "highlight", "shd", "vertAlign"],
            )?;
        }
        let reference_only = r
            .children()
            .filter(|n| n.is_element() && !n.has_tag_name((W, "rPr")))
            .all(|n| {
                [
                    "commentReference",
                    "footnoteReference",
                    "endnoteReference",
                    "footnoteRef",
                    "endnoteRef",
                ]
                .iter()
                .any(|tag| n.has_tag_name((W, *tag)))
            });
        let run_style = if reference_only {
            base.clone()
        } else {
            styles.run(rp, &base)?
        };
        for child in r
            .children()
            .filter(|n| n.is_element() && !n.has_tag_name((W, "rPr")))
        {
            allowed(child, &[])?;
            if child.has_tag_name((W, "fldChar"))
                && val(child, "fldLock").is_some_and(|v| !matches!(v, "0" | "false" | "off"))
            {
                return Err(Error::Unsupported("locked DOCX field".into()));
            }
            match child.tag_name().name() {
                "fldChar" => match val(child, "fldCharType") {
                    Some("begin") if field.is_none() => field = Some((String::new(), false)),
                    Some("separate") => {
                        let (instruction, separated) = field
                            .as_mut()
                            .ok_or_else(|| bad("DOCX field separator without begin"))?;
                        if *separated {
                            return Err(bad("duplicate DOCX field separator"));
                        }
                        let kind = page_field(instruction)?;
                        let offset = runs.iter().map(|r: &Run| r.text.len()).sum();
                        markers.push((id, offset, kind));
                        *separated = true;
                    }
                    Some("end") if field.as_ref().is_some_and(|(_, separated)| *separated) => {
                        field = None;
                    }
                    _ => return Err(Error::Unsupported("nested or malformed DOCX field".into())),
                },
                "instrText" => match field.as_mut() {
                    Some((instruction, false)) => instruction.push_str(child.text().unwrap_or("")),
                    _ => return Err(bad("DOCX instruction outside field")),
                },
                "footnoteRef" | "endnoteRef" => {}
                "footnoteReference" | "endnoteReference" => {
                    if field.is_some() {
                        return Err(Error::Unsupported("note in DOCX field".into()));
                    }
                    let external = val(child, "id")
                        .ok_or_else(|| bad("note id"))?
                        .parse::<u64>()
                        .map_err(bad)?;
                    let offset = runs.iter().map(|r: &Run| r.text.len()).sum();
                    note_marks.push((
                        id,
                        offset,
                        external,
                        child.has_tag_name((W, "endnoteReference")),
                    ));
                }
                "commentReference" => {
                    if field.is_some() {
                        return Err(Error::Unsupported("comment in DOCX field".into()));
                    }
                    let external = val(child, "id")
                        .ok_or_else(|| bad("comment id"))?
                        .parse::<u64>()
                        .map_err(bad)?;
                    let offset = runs.iter().map(|r: &Run| r.text.len()).sum();
                    comment_marks.push((id, offset, external, 2));
                }
                "tab" => {
                    if field.is_none() {
                        runs.push(Run {
                            text: "\t".into(),
                            style: run_style.clone(),
                            link: None,
                        });
                    }
                }
                "t" | "delText" => {
                    if field.as_ref().is_some_and(|(_, separated)| !separated) {
                        return Err(bad("DOCX field result before separator"));
                    }
                    if field.is_none() {
                        runs.push(Run {
                            text: child.text().unwrap_or("").into(),
                            style: run_style.clone(),
                            link: None,
                        });
                    }
                }
                _ => unreachable!(),
            }
        }
        if let Some((insertion, author, date)) = change {
            let end: usize = runs.iter().map(|r: &Run| r.text.len()).sum();
            if end > change_start {
                READ_REVISIONS.with(|r| {
                    r.borrow_mut()
                        .push((id, Some((change_start, end)), insertion, author, date))
                });
            }
        }
    }
    if field.is_some() {
        return Err(bad("unclosed DOCX field"));
    }
    Ok(Paragraph { id, style, runs })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_column_section_keeps_page_settings_and_ancillary_parts_after_an_edit() {
        let bytes = include_bytes!("../../fixtures/python-docx-single-column.docx");
        let mut state = decode(bytes).unwrap();
        let page = state.sections[0].page.clone();
        assert_eq!((page.columns, page.column_gap), (1, 720));
        assert!(page.docx_explicit_columns);
        assert_eq!(page.docx_inactive_grid_pitch, Some(360));
        assert_eq!(state.docx_parts.len(), 16);
        let Block::Paragraph(para) = &mut state.blocks[0] else { panic!() };
        para.runs[0].text = "Revised draft".into();
        let saved = encode(&state).unwrap();
        let margins = |bytes: &[u8]| {
            let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
            let mut xml = String::new();
            archive.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let margins = doc.descendants().find(|n| n.has_tag_name((W, "pgMar"))).unwrap();
            margins.attributes().map(|a| ((a.namespace().unwrap().to_owned(), a.name().to_owned()), a.value().to_owned()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        assert_eq!(margins(bytes), margins(&saved));
        let result = decode(&saved).unwrap();
        assert_eq!(result.docx_parts, state.docx_parts);
        assert_eq!(result.sections[0].page, page);
        let Block::Paragraph(para) = &result.blocks[0] else { panic!() };
        assert_eq!(para.runs[0].text, "Revised draft");
    }

    #[test]
    fn accepts_equal_and_unequal_columns_but_rejects_active_grid_layouts() {
        let open = |section: &str| {
            let xml = format!(r#"<w:document xmlns:w="{W}"><w:body><w:p/><w:sectPr>{section}</w:sectPr></w:body></w:document>"#);
            let parts = [("word/document.xml".into(), xml.into_bytes())].into_iter().collect();
            decode(&package(&parts).unwrap())
        };
        let single = open(r#"<w:cols w:num="1" w:equalWidth="true" w:space="480"/>"#).unwrap();
        let reopened = decode(&encode(&single).unwrap()).unwrap();
        assert_eq!(reopened.sections[0].page.column_gap, 480);
        // Equal columns are read and written again (multi-section support; this case was refused).
        let two = open(r#"<w:cols w:num="2" w:space="360"/>"#).unwrap();
        assert_eq!((two.sections[0].page.columns, two.sections[0].page.column_gap), (2, 360));
        let reopened = decode(&encode(&two).unwrap()).unwrap();
        assert_eq!(reopened.sections[0].page, two.sections[0].page);
        // Four columns, unequal columns and the rule between columns were refused; they are kept now.
        let four = open(r#"<w:cols w:num="4" w:sep="1"/>"#).unwrap();
        let page = &four.sections[0].page;
        assert_eq!((page.columns, page.column_rule), (4, true));
        assert_eq!(decode(&encode(&four).unwrap()).unwrap().sections[0].page, *page);
        let unequal = open(r#"<w:cols w:equalWidth="0" w:space="720"><w:col w:w="2400" w:space="360"/><w:col w:w="3200"/></w:cols>"#).unwrap();
        let page = &unequal.sections[0].page;
        assert_eq!((page.columns, page.column_widths_twips.clone(), page.column_gaps_twips.clone()), (2, vec![2400, 3200], vec![360]));
        let xml = {
            use std::io::Read;
            let mut text = String::new();
            ZipArchive::new(Cursor::new(encode(&unequal).unwrap())).unwrap().by_name("word/document.xml").unwrap().read_to_string(&mut text).unwrap();
            text
        };
        assert!(xml.contains(r#"w:equalWidth="0"><w:col w:w="2400" w:space="360"/><w:col w:w="3200"/></w:cols>"#), "{xml}");
        assert_eq!(decode(&encode(&unequal).unwrap()).unwrap().sections[0].page, *page);
        for unsupported in [
            r#"<w:cols w:num="13"/>"#,
            r#"<w:cols w:equalWidth="false"/>"#,
            r#"<w:cols w:num="2"><w:col w:w="2400"/><w:col w:w="3200"/></w:cols>"#,
            r#"<w:docGrid w:type="lines" w:linePitch="360"/>"#,
            r#"<w:docGrid w:type="linesAndChars"/>"#,
        ] {
            assert!(matches!(open(unsupported), Err(Error::Unsupported(_))), "{unsupported}");
        }
        let mut multi = single;
        multi.sections[0].page.columns = 2;
        assert_eq!(decode(&encode(&multi).unwrap()).unwrap().sections[0].page.columns, 2);
        // Adapted: the HTML preview refused columns; it now flows the section through CSS columns. Saving HTML
        // still refuses them.
        let preview = String::from_utf8(html::body_preview(&multi).unwrap()).unwrap();
        assert!(preview.contains("column-count:2"), "{preview}");
        assert!(matches!(html::encode(&multi), Err(Error::Unsupported(_))));
    }

    #[test]
    fn external_word_toc_cache_survives_body_edit_and_update_invalidates_it() {
        let document = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:fldChar w:fldCharType="begin" w:dirty="1"/></w:r><w:r><w:instrText> TOC \o &quot;1-3&quot; \h \z \u </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:hyperlink w:anchor="_Toc42"><w:r><w:t>Heading</w:t></w:r><w:r><w:tab/></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGEREF _Toc42 \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p><w:r><w:t>Body</w:t></w:r></w:p><w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:bookmarkStart w:id="9" w:name="_Toc42"/><w:r><w:t>Heading</w:t></w:r><w:bookmarkEnd w:id="9"/></w:p><w:sectPr/></w:body></w:document>"#
        );
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), document.into_bytes());
        let mut doc = RichDocument::decode(&package(&parts).unwrap(), Format::Docx).unwrap();
        assert_eq!(doc.state().tables_of_contents[0].max_level, 2);
        assert!(doc.state().tables_of_contents[0].docx_cached.is_some());
        let projection = String::from_utf8(doc.rich_edit_projection().unwrap())
            .unwrap()
            .replacen("Body", "Body edited", 1);
        doc.apply_rich_edit_projection(projection.as_bytes(), (0, 0))
            .unwrap();
        let output = doc.encode(Format::Docx).unwrap();
        let reopened = RichDocument::decode(&output, Format::Docx).unwrap();
        let cached = &reopened.state().tables_of_contents[0]
            .docx_cached
            .as_ref()
            .unwrap()[0];
        assert!(cached.contains("PAGEREF _Toc42"));
        assert!(cached.contains(">7</w:t>"));
        let toc = doc.state().tables_of_contents[0].id;
        doc.update_toc(toc).unwrap();
        assert!(doc.state().tables_of_contents[0].docx_cached.is_none());
        let updated =
            RichDocument::decode(&doc.encode(Format::Docx).unwrap(), Format::Docx).unwrap();
        assert!(updated.state().tables_of_contents[0].docx_cached.is_none());
        assert_eq!(updated.state().tables_of_contents[0].max_level, 2);
    }
    #[test]
    fn external_word_links_and_unrelated_bookmarks_roundtrip() {
        let document = format!(
            r#"<w:document xmlns:w="{W}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body><w:p><w:bookmarkStart w:id="7" w:name="MyMark"/><w:r><w:t>Target</w:t></w:r><w:bookmarkEnd w:id="7"/></w:p><w:p><w:hyperlink r:id="rId4" w:history="1"><w:r><w:t>Visit</w:t></w:r></w:hyperlink><w:r><w:t> </w:t></w:r><w:hyperlink w:anchor="MyMark"><w:r><w:t>Jump</w:t></w:r></w:hyperlink></w:p><w:sectPr/></w:body></w:document>"#
        );
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/_rels/document.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/" TargetMode="External"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), document.into_bytes());
        let doc = RichDocument::decode(&package(&parts).unwrap(), Format::Docx).unwrap();
        assert_eq!(doc.state().bookmarks[0].name, "MyMark");
        let Block::Paragraph(p) = &doc.state().blocks[1] else {
            panic!()
        };
        assert!(p
            .runs
            .iter()
            .any(|r| r.link.as_deref() == Some("https://example.org/")));
        assert!(p.runs.iter().any(|r| r.link.as_deref() == Some("#MyMark")));
        let reopened =
            RichDocument::decode(&doc.encode(Format::Docx).unwrap(), Format::Docx).unwrap();
        assert_eq!(reopened.state().bookmarks[0].name, "MyMark");
        let Block::Paragraph(p) = &reopened.state().blocks[1] else {
            panic!()
        };
        assert!(p
            .runs
            .iter()
            .any(|r| r.link.as_deref() == Some("https://example.org/")));
    }
    #[test]
    fn external_word_footnote_and_separator_survive_resave() {
        let doc = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p><w:sectPr/></w:body></w:document>"#
        );
        let notes = format!(
            r#"<w:footnotes xmlns:w="{W}"><w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:spacing w:after="100"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>Source note</w:t></w:r></w:p></w:footnote></w:footnotes>"#
        );
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/_rels/document.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), doc.into_bytes());
        parts.insert("word/footnotes.xml".into(), notes.into_bytes());
        let doc = RichDocument::decode(&package(&parts).unwrap(), Format::Docx).unwrap();
        assert_eq!(doc.state().footnotes[0].at.offset, 5);
        assert_eq!(
            doc.state().footnotes[0].paragraphs[0].runs[0].text,
            "Source note"
        );
        let output = doc.encode(Format::Docx).unwrap();
        let reopened = RichDocument::decode(&output, Format::Docx).unwrap();
        assert_eq!(
            reopened.state().footnotes[0].paragraphs[0].runs[0].text,
            "Source note"
        );
        assert!(
            std::str::from_utf8(&reopened.state().docx_parts["word/footnotes.xml"])
                .unwrap()
                .contains("w:after=\"100\"")
        );
    }
    #[test]
    fn external_word_comment_range_and_metadata_survive_edit_and_resave() {
        let doc = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>Hello </w:t></w:r><w:commentRangeStart w:id="17"/><w:r><w:t>world</w:t></w:r><w:commentRangeEnd w:id="17"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="17"/></w:r></w:p><w:sectPr/></w:body></w:document>"#
        );
        let comments = format!(
            r#"<w:comments xmlns:w="{W}"><w:comment w:id="17" w:author="Ada" w:initials="AL" w:date="2026-01-02T03:04:05Z"><w:p><w:pPr><w:pStyle w:val="CommentText"/></w:pPr><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:annotationRef/></w:r><w:r><w:t>Review</w:t><w:tab/><w:t>this</w:t></w:r></w:p></w:comment></w:comments>"#
        );
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/_rels/document.xml.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), doc.into_bytes());
        parts.insert("word/comments.xml".into(), comments.into_bytes());
        let bytes = package(&parts).unwrap();
        let mut doc = RichDocument::decode(&bytes, Format::Docx).unwrap();
        assert_eq!(doc.state().comments[0].text, "Review\tthis");
        assert_eq!(
            doc.state().comments[0].date.as_deref(),
            Some("2026-01-02T03:04:05Z")
        );
        assert_eq!(doc.state().comments[0].initials.as_deref(), Some("AL"));
        let id = doc.state().comments[0].id;
        doc.edit_comment(id, "Updated".into(), false).unwrap();
        let reopened =
            RichDocument::decode(&doc.encode(Format::Docx).unwrap(), Format::Docx).unwrap();
        assert_eq!(reopened.state().comments[0].text, "Updated");
        assert_eq!(reopened.state().comments[0].initials.as_deref(), Some("AL"));
    }
    #[test]
    fn external_word_vertical_merge_is_reconstructed() {
        let xml = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:tbl><w:tblGrid><w:gridCol w:w="1200"/><w:gridCol w:w="1800"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>External</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:sectPr/></w:body></w:document>"#
        );
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), xml.into_bytes());
        let state = decode(&package(&parts).unwrap()).unwrap();
        let Block::Table(t) = &state.blocks[0] else {
            panic!()
        };
        assert_eq!((t.rows[0][0].row_span, t.rows[0][0].col_span), (2, 2));
        assert_eq!(t.column_widths_twips, [1200, 1800]);
        assert_eq!(t.rows[0][0].paragraphs[0].runs[0].text, "External");
    }
    #[test]
    fn word_complex_page_fields_in_header_are_retained() {
        use std::io::Read;
        let mut state = State::default();
        state.sections[0].header.push(Paragraph {
            id: 2,
            style: ParagraphStyle::default(),
            runs: vec![Run {
                text: "placeholder".into(),
                style: TextStyle::default(),
                link: None,
            }],
        });
        state.next_id = 3;
        let bytes = encode(&state).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut parts = std::collections::BTreeMap::new();
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).unwrap();
            let name = file.name().to_owned();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            parts.insert(name, data);
        }
        let header = format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE \* MERGEFORMAT </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:hdr>"#
        );
        parts.insert("word/headerDOC420.xml".into(), header.into_bytes());
        let decoded = decode(&package(&parts).unwrap()).unwrap();
        assert_eq!(decoded.fields.len(), 1);
        assert_eq!(decoded.fields[0].kind, FieldKind::PageNumber);
        assert_eq!(decoded.fields[0].at.offset, 5);
        assert_eq!(decoded.sections[0].header[0].runs[0].text, "Page ");
        let roundtrip = decode(&encode(&decoded).unwrap()).unwrap();
        assert_eq!(roundtrip.fields.len(), 1);
        assert!(page_field("PAGE \\* ARABIC \\* MERGEFORMAT").is_ok());
        // Adapted: `\* ROMAN` was refused; it is now read as the field's own number format.
        assert_eq!(page_field("PAGE \\* ROMAN").unwrap(), FieldKind::Custom("PAGE \\* ROMAN \\* MERGEFORMAT".into()));
        assert!(page_field("PAGE \\* Ordinal").is_err());
    }
    #[test]
    fn independently_authored_word_xml_with_metadata_opens() {
        let xml=br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14"><w:body><w:p w:rsidR="00112233"><w:r><w:t>Hello external</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:bottom="1440" w:left="1440" w:right="1440"/></w:sectPr></w:body></w:document>"#;
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), xml.to_vec());
        parts.insert("docProps/core.xml".into(), b"<core/>".to_vec());
        let state = decode(&package(&parts).unwrap()).unwrap();
        let Block::Paragraph(p) = &state.blocks[0] else {
            panic!()
        };
        assert_eq!(p.runs[0].text, "Hello external");
        assert!(state.docx_parts.contains_key("docProps/core.xml"));
    }
    #[test]
    fn word_tracked_changes_and_paragraph_marks_round_trip() {
        let xml = format!(r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:rPr><w:del w:id="3" w:author="Bob"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve">Keep </w:t></w:r><w:ins w:id="1" w:author="Ada" w:date="2026-01-02T03:04:05Z"><w:r><w:t>new </w:t></w:r></w:ins><w:del w:id="2" w:author="Bob"><w:r><w:delText>old</w:delText></w:r></w:del></w:p><w:p><w:del w:id="4" w:author="Bob"><w:r><w:delText>gone</w:delText></w:r></w:del></w:p><w:p><w:r><w:t>Tail</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#);
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("[Content_Types].xml".into(), br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec());
        parts.insert("_rels/.rels".into(), br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec());
        parts.insert("word/document.xml".into(), xml.into_bytes());
        parts.insert("word/settings.xml".into(), format!(r#"<w:settings xmlns:w="{W}"><w:zoom w:percent="100"/><w:trackRevisions/><w:defaultTabStop w:val="720"/></w:settings>"#).into_bytes());
        let state = decode(&package(&parts).unwrap()).unwrap();
        assert!(state.track_changes);
        let summary = |s: &State| {
            s.revisions
                .iter()
                .map(|r| (r.insertion, r.author.clone(), r.start.offset, r.end.offset, r.start.paragraph == r.end.paragraph))
                .collect::<Vec<_>>()
        };
        // "old", the paragraph mark and "gone" are one deletion by Bob.
        assert_eq!(
            summary(&state),
            [(true, "Ada".to_string(), 5, 9, true), (false, "Bob".to_string(), 9, 4, false)]
        );
        assert_eq!(state.revisions[0].date.as_deref(), Some("2026-01-02T03:04:05Z"));
        let bytes = encode(&state).unwrap();
        let written = String::from_utf8(
            ZipArchive::new(Cursor::new(bytes.clone())).unwrap().by_name("word/document.xml").unwrap().bytes().map(|b| b.unwrap()).collect(),
        )
        .unwrap();
        assert!(written.contains("<w:delText xml:space=\"preserve\">old</w:delText>"));
        assert!(written.contains("<w:rPr><w:del "));
        let reopened = decode(&bytes).unwrap();
        assert!(reopened.track_changes);
        assert_eq!(summary(&reopened), summary(&state));
        let mut accepted = RichDocument::decode(&bytes, Format::Docx).unwrap();
        accepted.resolve_all_revisions(true).unwrap();
        accepted.set_track_changes(false).unwrap();
        let plain = decode(&accepted.encode(Format::Docx).unwrap()).unwrap();
        assert!(plain.revisions.is_empty() && !plain.track_changes);
        let text: Vec<String> = plain.blocks.iter().filter_map(|b| match b { Block::Paragraph(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect()), _ => None }).collect();
        assert_eq!(text, ["Keep new ", "Tail"]);
    }
    #[test]
    fn inline_png_round_trip() {
        let mut state = State::default();
        state.blocks.push(Block::Image(Image {
            id: 2,
            mime: "image/png".into(),
            data: vec![
                137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0,
                1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248,
                207, 192, 240, 31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68,
                174, 66, 96, 130,
            ],
            width_twips: 1440,
            height_twips: 720,
            alt: "A picture".into(),
        }));
        state.next_id = 3;
        let reopened = decode(&encode(&state).unwrap()).unwrap();
        let Block::Image(p) = &reopened.blocks[1] else {
            panic!()
        };
        assert_eq!(p.width_twips, 1440);
        assert_eq!(p.height_twips, 720);
        assert_eq!(p.alt, "A picture");
        assert!(p.data.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(p.data.len() > 50);
        let next = decode(&encode(&reopened).unwrap()).unwrap();
        assert!(decode(&encode(&next).unwrap()).is_ok());
    }
    #[test]
    fn numbered_list_round_trip() {
        let mut state = State::default();
        let Block::Paragraph(p) = &mut state.blocks[0] else {
            panic!()
        };
        p.runs[0].text = "List item".into();
        p.style.list = Some(ListMarker {
            id: 7,
            level: 1,
            numbered: true,
        });
        let reopened = decode(&encode(&state).unwrap()).unwrap();
        let Block::Paragraph(p) = &reopened.blocks[0] else {
            panic!()
        };
        assert_eq!(
            p.style.list,
            Some(ListMarker {
                id: 7,
                level: 1,
                numbered: true
            })
        );
        assert!(decode(&encode(&reopened).unwrap()).is_ok());
    }
    #[test]
    fn theme_color_reference_survives_projection() {
        let mut state = State::default();
        let Block::Paragraph(p) = &mut state.blocks[0] else {
            panic!()
        };
        p.runs[0].text = "theme".into();
        p.runs[0].style.color = Some(0x336699);
        p.runs[0].style.theme_color = Some("accent1".into());
        p.runs[0].style.theme_tint = Some("80".into());
        let mut doc = RichDocument::decode(&encode(&state).unwrap(), Format::Docx).unwrap();
        let projection = doc.rich_edit_projection().unwrap();
        doc.apply_rich_edit_projection(&projection, (0, 0)).unwrap();
        let Block::Paragraph(p) = &doc.state().blocks[0] else {
            panic!()
        };
        assert_eq!(p.runs[0].style.theme_color.as_deref(), Some("accent1"));
        assert_eq!(p.runs[0].style.theme_tint.as_deref(), Some("80"));
        assert_eq!(p.runs[0].style.color, Some(0x336699));
    }
    #[test]
    fn unused_template_styles_are_preserved_and_checked_when_applied() {
        let styles = format!(r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:styleId="TOC2"><w:pPr><w:tabs><w:tab w:val="right" w:pos="720"/></w:tabs></w:pPr></w:style></w:styles>"#);
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("word/styles.xml".into(), styles.as_bytes().to_vec());
        for used in [false, true] {
            let style = if used { r#"<w:pStyle w:val="TOC2"/>"# } else { "" };
            let xml = format!(r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr>{style}</w:pPr><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#);
            parts.insert("word/document.xml".into(), xml.into_bytes());
            let result = decode(&package(&parts).unwrap());
            if used {
                assert!(matches!(result, Err(Error::Unsupported(reason)) if reason.contains("tab type")));
            } else {
                let out = decode(&encode(&result.unwrap()).unwrap()).unwrap();
                assert_eq!(out.docx_parts["word/styles.xml"], styles.as_bytes());
            }
        }
    }

    #[test]
    fn relative_line_spacing_survives_office_and_interchange_formats() {
        let mut state = State::default();
        let Block::Paragraph(p) = &mut state.blocks[0] else { panic!() };
        p.runs[0].text = "Полторы строки".into();
        p.style.line_multiple_240 = 360;
        for format in [Format::Docx, Format::Html, Format::Rtf, Format::Odt, Format::Project] {
            let bytes = RichDocument::encode_snapshot(state.clone(), format).unwrap();
            let reopened = RichDocument::decode(&bytes, format).unwrap();
            let Block::Paragraph(p) = &reopened.state().blocks[0] else { panic!() };
            assert_eq!((p.style.line_twips, p.style.line_multiple_240), (0, 360), "{format:?}");
        }
    }

    #[test]
    fn inherited_styles_and_theme_fonts_round_trip() {
        let xml=br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Heading"/></w:pPr><w:r><w:rPr><w:rStyle w:val="Emphasis"/></w:rPr><w:t>Styled</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let styles=br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:styleId="Base"><w:rPr><w:b/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading"><w:basedOn w:val="Base"/><w:pPr><w:jc w:val="center"/></w:pPr></w:style><w:style w:type="character" w:styleId="Emphasis"><w:rPr><w:i/></w:rPr></w:style></w:styles>"#;
        let theme=br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme><a:majorFont><a:latin typeface="Cambria"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
        let mut parts = std::collections::BTreeMap::new();
        parts.insert("word/document.xml".into(), xml.to_vec());
        parts.insert("word/styles.xml".into(), styles.to_vec());
        parts.insert("word/theme/theme1.xml".into(), theme.to_vec());
        let state = decode(&package(&parts).unwrap()).unwrap();
        let Block::Paragraph(p) = &state.blocks[0] else {
            panic!()
        };
        assert_eq!(p.style.source_style.as_deref(), Some("Heading"));
        assert_eq!(p.style.alignment, Alignment::Center);
        assert_eq!(p.runs[0].style.font, "Calibri");
        assert_eq!(p.runs[0].style.size_half_points, 22);
        assert!(p.runs[0].style.bold && p.runs[0].style.italic);
        assert_eq!(p.runs[0].style.source_style.as_deref(), Some("Emphasis"));
        let reopened = decode(&encode(&state).unwrap()).unwrap();
        let Block::Paragraph(p) = &reopened.blocks[0] else {
            panic!()
        };
        assert_eq!(p.style.source_style.as_deref(), Some("Heading"));
        assert_eq!(p.runs[0].style.source_style.as_deref(), Some("Emphasis"));
        assert!(p.runs[0].style.bold && p.runs[0].style.italic);
    }
    #[test]
    fn simple_table_round_trip() {
        let mut s = State::default();
        let p = Paragraph {
            id: 3,
            style: ParagraphStyle::default(),
            runs: vec![Run {
                text: "cell".into(),
                style: TextStyle::default(),
                link: None,
            }],
        };
        s.blocks.push(Block::Table(Table {
            column_widths_twips: Vec::new(),
            id: 2,
            rows: vec![vec![Cell {
                paragraphs: vec![p],
                row_span: 1,
                col_span: 1,
                border: None,
                fill: None,
            }]],
        }));
        s.next_id = 4;
        let decoded = decode(&encode(&s).unwrap()).unwrap();
        let Block::Table(t) = &decoded.blocks[1] else {
            panic!()
        };
        assert_eq!(t.rows[0][0].paragraphs[0].runs[0].text, "cell");
    }
    #[test]
    fn styled_document_and_preserved_parts_round_trip() {
        let mut s = State::default();
        if let Block::Paragraph(p) = &mut s.blocks[0] {
            p.runs[0].text = "Hello & 世界".into();
            p.runs[0].style.bold = true;
            p.runs[0].style.color = Some(0x336699);
            p.style.alignment = Alignment::Center;
        }
        s.docx_parts
            .insert("docProps/core.xml".into(), b"<core/>".to_vec());
        let bytes = encode(&s).unwrap();
        let decoded = decode(&bytes).unwrap();
        assert_eq!(
            decoded.docx_parts.get("docProps/core.xml").unwrap(),
            b"<core/>"
        );
        let (Block::Paragraph(a), Block::Paragraph(b)) = (&s.blocks[0], &decoded.blocks[0]) else {
            panic!()
        };
        assert_eq!(a.runs, b.runs);
        assert_eq!(a.style, b.style);
        assert_eq!(s.sections[0].page, decoded.sections[0].page);
        assert!(decode(&encode(&decoded).unwrap()).is_ok());
    }
}
