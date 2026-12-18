use super::*;

fn at(s: &Session, needle: &str) -> usize {
    let text = s.text();
    let byte = text.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {text:?}"));
    u16_len(&text[..byte])
}

fn link(s: &mut Session, from: usize, to: usize, href: &str, text: Option<&str>) {
    s.apply(&Command::Link { from, to, href: href.into(), text: text.map(Into::into) }).expect("link");
}

#[test]
fn markdown_link_wrap_change_remove() {
    let mut s = Session::new(Kind::Markdown, "Some text here.\n\nNext.\n");
    let a = at(&s, "text");
    link(&mut s, a, a + 4, "https://e.com", None);
    assert_eq!(s.source(), "Some [text](https://e.com) here.\n\nNext.\n");
    assert_eq!(s.text(), "Some text here.\nNext.");
    let a = at(&s, "ex");
    link(&mut s, a, a + 1, "https://x.org/a b", None);
    assert_eq!(s.source(), "Some [text](<https://x.org/a b>) here.\n\nNext.\n");
    link(&mut s, a, a, "", None);
    assert_eq!(s.source(), "Some text here.\n\nNext.\n");
    let end = at(&s, ".\nNext");
    link(&mut s, end, end, "https://off42.cc", Some("site [1]"));
    assert_eq!(s.source(), "Some text here[site \\[1\\]](https://off42.cc).\n\nNext.\n");
    let a = at(&s, "Next");
    link(&mut s, a, a + 4, "#top", Some("Top"));
    assert_eq!(s.source(), "Some text here[site \\[1\\]](https://off42.cc).\n\n[Top](#top).\n");
}

#[test]
fn html_link_wrap_change_remove() {
    let page = "<body>\n  <p class=\"x\">Alpha beta.</p>\n</body>\n";
    let mut s = Session::new(Kind::Html, page);
    let a = at(&s, "beta");
    link(&mut s, a, a + 4, "https://e.com/?a=1&b=2", None);
    assert_eq!(s.source(), "<body>\n  <p class=\"x\">Alpha <a href=\"https://e.com/?a=1&amp;b=2\">beta</a>.</p>\n</body>\n");
    link(&mut s, a + 1, a + 2, "page.html", None);
    assert_eq!(s.source(), "<body>\n  <p class=\"x\">Alpha <a href=\"page.html\">beta</a>.</p>\n</body>\n");
    link(&mut s, a, a, "", None);
    assert_eq!(s.source(), page);
}

#[test]
fn pictures_go_after_the_paragraph() {
    let mut s = Session::new(Kind::Markdown, "# T\n\n* one\n* two\n\nEnd.\n");
    let a = at(&s, "one");
    s.apply(&Command::Image { at: a, src: "img/a b.png".into(), alt: "A [pic]".into() }).unwrap();
    assert_eq!(s.source(), "# T\n\n* one\n* two\n\n![A \\[pic\\]](<img/a b.png>)\n\nEnd.\n");
    assert!(s.blocks().iter().any(|b| b.pieces.iter().any(|p| p.src.as_deref() == Some("img/a b.png"))));
    let mut h = Session::new(Kind::Html, "<body>\n  <ul>\n    <li>One</li>\n  </ul>\n  <p>End</p>\n</body>\n");
    let a = at(&h, "One");
    h.apply(&Command::Image { at: a, src: "a.png".into(), alt: "".into() }).unwrap();
    assert_eq!(h.source(), "<body>\n  <ul>\n    <li>One</li>\n  </ul>\n  <p><img src=\"a.png\" alt=\"\"></p>\n  <p>End</p>\n</body>\n");
}

#[test]
fn tables_insert_and_take_typing_and_rows() {
    let mut s = Session::new(Kind::Markdown, "Intro.\n\nEnd.\n");
    let change = s
        .apply(&Command::Table { at: 0, rows: 3, columns: 2, header: vec!["Name".into(), "Qty".into()] })
        .unwrap();
    assert_eq!(s.source(), "Intro.\n\n| Name | Qty |\n| --- | --- |\n|   |   |\n|   |   |\n\nEnd.\n");
    assert_eq!(s.blocks()[1].style, Style::Table);
    // The caret lands in the first body cell; typing there fills it.
    let caret = change.caret;
    s.apply(&Command::Replace { from: caret, to: caret, text: "Apples".into() }).unwrap();
    assert!(s.source().contains("\n| Apples  |   |\n"), "{}", s.source());
    // Enter in a cell adds a row after it.
    let a = at(&s, "Apples");
    let change = s.apply(&Command::Replace { from: a + 6, to: a + 6, text: "\n".into() }).unwrap();
    assert!(s.source().contains("| Apples  |   |\n|   |   |\n|   |   |\n"), "{}", s.source());
    s.apply(&Command::Replace { from: change.caret, to: change.caret, text: "Pears".into() }).unwrap();
    assert!(s.source().contains("| Apples  |   |\n| Pears  |   |\n"), "{}", s.source());
    // From the header row the new row goes after the delimiter row.
    let a = at(&s, "Name");
    s.apply(&Command::Replace { from: a + 4, to: a + 4, text: "\n".into() }).unwrap();
    assert!(s.source().contains("| --- | --- |\n|   |   |\n| Apples"), "{}", s.source());

    let mut h = Session::new(Kind::Html, "<body>\n  <p>Intro</p>\n</body>\n");
    let change = h.apply(&Command::Table { at: 0, rows: 2, columns: 2, header: vec!["A".into(), "B".into()] }).unwrap();
    assert_eq!(h.source(), "<body>\n  <p>Intro</p>\n  <table>\n    <tr><th>A</th><th>B</th></tr>\n    <tr><td></td><td></td></tr>\n  </table>\n</body>\n");
    h.apply(&Command::Replace { from: change.caret, to: change.caret, text: "x".into() }).unwrap();
    assert!(h.source().contains("<tr><td>x</td><td></td></tr>"), "{}", h.source());
    let a = at(&h, "x");
    h.apply(&Command::Replace { from: a + 1, to: a + 1, text: "\n".into() }).unwrap();
    assert!(h.source().contains("<tr><td>x</td><td></td></tr>\n    <tr><td></td><td></td></tr>\n  </table>"), "{}", h.source());
}


#[test]
fn markdown_space_typed_at_paragraph_end_stays() {
    let mut s = Session::new(Kind::Markdown, "Hello\n\nNext.\n");
    let mut caret = 5;
    for ch in [" ", "a", "b", " ", "c"] {
        let change = s.apply(&Command::Replace { from: caret, to: caret, text: ch.into() }).unwrap();
        caret = change.caret;
    }
    assert_eq!(s.text(), "Hello ab c\nNext.", "{:?}", s.source());
    assert_eq!(s.source(), "Hello ab c\n\nNext.\n");
}

/// A table or picture inserted after a heading whose paragraph follows on the next line must not swallow that line
/// (the paragraph became a table row, or joined the picture's paragraph).
#[test]
fn inserted_blocks_keep_the_next_line_apart() {
    let mut s = Session::new(Kind::Markdown, "# Title\nBody text.\n");
    s.apply(&Command::Table { at: 0, rows: 2, columns: 2, header: vec![] }).unwrap();
    assert_eq!(s.source(), "# Title\n\n|   |   |\n| --- | --- |\n|   |   |\n\nBody text.\n");
    assert!(s.blocks().iter().any(|b| b.style == Style::Paragraph && b.text == "Body text."), "{:?}", s.source());
    let mut s = Session::new(Kind::Markdown, "# Title\nBody text.\n");
    s.apply(&Command::Image { at: 0, src: "a.png".into(), alt: "x".into() }).unwrap();
    assert_eq!(s.source(), "# Title\n\n![x](a.png)\n\nBody text.\n");
    // At the end of the file nothing is added after the block.
    let mut s = Session::new(Kind::Markdown, "Intro.\n");
    s.apply(&Command::Image { at: 0, src: "a.png".into(), alt: "".into() }).unwrap();
    assert_eq!(s.source(), "Intro.\n\n![](a.png)\n");
}

#[test]
fn short_html_comments_and_data_href_attributes_do_not_panic_or_corrupt() {
    let s1 = Session::new(Kind::Markdown, "<!-->\n\nHello\n");
    assert_eq!(s1.blocks().len(), 1);
    let s2 = Session::new(Kind::Markdown, "<!--->\n\nHello\n");
    assert_eq!(s2.blocks().len(), 1);

    let mut html = Session::new(Kind::Html, "<p><a data-href=\"keep\" href=\"https://old.example\">Link</a></p>\n");
    let a = at(&html, "Link");
    link(&mut html, a, a + 4, "https://new.example", None);
    assert!(html.source().contains("data-href=\"keep\""), "{}", html.source());
    assert!(html.source().contains("href=\"https://new.example\""), "{}", html.source());
}
