//! Removing what a PDF carries besides its pages before it is shared: document metadata, earlier revisions,
//! JavaScript and other hidden data. The result is always a full rewrite of the current revision, so earlier
//! incremental updates and unreferenced objects never survive.
use super::*;

/// What to remove besides earlier revisions (always removed: the output is a single-revision rewrite).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SanitizeOptions {
    /// The Info dictionary, XMP metadata streams on any object, and the file identifier (replaced by a random one).
    pub metadata: bool,
    /// Document-level JavaScript, open actions and additional actions (AA), JavaScript and Launch actions.
    pub javascript: bool,
    /// Attachments (embedded files and file-attachment annotations), private application data (PieceInfo),
    /// page thumbnails, XFA form data and portfolio (Collection) settings.
    pub hidden_data: bool,
}

impl Default for SanitizeOptions {
    fn default() -> Self {
        Self { metadata: true, javascript: true, hidden_data: true }
    }
}

fn is_script_action(doc: &Document, object: &Object) -> bool {
    is_script_action_depth(doc, object, 0)
}

fn is_script_action_depth(doc: &Document, object: &Object, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    let Ok((_, resolved)) = doc.dereference(object) else { return false };
    match resolved {
        Object::Dictionary(action) => {
            action.get(b"JS").is_ok()
                || matches!(
                    action.get(b"S").ok().and_then(|o| o.as_name().ok()),
                    Some(b"JavaScript" | b"Launch" | b"ImportData" | b"Rendition")
                )
        }
        Object::Array(items) => items.iter().any(|item| is_script_action_depth(doc, item, depth + 1)),
        _ => false,
    }
}

fn strip_nested_js(object: &mut Object, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    let mut removed = false;
    match object {
        Object::Dictionary(d) => {
            if d.remove(b"JS").is_some() {
                removed = true;
            }
            for (_, v) in d.iter_mut() {
                if strip_nested_js(v, depth + 1) {
                    removed = true;
                }
            }
        }
        Object::Stream(s) => {
            if s.dict.remove(b"JS").is_some() {
                removed = true;
            }
            for (_, v) in s.dict.iter_mut() {
                if strip_nested_js(v, depth + 1) {
                    removed = true;
                }
            }
        }
        Object::Array(items) => {
            for item in items.iter_mut() {
                if strip_nested_js(item, depth + 1) {
                    removed = true;
                }
            }
        }
        _ => {}
    }
    removed
}

fn remove_name_tree(doc: &mut Document, key: &[u8]) -> bool {
    let Ok(names) = doc.catalog().and_then(|c| c.get(b"Names")).cloned() else { return false };
    let target = match &names {
        Object::Reference(id) => doc.get_dictionary_mut(*id).ok(),
        _ => None,
    };
    let removed = match target {
        Some(dict) => dict.remove(key).is_some(),
        None => doc
            .catalog_mut()
            .ok()
            .and_then(|c| c.get_mut(b"Names").ok())
            .and_then(|n| n.as_dict_mut().ok())
            .is_some_and(|d| d.remove(key).is_some()),
    };
    removed
}

/// Sanitises PDF bytes and returns the new bytes with the list of what was removed (English labels:
/// "earlier revisions", "document information", "XMP metadata", "JavaScript", "attachments",
/// "private application data", "thumbnails", "XFA form data", "portfolio settings", "unused objects").
pub fn sanitize_pdf(data: &[u8], options: SanitizeOptions) -> Result<(Vec<u8>, Vec<String>), String> {
    let source = match PdfDocument::probe_open_bytes(data)? {
        PdfOpenProbe::Ready(doc) => doc,
        PdfOpenProbe::PasswordRequired => return Err("Password-protected PDF: remove the password first".into()),
    };
    let mut removed: Vec<String> = Vec::new();
    let mut note = |label: &str| {
        if !removed.iter().any(|r| r == label) {
            removed.push(label.to_string());
        }
    };
    let revisions = data.windows(5).filter(|w| w == b"%%EOF").count();
    if revisions > 1 || source.doc.trailer.get(b"Prev").is_ok() {
        note("earlier revisions");
    }
    let objects_before = source.doc.objects.len();
    let (bytes, _) = source.save_snapshot()?;
    let mut doc = Document::load_mem_with_options(
        &bytes,
        LoadOptions { max_decompressed_size: Some(32 * 1024 * 1024), ..Default::default() },
    )
    .map_err(|e| e.to_string())?;
    if doc.objects.len() < objects_before {
        note("unused objects");
    }
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();

    if options.metadata {
        if doc.trailer.remove(b"Info").is_some() {
            note("document information");
        }
        for id in &ids {
            let dict = match doc.objects.get_mut(id) {
                Some(Object::Dictionary(d)) => d,
                Some(Object::Stream(s)) => &mut s.dict,
                _ => continue,
            };
            if dict.remove(b"Metadata").is_some() {
                note("XMP metadata");
            }
        }
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|e| format!("Cannot generate a PDF file identifier: {e}"))?;
        let id = Object::String(id.to_vec(), lopdf::StringFormat::Hexadecimal);
        doc.trailer.set("ID", vec![id.clone(), id]);
    }

    if options.javascript {
        if remove_name_tree(&mut doc, b"JavaScript") {
            note("JavaScript");
        }
        let open_script = doc.catalog().ok().and_then(|c| c.get(b"OpenAction").ok()).is_some_and(|o| is_script_action(&doc, o));
        if open_script {
            doc.catalog_mut().map_err(|e| e.to_string())?.remove(b"OpenAction");
            note("JavaScript");
        }
        for id in &ids {
            // Decide on a read-only borrow first, then edit.
            let (dict_aa, a_script, next_script) = match doc.objects.get(id) {
                Some(Object::Dictionary(d)) => (
                    d.get(b"AA").is_ok(),
                    d.get(b"A").ok().is_some_and(|a| is_script_action(&doc, a)),
                    d.get(b"Next").ok().is_some_and(|a| is_script_action(&doc, a)),
                ),
                Some(Object::Stream(s)) => (s.dict.get(b"AA").is_ok(), false, false),
                _ => continue,
            };
            if !(dict_aa || a_script || next_script) {
                continue;
            }
            let dict = match doc.objects.get_mut(id) {
                Some(Object::Dictionary(d)) => d,
                Some(Object::Stream(s)) => &mut s.dict,
                _ => continue,
            };
            dict.remove(b"AA");
            if a_script {
                dict.remove(b"A");
            }
            if next_script {
                dict.remove(b"Next");
            }
            note("JavaScript");
        }
        // Any JavaScript action object left is now unreferenced and is pruned below; one still reachable
        // (through an unknown key or nested inline dictionary/array) is neutralised.
        for id in &ids {
            if let Some(obj) = doc.objects.get_mut(id) {
                if strip_nested_js(obj, 0) {
                    note("JavaScript");
                }
            }
        }
    }

    if options.hidden_data {
        if remove_name_tree(&mut doc, b"EmbeddedFiles") {
            note("attachments");
        }
        let catalog = doc.catalog_mut().map_err(|e| e.to_string())?;
        if catalog.remove(b"AF").is_some() {
            note("attachments");
        }
        if catalog.remove(b"PieceInfo").is_some() {
            note("private application data");
        }
        if catalog.remove(b"Collection").is_some() {
            note("portfolio settings");
        }
        let acroform = catalog.get(b"AcroForm").ok().cloned();
        let form = match acroform {
            Some(Object::Reference(id)) => doc.get_dictionary_mut(id).ok(),
            Some(Object::Dictionary(_)) => doc.catalog_mut().ok().and_then(|c| c.get_mut(b"AcroForm").ok()).and_then(|f| f.as_dict_mut().ok()),
            _ => None,
        };
        if form.is_some_and(|f| f.remove(b"XFA").is_some()) {
            note("XFA form data");
        }
        let attachment_annots: HashSet<ObjectId> = ids
            .iter()
            .filter(|id| {
                doc.get_dictionary(**id).ok().and_then(|d| d.get(b"Subtype").ok()).and_then(|o| o.as_name().ok())
                    == Some(b"FileAttachment")
            })
            .copied()
            .collect();
        for id in &ids {
            let has_annots = doc.get_dictionary(*id).ok().and_then(|d| d.get(b"Type").ok()).and_then(|o| o.as_name().ok()) == Some(b"Page");
            let annots_ref = has_annots
                .then(|| doc.get_dictionary(*id).ok().and_then(|d| d.get(b"Annots").ok()).and_then(|o| o.as_reference().ok()))
                .flatten();
            let dict = match doc.objects.get_mut(id) {
                Some(Object::Dictionary(d)) => d,
                Some(Object::Stream(s)) => &mut s.dict,
                _ => continue,
            };
            if dict.remove(b"PieceInfo").is_some() {
                note("private application data");
            }
            if has_annots {
                if dict.remove(b"Thumb").is_some() {
                    note("thumbnails");
                }
                let annots = match annots_ref {
                    Some(array) => doc.objects.get_mut(&array).and_then(|o| o.as_array_mut().ok()),
                    None => doc.objects.get_mut(id).and_then(|o| o.as_dict_mut().ok()).and_then(|d| d.get_mut(b"Annots").ok()).and_then(|a| a.as_array_mut().ok()),
                };
                if let Some(annots) = annots {
                    let before = annots.len();
                    annots.retain(|a| match a {
                        Object::Reference(r) => !attachment_annots.contains(r),
                        Object::Dictionary(d) => {
                            d.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) != Some(b"FileAttachment")
                        }
                        _ => true,
                    });
                    if annots.len() != before {
                        note("attachments");
                    }
                }
            }
        }
    }

    doc.trailer.remove(b"Prev");
    doc.trailer.remove(b"XRefStm");
    let before = doc.objects.len();
    doc.prune_objects();
    if doc.objects.len() < before && !removed.iter().any(|r| r == "unused objects") {
        removed.push("unused objects".into());
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok((out, removed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_search::tests::text_pdf;
    use lopdf::{dictionary, Stream};

    fn all_plain_text(bytes: &[u8]) -> String {
        let doc = Document::load_mem(bytes).unwrap();
        let mut text = String::from_utf8_lossy(bytes).into_owned();
        for object in doc.objects.values() {
            if let Object::Stream(s) = object {
                text.push_str(&String::from_utf8_lossy(&s.decompressed_content().unwrap_or_else(|_| s.content.clone())));
            }
        }
        text
    }

    /// A PDF with metadata, scripts and attachments, plus an incremental update that replaced a page stream
    /// containing OLDSECRET.
    fn loaded_pdf() -> Vec<u8> {
        let mut doc = Document::load_mem(&text_pdf(&["BT /F1 10 Tf 9 9 Td (OLDSECRET) Tj ET"])).unwrap();
        let page = *doc.get_pages().values().next().unwrap();
        let info = doc.add_object(dictionary! { "Author" => Object::string_literal("AUTHORNAME"), "Producer" => Object::string_literal("SecretApp") });
        doc.trailer.set("Info", info);
        let xmp = doc.add_object(Stream::new(dictionary! { "Type" => "Metadata", "Subtype" => "XML" }, b"<x:xmpmeta>XMPSECRET</x:xmpmeta>".to_vec()));
        let script = doc.add_object(dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("app.alert('JSSECRET')") });
        let names_js = doc.add_object(dictionary! { "Names" => vec![Object::string_literal("init"), Object::Reference(script)] });
        let file = doc.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, b"ATTACHEDSECRET".to_vec()));
        let spec = doc.add_object(dictionary! { "Type" => "Filespec", "F" => Object::string_literal("a.txt"), "EF" => dictionary! { "F" => file } });
        let files = doc.add_object(dictionary! { "Names" => vec![Object::string_literal("a.txt"), Object::Reference(spec)] });
        let note = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "FileAttachment", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()], "FS" => spec });
        let link = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![9.into(), 9.into(), 20.into(), 20.into()], "A" => script });
        let uri = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![20.into(), 20.into(), 30.into(), 30.into()], "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.org") } });
        {
            let p = doc.get_dictionary_mut(page).unwrap();
            p.set("Annots", vec![Object::Reference(note), Object::Reference(link), Object::Reference(uri)]);
            p.set("AA", dictionary! { "O" => script });
            p.set("PieceInfo", dictionary! { "App" => dictionary! { "Private" => Object::string_literal("PIECESECRET") } });
        }
        let catalog = doc.catalog_mut().unwrap();
        catalog.set("Metadata", xmp);
        catalog.set("OpenAction", script);
        catalog.set("Names", dictionary! { "JavaScript" => names_js, "EmbeddedFiles" => files });
        let mut first = Vec::new();
        doc.save_to(&mut first).unwrap();
        // Incremental update: a new revision of the page content.
        let mut update = lopdf::IncrementalDocument::create_from(first.clone(), Document::load_mem(&first).unwrap());
        let contents = update.get_prev_documents().get_dictionary(page).unwrap().get(b"Contents").unwrap().as_reference().unwrap();
        update.opt_clone_object_to_new_document(contents).unwrap();
        update.new_document.objects.insert(contents, Object::Stream(Stream::new(dictionary! {}, b"BT /F1 10 Tf 9 9 Td (Current) Tj ET".to_vec())));
        let mut out = Vec::new();
        update.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn removes_revisions_metadata_scripts_and_hidden_data() {
        let input = loaded_pdf();
        let plain = all_plain_text(&input);
        for secret in ["OLDSECRET", "AUTHORNAME", "XMPSECRET", "JSSECRET", "ATTACHEDSECRET", "PIECESECRET"] {
            assert!(plain.contains(secret), "fixture must contain {secret}");
        }
        let (output, removed) = sanitize_pdf(&input, SanitizeOptions::default()).unwrap();
        let plain = all_plain_text(&output);
        for secret in ["OLDSECRET", "AUTHORNAME", "XMPSECRET", "JSSECRET", "ATTACHEDSECRET", "PIECESECRET", "JavaScript"] {
            assert!(!plain.contains(secret), "{secret} survived");
        }
        for label in ["earlier revisions", "document information", "XMP metadata", "JavaScript", "attachments", "private application data"] {
            assert!(removed.iter().any(|r| r == label), "{label} not reported: {removed:?}");
        }
        assert_eq!(output.windows(5).filter(|w| w == b"%%EOF").count(), 1);
        // The page itself and an ordinary link stay.
        let doc = Document::load_mem(&output).unwrap();
        assert_eq!(doc.extract_text(&[1]).unwrap().trim(), "Current");
        let page = doc.get_dictionary(*doc.get_pages().values().next().unwrap()).unwrap();
        let annots = page.get(b"Annots").unwrap().as_array().unwrap();
        assert_eq!(annots.len(), 2, "the attachment annotation is removed");
        assert!(plain.contains("https://example.org"));
        assert!(page.get(b"AA").is_err() && page.get(b"PieceInfo").is_err());
        assert!(PdfDocument::open_bytes(&output).is_ok());

        // Options are honoured: metadata only.
        let (partial, removed) =
            sanitize_pdf(&input, SanitizeOptions { metadata: true, javascript: false, hidden_data: false }).unwrap();
        let plain = all_plain_text(&partial);
        assert!(!plain.contains("AUTHORNAME") && !plain.contains("OLDSECRET"));
        assert!(plain.contains("JSSECRET") && plain.contains("ATTACHEDSECRET"));
        assert!(!removed.iter().any(|r| r == "JavaScript" || r == "attachments"));

        assert!(sanitize_pdf(b"not a pdf", SanitizeOptions::default()).is_err());
    }

    #[test]
    fn sanitizes_inline_next_arrays_and_inline_file_attachment_annots() {
        let mut doc = Document::load_mem(&text_pdf(&["BT /F1 10 Tf 9 9 Td (SAFE) Tj ET"])).unwrap();
        let page = *doc.get_pages().values().next().unwrap();
        let inline_next_js = dictionary! {
            "Type" => "Annot",
            "Subtype" => "Link",
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "A" => dictionary! {
                "S" => "URI",
                "URI" => Object::string_literal("https://example.org"),
                "Next" => vec![Object::Dictionary(dictionary! {
                    "S" => "JavaScript",
                    "JS" => Object::string_literal("app.alert('INLINE_NEXT_JS')")
                })]
            }
        };
        let inline_attach = dictionary! {
            "Type" => "Annot",
            "Subtype" => "FileAttachment",
            "Rect" => vec![10.into(), 10.into(), 20.into(), 20.into()],
            "Contents" => Object::string_literal("INLINE_ATTACH_SECRET")
        };
        doc.get_dictionary_mut(page)
            .unwrap()
            .set("Annots", vec![Object::Dictionary(inline_next_js), Object::Dictionary(inline_attach)]);
        let mut input = Vec::new();
        doc.save_to(&mut input).unwrap();
        let (output, removed) = sanitize_pdf(&input, SanitizeOptions::default()).unwrap();
        let plain = all_plain_text(&output);
        assert!(!plain.contains("INLINE_NEXT_JS"), "inline /Next JS survived");
        assert!(!plain.contains("INLINE_ATTACH_SECRET"), "inline FileAttachment survived");
        assert!(removed.iter().any(|r| r == "JavaScript"));
        assert!(removed.iter().any(|r| r == "attachments"));
    }
}
