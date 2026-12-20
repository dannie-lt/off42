//! Round trips for the mobile editing API: write, save, read back.
use super::*;
use serde_json::Value;

fn s(text: &str) -> String {
    text.into()
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn first_paragraph(snapshot: &Value) -> (u64, String) {
    let block = snapshot["blocks"].as_array().unwrap().iter().find(|b| b["type"] == "paragraph").unwrap();
    let text = block["runs"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap()).collect();
    (block["id"].as_u64().unwrap(), text)
}

#[test]
fn docx_sessions_take_typing_and_save_what_was_typed() {
    let blank = crate::office_blank(FileKind::Document).unwrap();
    let session = document_session_open(blank, s("docx")).unwrap();
    assert_eq!(session.kind(), FileKind::Document);
    let (id, _) = first_paragraph(&json(&session.snapshot(s("")).unwrap()));
    let typed = |text: &str, offset: usize| {
        format!(r#"{{"command":"insert_text","at":{{"id":{id},"offset":{offset}}},"text":"{text}","typing":true}}"#)
    };
    session.apply(typed("Hello", 0)).unwrap();
    let snapshot = json(&session.apply_and_snapshot(typed(", world", 5)).unwrap());
    assert_eq!(first_paragraph(&snapshot).1, "Hello, world");
    assert_eq!(session.status(), EditStatus { can_undo: true, can_redo: false, dirty: true });
    let bold = format!(r#"{{"command":"apply_text_style","from":{{"id":{id},"offset":0}},"to":{{"id":{id},"offset":5}},"bold":true}}"#);
    session.apply(bold).unwrap();

    let saved = session.save(s("docx"), false).unwrap();
    session.mark_saved();
    assert!(!session.status().dirty);
    let reopened = EditSession::open(saved.clone(), s("Letter.DOCX")).unwrap();
    let snapshot = json(&reopened.snapshot(s("")).unwrap());
    assert_eq!(first_paragraph(&snapshot).1, "Hello, world");
    let runs = snapshot["blocks"][0]["runs"].as_array().unwrap().clone();
    assert_eq!(runs[0]["text"], "Hello");
    assert_eq!(runs[0]["bold"], true, "{runs:?}");
    assert!(crate::document_html(saved, s("docx")).unwrap().contains("Hello"));

    assert!(session.undo());
    assert!(session.undo());
    assert_eq!(first_paragraph(&json(&session.snapshot(s("")).unwrap())).1, "");
    assert!(session.redo());
    assert!(session.apply(s(r#"{"command":"no_such_command"}"#)).is_err());
    assert!(session.cell_format(None, s("A1")).is_err());
    assert!(EditSession::blank(FileKind::Pdf).is_err());
}

#[test]
fn file_history_document_preview_matches_saved_revision() {
    let session = EditSession::blank(FileKind::Document).unwrap();
    session.use_file_history();
    let (id, _) = first_paragraph(&json(&session.snapshot(s("")).unwrap()));
    let insert = |text: &str| serde_json::json!({
        "command":"insert_text", "at":{"id":id,"offset":0}, "text":text
    }).to_string();
    session.apply(insert("Before")).unwrap();
    let first = session.save_document_with_preview(s("docx")).unwrap();
    session.apply(insert("After ")).unwrap();
    assert!(!session.status().can_undo);
    assert!(session.status().dirty);
    let second = session.save_document_with_preview(s("docx")).unwrap();
    for (result, expected) in [(first, "Before"), (second, "After Before")] {
        let reopened = EditSession::open(result.bytes, s("docx")).unwrap();
        assert_eq!(first_paragraph(&json(&reopened.snapshot(s("")).unwrap())).1, expected);
        assert!(result.preview.html.contains(expected));
        if expected == "Before" { assert!(!result.preview.html.contains("After ")); }
    }
    let sheet = EditSession::blank(FileKind::Spreadsheet).unwrap();
    assert!(sheet.save_document_with_preview(s("docx")).is_err());
}

fn sample_format() -> CellFormat {
    CellFormat {
        number_format: s(""),
        decimals: 2,
        thousands: true,
        negative_red: true,
        bold: true,
        italic: false,
        underline: true,
        font: s("Georgia"),
        font_size: 12,
        color: s("#1F4E79"),
        fill: s("#E2EFDA"),
        border_top: true,
        border_right: true,
        border_bottom: false,
        border_left: false,
        align: s("right"),
        valign: s("top"),
        wrap: false,
    }
}

#[test]
fn cell_formats_and_sheets_round_trip_through_xlsx() {
    let blank = crate::office_blank(FileKind::Spreadsheet).unwrap();
    let default = spreadsheet_cell_format(blank.clone(), s("xlsx"), 0, s("A1")).unwrap();
    assert!(!default.bold && default.number_format.is_empty() && default.align == "general");

    let formatted = spreadsheet_set_format(blank, s("xlsx"), 0, s("B2:C3"), sample_format()).unwrap();
    let read = spreadsheet_cell_format(formatted.clone(), s("xlsx"), 0, s("C3")).unwrap();
    assert_eq!(read, CellFormat { number_format: s("#,##0.00;[Red]-#,##0.00"), ..sample_format() });
    assert!(!spreadsheet_cell_format(formatted.clone(), s("xlsx"), 0, s("D4")).unwrap().bold);
    assert_eq!(number_format_code(s("0.0%"), 0, false, false), "0%");

    let added = spreadsheet_add_sheet(formatted, s("xlsx"), s("Budget")).unwrap();
    let book = crate::spreadsheet_open(added.clone(), s("xlsx"), 10, 10).unwrap();
    assert_eq!(book.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Sheet1", "Budget"]);
    let renamed = spreadsheet_rename_sheet(added, s("xlsx"), 1, s("Plan 2027")).unwrap();
    let with_format = spreadsheet_set_format(renamed, s("xlsx"), 1, s("A1"), CellFormat { negative_red: false, ..sample_format() }).unwrap();
    assert_eq!(spreadsheet_cell_format(with_format.clone(), s("xlsx"), 1, s("A1")).unwrap().number_format, "#,##0.00");
    assert!(spreadsheet_cell_format(with_format.clone(), s("xlsx"), 0, s("A1")).unwrap().font.is_empty());
    let book = crate::spreadsheet_open(with_format.clone(), s("xlsx"), 10, 10).unwrap();
    assert_eq!(book.sheets[1].name, "Plan 2027");
    let deleted = spreadsheet_delete_sheet(with_format, s("xlsx"), 0).unwrap();
    let book = crate::spreadsheet_open(deleted.clone(), s("xlsx"), 10, 10).unwrap();
    assert_eq!(book.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Plan 2027"]);
    assert!(spreadsheet_delete_sheet(deleted, s("xlsx"), 0).is_err(), "the last sheet stays");

    // A session: the same format as one Undo step.
    let session = EditSession::blank(FileKind::Spreadsheet).unwrap();
    assert!(session.set_cell_format(Some(0), s("A1:B2"), sample_format()).unwrap());
    assert!(session.cell_format(None, s("B2")).unwrap().bold);
    assert!(session.undo());
    assert!(!session.cell_format(None, s("B2")).unwrap().bold);
    assert!(session.set_cell_format(None, s("A1"), CellFormat { align: s("sideways"), ..sample_format() }).is_err());
    assert!(spreadsheet_cell_format(b"x".to_vec(), s("docx"), 0, s("A1")).is_err());
}

fn png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba(pixel));
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn blank_pdfs_take_pictures_in_their_content_and_annotations() {
    let pdf = pdf_blank(2, s("Letter")).unwrap();
    let pages = pdf_pages(pdf.clone()).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!((pages[0].x1.round(), pages[0].y1.round(), pages[0].rotation), (612.0, 792.0, 0));
    assert_eq!(pdf_pages(pdf_blank(1, s("A4 landscape")).unwrap()).unwrap()[0].x1.round(), 842.0);
    assert!(pdf_blank(1, s("napkin")).is_err());
    assert!(pdf_blank(0, s("A4")).is_err());

    let signed = pdf_place_image(pdf.clone(), 1, 72.0, 72.0, 144.0, 48.0, png(30, 10, [0, 0, 128, 200])).unwrap();
    let doc = lopdf::Document::load_mem(&signed).unwrap();
    let page = doc.get_pages()[&2];
    let content = String::from_utf8(doc.get_page_content(page)).unwrap();
    assert!(content.contains("144.0000 0.0000 0.0000 48.0000 72.0000 72.0000 cm /Off42Im"), "{content}");
    assert_eq!(crate::pdf_info(signed.clone()).unwrap().pages, 2);
    assert!(pdf_place_image(pdf.clone(), 5, 0.0, 0.0, 10.0, 10.0, png(1, 1, [0; 4])).is_err());
    assert!(pdf_place_image(pdf.clone(), 0, 0.0, 0.0, 10.0, 10.0, b"not an image".to_vec()).is_err());

    let mut annotated = signed;
    for (kind, geometry, text) in [
        (PdfAnnotationKind::Ink, vec![100.0, 100.0, 150.0, 120.0, 200.0, 110.0], ""),
        (PdfAnnotationKind::Text, vec![100.0, 300.0, 300.0, 340.0], "Approved"),
        (PdfAnnotationKind::Rectangle, vec![50.0, 50.0, 250.0, 150.0], ""),
        (PdfAnnotationKind::Highlight, vec![100.0, 500.0, 300.0, 512.0, 100.0, 486.0, 260.0, 498.0], ""),
    ] {
        annotated = pdf_add_annotation(annotated, 0, kind, geometry, s("#FF0000"), 0.0, s(text)).unwrap();
    }
    let editor = pdf42_core::PdfDocument::open_bytes(&annotated).unwrap();
    let list = editor.annotation_list(0).unwrap();
    let kinds: Vec<&str> = list.iter().map(|a| a.subtype.as_str()).collect();
    assert_eq!(kinds, ["Ink", "FreeText", "Square", "Highlight"]);
    assert_eq!(list[1].contents, "Approved");
    let saved = String::from_utf8_lossy(&annotated).into_owned();
    assert!(saved.contains("/C [1 0 0]") || saved.contains("/C[1 0 0]") || saved.contains("1 0 0 RG"), "red stroke");
    assert!(pdf_add_annotation(annotated.clone(), 0, PdfAnnotationKind::Ink, vec![1.0, 2.0, 3.0], s(""), 0.0, s("")).is_err());
    assert!(pdf_add_annotation(annotated.clone(), 0, PdfAnnotationKind::Rectangle, vec![1.0, 2.0], s(""), 0.0, s("")).is_err());
    assert!(pdf_add_annotation(annotated, 0, PdfAnnotationKind::Rectangle, vec![10.0, 10.0, 90.0, 90.0], s("red"), 0.0, s("")).is_err());
}

#[test]
fn blank_images_are_pngs_of_the_given_size_and_colour() {
    for (background, pixel) in [("", [255, 255, 255, 255]), ("#336699", [0x33, 0x66, 0x99, 255]), ("transparent", [0, 0, 0, 0])] {
        let bytes = image_blank(40, 30, s(background)).unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap().into_rgba8();
        assert_eq!(decoded.dimensions(), (40, 30));
        assert_eq!(decoded.get_pixel(39, 29).0, pixel, "{background}");
    }
    assert!(image_blank(0, 30, s("")).is_err());
    assert!(image_blank(30, 30, s("#12")).is_err());
}

#[test]
fn scans_become_searchable_pdfs() {
    let page = |text: &str| ScanPage {
        image: png(300, 150, [250, 250, 250, 255]),
        dpi: 150,
        words: vec![ScanTextBox { text: text.into(), x: 20, y: 30, width: 120, height: 20 }],
    };
    let bytes = scan_pdf_with_text(vec![page("Receipt"), page("Total")], 0).unwrap();
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    assert_eq!(doc.get_pages().len(), 2);
    assert!(doc.extract_text(&[1]).unwrap().contains("Receipt"));
    assert!(doc.extract_text(&[2]).unwrap().contains("Total"));
    let media = doc.get_dictionary(doc.get_pages()[&1]).unwrap().get(b"MediaBox").unwrap().as_array().unwrap().clone();
    assert_eq!(media[2].as_float().unwrap().round(), 144.0, "300 px at 150 dpi");
    let jpeg = scan_pdf_with_text(vec![page("Receipt")], 80).unwrap();
    assert!(lopdf::Document::load_mem(&jpeg).unwrap().extract_text(&[1]).unwrap().contains("Receipt"));
    let mut outside = page("x");
    outside.words[0].x = 290;
    assert!(scan_pdf_with_text(vec![outside], 0).is_err());
    assert!(scan_pdf_with_text(Vec::new(), 0).is_err());
}

#[test]
fn single_slides_become_one_page_pdfs() {
    let deck = include_bytes!("../../../../web/test/fixtures/sample.pptx").to_vec();
    let slides = crate::presentation_outline(deck.clone(), s("pptx")).unwrap();
    let last = slides.len() as u32 - 1;
    for index in [0, last] {
        let pdf = presentation_slide_pdf(deck.clone(), s("pptx"), index).unwrap();
        assert_eq!(crate::pdf_info(pdf).unwrap().pages, 1);
    }
    assert!(presentation_slide_pdf(deck, s("pptx"), last + 1).is_err());
}
