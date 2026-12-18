//! `off42`: one command line for Windows, Linux and macOS over the shared document cores and the
//! `suite42_app` services the apps use (PDF merge, page and text export, comparison, label sheets, codes,
//! signatures and stamps). No window system is involved.
//!
//! PDF text comes from `suite42_app::pdf::lopdf_text` on every platform, so the CLI behaves the same everywhere;
//! the Windows apps use PDFium for the same services.
use doc42_core::markup;
use doc42_core::rich::{Format as DocFormat, RichDocument};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use suite42_app::pdf::{comparison, images, lopdf_text::LOPDF, merge, page_export, text_export};
use suite42_app::platform::PdfText;
use suite42_app::{generator, production, LabelSource};
use xls42_core::Workbook;
use suite42_app::office::{self, DeckSource};

type Result<T> = std::result::Result<T, String>;

/// Print a line, ignoring a closed pipe (for example `off42 marks list | head`).
macro_rules! out {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

mod editor;
mod ocr;
mod suite_apps;

const USAGE: &str = "off42 — documents, spreadsheets, presentations, PDF, images, labels and marks

Usage:
  off42 convert IN OUT              convert within a family, PNG/JPEG to A4 PDF, slides to visual PDF
                                    (visible slides), documents to PDF as printed, sheets to plain-text PDF, or PDF to
                                    .txt/.rtf/.html/.docx
  off42 new OUT                     create a blank document, spreadsheet or presentation
  off42 field get IN INDEX [CELL]   read a paragraph, sheet cell or slide as JSON (zero-based INDEX)
  off42 field set IN OUT INDEX [CELL]   patch the field from a JSON object on stdin; e.g. {\"text\":\"New\"}
  off42 edit IN OUT                 apply one edit42 document or sheet command or a batch (JSON on stdin)
                                    new/set/edit create a new output file; set/edit keep the input format
                                    DOCX/ODT result IDs address OUT; refresh older IDs after structural edits.
                                    An object removed later in the same batch has a null output ID.
  off42 text IN                     print text (documents, sheets, slides, PDF)
  off42 ocr IMAGE                   recognize text in a single image using Apple Vision (macOS)
  off42 markup IN                   Markdown/HTML formatted view as JSON blocks, each character mapped to
                                    its exact source range (UTF-16 positions)
  off42 markup edit IN OUT          apply formatted-view commands (JSON object or array on stdin), e.g.
                                    {\"op\":\"replaceAll\",\"find\":\"a\",\"with\":\"b\"}; only the edited
                                    text changes in the file, its encoding is kept
  off42 info IN                     summary: kind, pages/sheets/slides, size
  off42 pdf merge OUT IN...         merge PDF files
  off42 pdf from-images OUT.pdf IMAGE...   create one A4 page per PNG or JPEG in argument order
  off42 pdf ocr IN.pdf OUT.pdf [--pages RANGE]   make scanned pages searchable using Apple Vision (macOS)
                                    pages with existing text are skipped, e.g. --pages 1,3-5
  off42 pdf extract IN PAGES OUT [--split]   copy pages, e.g. \"1,3-5\" (reverse: \"5-3\");
                                    --split writes one PDF per page into a ZIP
  off42 pdf compare OLD NEW         list words removed and added, page by page
  off42 barcode FORMAT VALUE OUT.png [--width MM]   FORMAT: qr, datamatrix, code128, aztec
  off42 labels OUT.pdf [--stock ID | --size WxH] [--gap X,Y] [--code FORMAT] [--copies N] [--first SLOT]
               (TEXT... | --from FILE | --artwork FILE)   artwork: one-page PDF, PNG or JPEG
                                    one label per line; with --code, \"text<TAB>code\"
  off42 labels stocks               list built-in label sheets
  off42 lbl templates [--lang ru]   LBL42 ready labels (home and warehouse/production shelves)
  off42 lbl new TEMPLATE OUT.lbl42 [--lang ru] [--diameter MM]   start a label from a template
  off42 lbl stocks [QUERY]          sheets by pack number, size (70x37) or labels per sheet, with analogs
  off42 lbl check IN.lbl42 [--data FILE]   every label checked: counts, sheets and problems as JSON
  off42 lbl out IN.lbl42 OUT [--data FILE] [--test] [--index N] [--dpi D]
                                    OUT .pdf: A4 sheets (roll target: one label per page; --test adds
                                    die-cut outlines for plain paper); .png/.svg: label N; .zpl .tspl
                                    .ezpl .sbpl .bin: label-printer file. --data takes CSV/TSV/XLSX/ODS
                                    with a header row as the list
  off42 marks list                  list product and conformity marks
  off42 marks render ID OUT.png [--width MM]
  off42 signature NAME OUT [--count N] [--form F] [--pen P] [--ink I] [--seed S]
  off42 stamp list
  off42 stamp TEMPLATE OUT [--ink I] [--set KEY=VALUE]... [--count N] [--seed S]
  off42 eml read IN.eml [--json] | compose OUT.eml ... | search DIR QUERY
  off42 com new [--slug NAME] [--audio] [--json] | link SLUG [--audio] | parse URL
  off42 cal list IN.ics [--json] | new OUT.ics ... | add IN.ics OUT.ics ...
  off42 not info IN.md [--json] | index DIR [--json] | tasks DIR [--open] | new OUT.md ...
  off42 formats | --help | --version

Families: documents doc42 docx rtf odt html md txt; sheets xls42 xlsx xls ods csv (xls and xls42 read-only);
slides pptx odp json; images png jpg tif gif webp bmp; pdf. OUT for signature/stamp is a file
name prefix: OUT-1.png, OUT-2.png... PDF merge, page extraction, image-to-PDF, PDF OCR and PDF text export
require a new output file.
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => {}
        Err(error) => {
            eprintln!("off42: {error}");
            std::process::exit(1);
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        [] | ["-h" | "--help" | "help"] => {
            out!("{}", USAGE.trim_end());
            Ok(())
        }
        ["--version" | "version"] => {
            out!("off42 {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["formats"] => {
            for (family, exts) in FAMILIES {
                out!("{family}\t{}", exts.join(" "));
            }
            Ok(())
        }
        ["new" | "field" | "edit", ..] => editor::run(&a),
        ["eml", rest @ ..] => suite_apps::run_eml(rest),
        ["com", rest @ ..] => suite_apps::run_com(rest),
        ["cal", rest @ ..] => suite_apps::run_cal(rest),
        ["not", rest @ ..] => suite_apps::run_not(rest),
        ["convert", input, output] => convert(Path::new(input), Path::new(output)),
        ["markup", "edit", input, output] => markup_edit(Path::new(input), Path::new(output)),
        ["markup", input] => markup_blocks(Path::new(input)),
        ["ocr", input] => {
            let text = ocr::recognize(Path::new(input))?;
            if !text.is_empty() {
                out!("{text}");
            }
            Ok(())
        }
        ["ocr", ..] => Err("Usage: off42 ocr IMAGE".into()),
        ["text", input] => {
            out!("{}", text(&mut load(Path::new(input))?)?);
            Ok(())
        }
        ["info", input] => {
            out!("{}", info(&load(Path::new(input))?)?);
            Ok(())
        }
        ["pdf", "from-images", output, inputs @ ..] => {
            let paths: Vec<&Path> = inputs.iter().map(Path::new).collect();
            images_to_pdf(&paths, Path::new(output))
        }
        ["pdf", "ocr", input, output, rest @ ..] => {
            let pages = match rest {
                [] => None,
                ["--pages", range] => Some(*range),
                _ => return Err("Usage: off42 pdf ocr IN.pdf OUT.pdf [--pages RANGE]".into()),
            };
            let output = Path::new(output);
            ocr::recognize_pdf(Path::new(input), output, pages)?;
            wrote(output)
        }
        ["pdf", "ocr", ..] => Err("Usage: off42 pdf ocr IN.pdf OUT.pdf [--pages RANGE]".into()),
        ["pdf", "merge", output, inputs @ ..] if !inputs.is_empty() => {
            let paths: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
            let worker = merge::Worker::start(paths, PathBuf::from(output))?;
            wait(|| worker.poll())?;
            wrote(Path::new(output))
        }
        ["pdf", "extract", input, pages, output, rest @ ..] if rest.iter().all(|a| *a == "--split") => {
            let doc = pdf42_core::PdfDocument::open_bytes(&read(Path::new(input))?)?;
            let indices = page_export::parse_pages(pages, doc.page_count())?;
            let worker =
                page_export::Worker::start(doc.prepare_page_extraction()?, indices, PathBuf::from(output), !rest.is_empty())?;
            wait(|| worker.poll())?;
            wrote(Path::new(output))
        }
        ["pdf", "compare", old, new] => compare(Path::new(old), Path::new(new)),
        ["barcode", format, value, output, rest @ ..] => {
            let width = option(rest, "--width")?.unwrap_or("40");
            let png = production::barcode_output(&[value.to_string(), format.to_string(), width.to_string()])?;
            write(Path::new(output), &png)
        }
        ["labels", "stocks"] => {
            for s in label42::Stock::catalog()? {
                out!("{}\t{}\t{}x{} mm\t{}x{} per sheet", s.id, s.name, s.width, s.height, s.columns, s.rows);
            }
            Ok(())
        }
        ["lbl", rest @ ..] => lbl(rest),
        ["labels", output, rest @ ..] => labels(Path::new(output), rest),
        ["marks", "list"] => {
            for m in label42::symbols() {
                out!("{}\t{}\t{}", m.id, m.category, m.title);
            }
            Ok(())
        }
        ["marks", "render", id, output, rest @ ..] => {
            if production::find_mark(id).is_none() {
                return Err(format!("unknown mark {id}; see `off42 marks list`"));
            }
            let width = option(rest, "--width")?.unwrap_or("30");
            let element = production::technical_element(&[id.to_string(), String::new(), width.to_string(), "no".into()])?;
            write(Path::new(output), &element.png()?)
        }
        ["signature", name, output, rest @ ..] => signature(name, output, rest),
        ["stamp", "list"] => {
            for t in marks42::seal::templates() {
                let fields: Vec<&str> = t.fields().iter().map(|f| f.key).collect();
                out!("{}\t{}\t{}\tfields: {}", t.id, t.category.title(), t.title(), fields.join(", "));
            }
            Ok(())
        }
        ["stamp", template, output, rest @ ..] => stamp(template, output, rest),
        _ => Err(format!("unrecognised command. Run `off42 --help`.\n\n{USAGE}")),
    }
}

const FAMILIES: [(&str, &[&str]); 5] = [
    ("document", &["doc42", "docx", "doc", "rtf", "odt", "epub", "html", "htm", "md", "markdown", "txt"]),
    ("sheet", &["xls42", "xlsx", "xls", "ods", "csv"]),
    ("slides", &["pptx", "odp", "json"]),
    ("image", &["png", "jpg", "jpeg", "tif", "tiff", "gif", "webp", "bmp"]),
    ("pdf", &["pdf"]),
];

fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

fn markup_session(path: &Path) -> Result<(markup::Session, markup::TextEncoding)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let kind = markup::Kind::from_extension(ext).ok_or_else(|| format!("{}: not a Markdown or HTML file", path.display()))?;
    let (text, encoding) = markup::decode(&read(path)?);
    Ok((markup::Session::new(kind, &text), encoding))
}

fn markup_blocks(path: &Path) -> Result<()> {
    let (session, _) = markup_session(path)?;
    out!("{}", serde_json::to_string_pretty(session.blocks()).map_err(|e| e.to_string())?);
    Ok(())
}

fn markup_edit(input: &Path, output: &Path) -> Result<()> {
    let mut json = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut json).map_err(|e| e.to_string())?;
    markup_apply(input, output, &json)
}

fn markup_apply(input: &Path, output: &Path, json: &str) -> Result<()> {
    let (mut session, encoding) = markup_session(input)?;
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("commands: {e}"))?;
    let list = match value {
        serde_json::Value::Array(items) => items,
        one => vec![one],
    };
    let mut replaced = 0;
    for (n, item) in list.into_iter().enumerate() {
        let command: markup::Command = serde_json::from_value(item).map_err(|e| format!("command {}: {e}", n + 1))?;
        let change = session.apply(&command).map_err(|e| format!("command {}: {e}", n + 1))?;
        replaced += change.count.unwrap_or(0);
    }
    write(output, &markup::encode(session.source(), encoding))?;
    if replaced > 0 {
        out!("replaced: {replaced}");
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    wrote(path)
}

fn wrote(path: &Path) -> Result<()> {
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    eprintln!("wrote {} ({size} bytes)", path.display());
    Ok(())
}

/// Run one of the apps' background workers to completion.
fn wait<T>(poll: impl Fn() -> Option<Result<T>>) -> Result<T> {
    loop {
        if let Some(result) = poll() {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn pdf_page_count(bytes: &[u8]) -> Result<usize> {
    Ok(pdf42_core::PdfDocument::open_bytes(bytes)?.page_count())
}

/// PDF text of every page, through the same text export service as PDF42.
fn pdf_text(bytes: &[u8]) -> Result<String> {
    let pages: Vec<usize> = (0..pdf_page_count(bytes)?).collect();
    let document = LOPDF.rich_text(bytes, &pages, &AtomicUsize::new(0), &AtomicBool::new(false))?;
    String::from_utf8(text_export::encode(&document, text_export::Output::Text)?).map_err(|e| e.to_string())
}

fn compare(old: &Path, new: &Path) -> Result<()> {
    let (progress, cancel) = (AtomicUsize::new(0), AtomicBool::new(false));
    let mut texts = Vec::new();
    for path in [old, new] {
        let bytes = read(path)?;
        texts.push(LOPDF.positioned(&bytes, pdf_page_count(&bytes)?, &progress, &cancel)?);
    }
    let changes = comparison::compare(&texts[0], &texts[1], &cancel)?;
    if changes.is_empty() {
        out!("No differences in the text");
    } else {
        out!("page\tremoved\tadded");
        for change in &changes {
            out!("{}\t{}\t{}", change.page + 1, change.removed_text(), change.added_text());
        }
    }
    Ok(())
}

/// A file opened by the core that owns its format.
enum Loaded {
    Document(RichDocument),
    Sheet(Workbook),
    Slides(ppt42_core::Presentation, Option<DeckSource>),
    Image(img42_core::ImageDocument),
    Pdf(Vec<u8>),
}

fn load(path: &Path) -> Result<Loaded> {
    let ext = extension(path);
    if let Ok(format) = edit42::document_format(&ext) {
        return RichDocument::decode(&read(path)?, format).map(Loaded::Document).map_err(|e| e.to_string());
    }
    let sheet = |r: std::result::Result<Workbook, xls42_core::Error>| r.map(Loaded::Sheet).map_err(|e| e.to_string());
    match ext.as_str() {
        "csv" | "xlsx" | "xls" | "ods" => Ok(Loaded::Sheet(office::spreadsheet_open(&read(path)?, &ext)?)),
        "xls42" => sheet(Workbook::open_project(path)),
        "pptx" | "odp" => {
            let (deck, source) = office::presentation_open(&read(path)?, &ext)?;
            Ok(Loaded::Slides(deck, Some(source)))
        }
        "json" => Ok(Loaded::Slides(ppt42_core::Presentation::open(path)?, None)),
        "png" | "jpg" | "jpeg" | "tif" | "tiff" | "gif" | "webp" | "bmp" => {
            img42_core::ImageDocument::open(path).map(Loaded::Image).map_err(|e| e.to_string())
        }
        "pdf" => {
            let bytes = read(path)?;
            pdf42_core::PdfDocument::open_bytes(&bytes)?;
            Ok(Loaded::Pdf(bytes))
        }
        _ => Err(format!("unsupported input type .{ext} (see `off42 formats`)")),
    }
}

fn sheet_text(book: &mut Workbook) -> Result<String> {
    let sheets = book.sheets();
    let mut out = String::new();
    for (index, (id, name)) in sheets.iter().enumerate() {
        book.select_sheet(*id).map_err(|e| e.to_string())?;
        if sheets.len() > 1 {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(&format!("== {name}\n"));
        }
        let cells = book.display_cells();
        let rows = cells.keys().map(|(r, _)| r + 1).max().unwrap_or(0);
        let cols = cells.keys().map(|(_, c)| c + 1).max().unwrap_or(0);
        for r in 0..rows {
            let line: Vec<&str> = (0..cols).map(|c| cells.get(&(r, c)).map_or("", String::as_str)).collect();
            out.push_str(line.join("\t").trim_end());
            out.push('\n');
        }
    }
    Ok(out)
}

fn text(loaded: &mut Loaded) -> Result<String> {
    Ok(match loaded {
        Loaded::Document(doc) => doc.editor_text().map_err(|e| e.to_string())?,
        Loaded::Sheet(book) => sheet_text(book)?,
        Loaded::Slides(deck, source) => deck
            .slides()
            .iter()
            .enumerate()
            .map(|(i, slide)| {
                let fields = office::slide_fields(slide, source.as_ref());
                format!("--- Slide {}: {}\n{}\n", i + 1, fields.title, fields.body)
            })
            .collect(),
        Loaded::Image(_) => return Err("For text in an image, use `off42 ocr IMAGE` on macOS".into()),
        Loaded::Pdf(bytes) => pdf_text(bytes)?,
    })
}

fn info(loaded: &Loaded) -> Result<String> {
    Ok(match loaded {
        Loaded::Document(doc) => {
            let text = doc.editor_text().map_err(|e| e.to_string())?;
            format!("document\nparagraphs: {}\ncharacters: {}", text.lines().count(), text.chars().count())
        }
        Loaded::Sheet(book) => {
            let names: Vec<String> = book.sheets().into_iter().map(|(_, n)| n).collect();
            format!("sheet\nsheets: {} ({})", names.len(), names.join(", "))
        }
        Loaded::Slides(deck, _) => format!("slides\nslides: {}", deck.slides().len()),
        Loaded::Image(image) => format!("image\nsize: {}x{}", image.width(), image.height()),
        Loaded::Pdf(bytes) => {
            let doc = pdf42_core::PdfDocument::open_bytes(bytes)?;
            format!("pdf\npages: {}\nbytes: {}", doc.page_count(), bytes.len())
        }
    })
}

fn images_to_pdf(inputs: &[&Path], output: &Path) -> Result<()> {
    images::export(inputs, output)?;
    wrote(output)
}

fn convert(input: &Path, output: &Path) -> Result<()> {
    let ext = extension(output);
    if ext == "pdf" && matches!(extension(input).as_str(), "png" | "jpg" | "jpeg") {
        return images_to_pdf(&[input], output);
    }
    let mut loaded = load(input)?;
    let title = input.file_stem().and_then(|s| s.to_str()).unwrap_or("off42");
    if let (Loaded::Document(doc), "pdf") = (&loaded, ext.as_str()) {
        // The printed pages: page setup, headers and footers, formatting, tables and pictures (doc42-core rich::pdf).
        let pdf = doc.pdf(&doc42_core::rich::PdfOptions::titled(title).with_now_local()).map_err(|e| e.to_string())?;
        return write(output, &pdf);
    }
    if ext == "pdf" && matches!(loaded, Loaded::Sheet(_)) {
        return write(output, &suite42_pdf_text::plain_text_pdf(title, &text(&mut loaded)?, 10.5)?);
    }
    let bytes = match (&loaded, ext.as_str()) {
        (Loaded::Pdf(bytes), "pdf") => bytes.clone(),
        (Loaded::Image(_), "pdf") => return Err("Image-to-PDF accepts PNG and JPEG files".into()),
        (Loaded::Document(doc), _) => {
            let format = edit42::document_format(&ext)?;
            let state = doc.state();
            // Unknown parts of the source package (themes, custom XML...) only survive in their own format.
            let keep_docx = matches!(format, DocFormat::Project | DocFormat::Docx);
            let keep_odt = matches!(format, DocFormat::Project | DocFormat::Odt);
            if (!keep_docx && !state.docx_parts.is_empty()) || (!keep_odt && !state.odt_parts.is_empty()) {
                eprintln!("note: package parts that .{ext} cannot hold were left out");
            }
            edit42::encode_document(doc, format, true)?
        }
        (Loaded::Sheet(book), "xls42") => book.project_bytes().map_err(|e| e.to_string())?,
        (Loaded::Sheet(book), _) => edit42::encode_workbook(book, &ext)?,
        (Loaded::Slides(deck, source), "pdf") => suite42_app::slides::pdf::export(deck, source.as_ref())?,
        (Loaded::Slides(deck, _), "json") => deck.save_snapshot()?.0,
        (Loaded::Slides(deck, source), _) => office::presentation_encode(deck, source.as_ref(), &ext)?,
        (Loaded::Image(image), _) => {
            let format = match ext.as_str() {
                "jpg" | "jpeg" => "jpeg",
                "tif" | "tiff" => "tiff",
                other => other,
            };
            image.save_snapshot_format(format).map_err(|e| e.to_string())?.0
        }
        (Loaded::Pdf(bytes), _) => {
            let format = match ext.as_str() {
                "txt" => text_export::Output::Text,
                "rtf" => text_export::Output::Rtf,
                "html" | "htm" => text_export::Output::Html,
                "docx" => text_export::Output::Docx,
                _ => return Err(format!("PDF cannot be converted to .{ext}; choose .txt, .rtf, .html or .docx")),
            };
            let pages = (0..pdf_page_count(bytes)?).collect();
            let worker = text_export::Worker::start(bytes.clone(), pages, output.to_path_buf(), format, &LOPDF)?;
            wait(|| worker.poll())?;
            return wrote(output);
        }
    };
    write(output, &bytes)
}

fn option<'a>(rest: &[&'a str], name: &str) -> Result<Option<&'a str>> {
    match rest.iter().position(|a| *a == name) {
        Some(i) => rest.get(i + 1).copied().map(Some).ok_or_else(|| format!("{name} needs a value")),
        None => Ok(None),
    }
}

fn options<'a>(rest: &[&'a str], name: &str) -> Vec<&'a str> {
    rest.windows(2).filter(|w| w[0] == name).map(|w| w[1]).collect()
}

/// Positional words that are neither options nor option values.
fn positional<'a>(rest: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip = false;
    for a in rest {
        if skip {
            skip = false;
        } else if a.starts_with("--") {
            skip = true;
        } else {
            out.push(*a);
        }
    }
    out
}

fn number(s: &str) -> Result<f64> {
    s.trim().parse().map_err(|_| format!("not a number: {s}"))
}

/// LBL42 documents (`label42::api`): the same requests the LBL42 windows send.
fn lbl(a: &[&str]) -> Result<()> {
    let call = |name: &str, request: serde_json::Value| -> Result<serde_json::Value> {
        let text = label42::api::call(name, &request.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    };
    let lang = |rest: &[&str]| -> Result<String> { Ok(option(rest, "--lang")?.unwrap_or("en").to_owned()) };
    let load = |path: &str, rest: &[&str]| -> Result<label42::LabelDocument> {
        let text = String::from_utf8(read(Path::new(path))?).map_err(|_| format!("{path} is not an LBL42 label"))?;
        let mut doc = label42::LabelDocument::from_json(&text)?;
        if let Some(data) = option(rest, "--data")? {
            doc.data = Some(label42::api::import_file(data, &read(Path::new(data))?, true)?);
            if doc.batch.mode == label42::design::Mode::Same {
                doc.batch.mode = label42::design::Mode::List;
            }
            doc.validate()?;
        }
        Ok(doc)
    };
    match a {
        ["templates", rest @ ..] => {
            for t in call("templates", serde_json::json!({"lang": lang(rest)?}))?.as_array().into_iter().flatten() {
                out!("{}\t{}\t{}\t{}x{} mm\t{}", t["id"].as_str().unwrap_or(""), t["shelf"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""), t["width"], t["height"], t["stock"].as_str().unwrap_or(""));
            }
            Ok(())
        }
        ["new", template, output, rest @ ..] => {
            let diameter = option(rest, "--diameter")?.map(number).transpose()?;
            let doc = label42::templates::template(template, &lang(rest)?, diameter)?;
            write(Path::new(output), doc.to_json().as_bytes())
        }
        ["stocks", query @ ..] => {
            for s in label42::api::stocks(&query.join(" "))? {
                out!("{}\t{}\t{}x{} mm\t{} per sheet", s["id"].as_str().unwrap_or(""), s["name"].as_str().unwrap_or(""), s["width"], s["height"], s["perSheet"]);
            }
            Ok(())
        }
        ["check", input, rest @ ..] => {
            let report = label42::check(&load(input, rest)?)?;
            out!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            Ok(())
        }
        ["out", input, output, rest @ ..] => {
            let doc = load(input, rest)?;
            let index: usize = option(rest, "--index")?.map(|v| v.parse().map_err(|_| "--index is a label number from 0")).transpose()?.unwrap_or(0);
            let bytes = match extension(Path::new(output)).as_str() {
                "pdf" if rest.contains(&"--test") => label42::output::sheet_pdf(&doc, true)?,
                "pdf" if doc.output.target == label42::design::Target::Roll => label42::output::roll_pdf(&doc)?,
                "pdf" => label42::output::sheet_pdf(&doc, false)?,
                "png" => label42::output::label_png(&doc, index, option(rest, "--dpi")?.map(number).transpose()?.unwrap_or(300.0))?,
                "svg" => label42::output::label_svg(&doc, index)?.into_bytes(),
                "zpl" | "tspl" | "ezpl" | "sbpl" | "bin" => {
                    let (bytes, ext) = label42::output::printer_file(&doc)?;
                    if ext != extension(Path::new(output)) {
                        return Err(format!("the label printer {} takes .{ext} files", doc.output.printer));
                    }
                    bytes
                }
                other => return Err(format!("cannot write .{other} labels; use pdf, png, svg or a printer file")),
            };
            write(Path::new(output), &bytes)
        }
        _ => Err("usage: off42 lbl templates | new | stocks | check | out (see off42 --help)".into()),
    }
}

fn labels(output: &Path, rest: &[&str]) -> Result<()> {
    let code = option(rest, "--code")?;
    let copies = option(rest, "--copies")?.unwrap_or("1");
    let first = option(rest, "--first")?.unwrap_or("1");
    // Stock and size as the apps' Create Label Sheet dialog takes them.
    let stock = match option(rest, "--stock")? {
        Some(id) => id.to_owned(),
        None => {
            let size = option(rest, "--size")?.unwrap_or("70x37");
            let (w, h) = size.split_once(['x', 'X']).ok_or("--size is WIDTHxHEIGHT in mm")?;
            let gap = option(rest, "--gap")?.unwrap_or("0,0");
            let (gx, gy) = gap.split_once(',').ok_or("--gap is X,Y in mm")?;
            format!("{}, {}, {}, {}", number(w)?, number(h)?, number(gx)?, number(gy)?)
        }
    };
    let print = format!("{copies}, {first}");
    if let Some(file) = option(rest, "--artwork")? {
        let bytes = read(Path::new(file))?;
        let source = match extension(Path::new(file)).as_str() {
            "pdf" => LabelSource::PdfArtwork { bytes, region: None },
            "png" | "jpg" | "jpeg" => {
                let image = img42_core::ImageDocument::open(Path::new(file)).map_err(|e| e.to_string())?;
                // Pictures are placed at 300 dpi.
                let points = |pixels: u32| f64::from(pixels) * 72.0 / 300.0;
                LabelSource::PictureArtwork {
                    bytes,
                    width_points: points(image.width()),
                    height_points: points(image.height()),
                }
            }
            other => return Err(format!("artwork must be PDF, PNG or JPEG, not .{other}")),
        };
        return write(output, &production::sheet_output(&source, &[String::new(), stock, print])?);
    }
    let lines: Vec<String> = match option(rest, "--from")? {
        Some(file) => String::from_utf8(read(Path::new(file))?)
            .map_err(|_| "label file must be UTF-8".to_string())?
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect(),
        None => positional(rest).into_iter().map(str::to_owned).collect(),
    };
    if lines.is_empty() {
        return Err("give label texts, --from FILE or --artwork FILE".into());
    }
    // One row per label: text, then the code (the text itself when no tab gives one).
    let rows: Vec<(usize, Vec<String>)> = lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let values = match (code, line.split_once('\t')) {
                (Some(_), Some((text, value))) => vec![text.to_owned(), value.to_owned()],
                (Some(_), None) => vec![line.clone(), line],
                (None, _) => vec![line.replace('\t', " ")],
            };
            (i + 1, values)
        })
        .collect();
    let fields = [
        "1".to_owned(),
        if code.is_some() { "2, 0, 0" } else { "0, 0, 0" }.to_owned(),
        code.unwrap_or("QR").to_owned(),
        stock,
        print,
    ];
    write(output, &production::sheet_output(&LabelSource::Rows(rows), &fields)?)
}

/// The title in `all` that starts with `value` (any case), or the first one.
fn pick(all: Vec<String>, value: Option<&str>, what: &str) -> Result<String> {
    let Some(value) = value else { return Ok(all[0].clone()) };
    let wanted = value.trim().to_lowercase();
    all.iter().find(|title| title.to_lowercase().starts_with(&wanted)).cloned().ok_or_else(|| {
        format!("unknown {what} {value:?}; choose one of: {}", all.join(", "))
    })
}

fn rng(rest: &[&str]) -> Result<marks42::SeededRandom> {
    let seed = match option(rest, "--seed")? {
        Some(s) => s.parse().map_err(|_| "bad --seed".to_string())?,
        None => marks42::SeededRandom::fresh_seed(),
    };
    Ok(marks42::SeededRandom::new(seed))
}

fn count(rest: &[&str]) -> Result<usize> {
    let n: usize = option(rest, "--count")?.map_or(Ok(3), |c| c.parse().map_err(|_| "bad --count".to_string()))?;
    if !(1..=20).contains(&n) {
        return Err("--count is 1 to 20".into());
    }
    Ok(n)
}

fn write_variants(output: &str, images: &[image::RgbaImage]) -> Result<()> {
    for (i, image) in images.iter().enumerate() {
        write(Path::new(&format!("{output}-{}.png", i + 1)), &marks42::png(image)?)?;
    }
    Ok(())
}

fn signature(name: &str, output: &str, rest: &[&str]) -> Result<()> {
    let request = generator::SignatureRequest::parse(&[
        name.to_owned(),
        pick(generator::form_titles(), option(rest, "--form")?, "form")?,
        pick(generator::pen_titles(), option(rest, "--pen")?, "pen")?,
        pick(generator::ink_titles(), option(rest, "--ink")?, "ink")?,
    ])?;
    write_variants(output, &request.variants(count(rest)?, &mut rng(rest)?)?)
}

fn stamp(template: &str, output: &str, rest: &[&str]) -> Result<()> {
    let template = generator::stamp_template(template, "en")
        .map_err(|_| format!("unknown stamp {template}; see `off42 stamp list`"))?;
    let mut values: Vec<String> = template.fields().iter().map(|f| f.example.to_owned()).collect();
    for pair in options(rest, "--set") {
        let (key, value) = pair.split_once('=').ok_or("--set is KEY=VALUE")?;
        let index = template
            .fields()
            .iter()
            .position(|f| f.key == key)
            .ok_or_else(|| format!("stamp {} has no field {key}", template.id))?;
        values[index] = value.replace("\\n", "\n");
    }
    let ink = match option(rest, "--ink")? {
        Some(ink) => pick(generator::ink_titles(), Some(ink), "ink")?,
        None => generator::OWN_INK.to_owned(),
    };
    let spec = generator::stamp_spec(template, &ink, &values)?;
    write_variants(output, &generator::stamp_impressions(&spec, count(rest)?, &mut rng(rest)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_ok(args: &[&str]) {
        run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{args:?}: {e}"));
    }

    #[test]
    fn converts_documents_sheets_and_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        std::fs::write(p("a.md"), "# Title\n\nHello *off42*.\n").unwrap();
        run_ok(&["convert", &p("a.md"), &p("a.docx")]);
        run_ok(&["convert", &p("a.docx"), &p("a.odt")]);
        run_ok(&["convert", &p("a.odt"), &p("a.pdf")]);
        assert!(text(&mut load(Path::new(&p("a.pdf"))).unwrap()).unwrap().contains("Hello off42"));
        // Documents print as laid out: the page setup of the document and its formatting.
        let pdf = lopdf::Document::load(p("a.pdf")).unwrap();
        let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
        let media: Vec<f32> = page.get(b"MediaBox").unwrap().as_array().unwrap().iter().map(|v| v.as_float().unwrap()).collect();
        assert!((media[2] - 595.3).abs() < 0.1 && (media[3] - 841.9).abs() < 0.1, "A4 page setup: {media:?}");
        assert!(pdf.objects.values().filter_map(|o| o.as_dict().ok()).any(|d| d.get(b"FontFile2").is_ok()), "embedded font");
        std::fs::write(p("s.csv"), "name,value\nx,=6*7\n").unwrap();
        run_ok(&["convert", &p("s.csv"), &p("s.xlsx")]);
        run_ok(&["convert", &p("s.xlsx"), &p("s.ods")]);
        assert!(text(&mut load(Path::new(&p("s.ods"))).unwrap()).unwrap().contains("42"));
        run_ok(&["pdf", "merge", &p("m.pdf"), &p("a.pdf"), &p("a.pdf")]);
        run_ok(&["pdf", "extract", &p("m.pdf"), "2", &p("e.pdf")]);
        assert!(info(&load(Path::new(&p("e.pdf"))).unwrap()).unwrap().contains("pages: 1"));
    }

    #[test]
    fn markup_edits_change_only_edited_text() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        let md = "---\ntitle: x\n---\n# Title\n\nFirst   para_graph.\n\n* one\n* two\n\n<!-- c -->\n[r]: http://x\n";
        std::fs::write(p("a.md"), md).unwrap();
        markup_apply(&p("a.md"), &p("b.md"), r#"[{"op":"replaceAll","find":"two","with":"2 * 3"},{"op":"replaceAll","find":"First","with":"Opening"}]"#).unwrap();
        assert_eq!(std::fs::read_to_string(p("b.md")).unwrap(), md.replace("* two", "* 2 \\* 3").replace("First", "Opening"));
        // Windows-1251 HTML keeps its encoding.
        let html = markup::encode("<p>Привет, мир</p>\n", markup::TextEncoding::Windows1251);
        assert!(std::str::from_utf8(&html).is_err());
        std::fs::write(p("a.htm"), &html).unwrap();
        markup_apply(&p("a.htm"), &p("b.htm"), r#"{"op":"replaceAll","find":"мир","with":"всем"}"#).unwrap();
        let written = std::fs::read(p("b.htm")).unwrap();
        assert_eq!(written, markup::encode("<p>Привет, всем</p>\n", markup::TextEncoding::Windows1251));
        assert!(markup_apply(&p("a.md"), &p("c.md"), r#"{"op":"bogus"}"#).is_err());
    }

    #[test]
    fn lbl_templates_data_and_every_output() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        run_ok(&["lbl", "new", "stock-items", &p("s.lbl42"), "--lang", "ru"]);
        std::fs::write(p("list.csv"), "Артикул;Наименование;Количество\n000742;Винт;2\n000743;Шайба;1\n").unwrap();
        run_ok(&["lbl", "out", &p("s.lbl42"), &p("s.pdf"), "--data", &p("list.csv")]);
        let pdf = lopdf::Document::load(p("s.pdf")).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        run_ok(&["lbl", "out", &p("s.lbl42"), &p("test.pdf"), "--test"]);
        run_ok(&["lbl", "out", &p("s.lbl42"), &p("one.png"), "--index", "2", "--dpi", "200"]);
        run_ok(&["lbl", "out", &p("s.lbl42"), &p("one.svg")]);
        assert!(std::fs::read_to_string(p("one.svg")).unwrap().starts_with("<svg"));
        run_ok(&["lbl", "new", "location", &p("l.lbl42")]);
        run_ok(&["lbl", "out", &p("l.lbl42"), &p("l.zpl")]);
        assert_eq!(std::fs::read_to_string(p("l.zpl")).unwrap().matches("^XA").count(), 3);
        assert!(run(&["lbl".into(), "out".into(), p("l.lbl42"), p("l.tspl")]).is_err(), "Zebra takes ZPL");
        run_ok(&["lbl", "new", "cable-flag", &p("c.lbl42"), "--diameter", "6"]);
        run_ok(&["lbl", "check", &p("c.lbl42")]);
        run_ok(&["lbl", "stocks", "70x37"]);
        run_ok(&["lbl", "templates", "--lang", "ru"]);
    }

    #[test]
    fn makes_codes_labels_marks_signatures_and_stamps() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        run_ok(&["barcode", "qr", "https://example.com", &p("q.png")]);
        run_ok(&["labels", &p("l.pdf"), "--size", "70x50", "--code", "qr", "A-1", "A-2"]);
        let mark = label42::symbols()[0].id;
        run_ok(&["marks", "render", mark, &p("m.png")]);
        run_ok(&["signature", "Ann Lee", &p("sig"), "--count", "2", "--seed", "1"]);
        let stamp = marks42::seal::templates()[0].id;
        run_ok(&["stamp", stamp, &p("st"), "--count", "1", "--seed", "2"]);
        for f in ["q.png", "l.pdf", "m.png", "sig-1.png", "sig-2.png", "st-1.png"] {
            assert!(std::fs::metadata(p(f)).unwrap().len() > 100, "{f}");
        }
    }

    #[test]
    fn converts_slides() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        std::fs::write(p("d.json"), ppt42_core::Presentation::new().save_snapshot().unwrap().0).unwrap();
        run_ok(&["convert", &p("d.json"), &p("d.pptx")]);
        run_ok(&["convert", &p("d.pptx"), &p("d.odp")]);
        run_ok(&["convert", &p("d.odp"), &p("d.pdf")]);
        assert!(info(&load(Path::new(&p("d.pptx"))).unwrap()).unwrap().contains("slides: 1"));
    }

    #[test]
    fn exports_compares_and_splits_pdf_through_the_shared_services() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        std::fs::write(p("a.txt"), "Alpha beta\u{c}Gamma delta\n").unwrap();
        std::fs::write(p("b.txt"), "Alpha beta\u{c}Gamma epsilon\n").unwrap();
        run_ok(&["convert", &p("a.txt"), &p("a.pdf")]);
        run_ok(&["convert", &p("b.txt"), &p("b.pdf")]);
        assert!(info(&load(Path::new(&p("a.pdf"))).unwrap()).unwrap().contains("pages: 2"));
        run_ok(&["convert", &p("a.pdf"), &p("a.docx")]);
        let text = text(&mut load(Path::new(&p("a.docx"))).unwrap()).unwrap();
        assert!(text.contains("Alpha beta") && text.contains("Gamma delta"), "{text}");
        assert!(run(&["convert".into(), p("a.pdf"), p("a.docx")]).is_err(), "text export must not replace a file");
        run_ok(&["pdf", "compare", &p("a.pdf"), &p("b.pdf")]);
        run_ok(&["pdf", "extract", &p("a.pdf"), "2-1", &p("pages.zip"), "--split"]);
        assert!(std::fs::metadata(p("pages.zip")).unwrap().len() > 100);
        assert!(run(&["pdf".into(), "extract".into(), p("a.pdf"), "3".into(), p("x.pdf")]).is_err());
        run_ok(&["pdf", "extract", &p("a.pdf"), "1", &p("one.pdf")]);
        run_ok(&["labels", &p("art.pdf"), "--artwork", &p("one.pdf"), "--stock", &label42::Stock::catalog().unwrap()[0].id]);
        assert!(info(&load(Path::new(&p("art.pdf"))).unwrap()).unwrap().contains("pages: 1"));
    }
}
