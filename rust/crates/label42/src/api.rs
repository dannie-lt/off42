//! The JSON interface every LBL42 window uses (macOS through the C bridge, the browser through WebAssembly,
//! Windows/Linux directly): `call(name, request JSON) -> response JSON`. Files go in and out as base64.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::design::{DataTable, LabelDocument, MAX_CELL, MAX_COLUMNS, MAX_ROWS};
use crate::{batch, output, printers, templates, Stock};

/// `Ok` carries the response; `Err` is a message for the person.
pub fn call(name: &str, request: &str) -> Result<String, String> {
    let request: Value = if request.trim().is_empty() { json!({}) } else { serde_json::from_str(request).map_err(|e| format!("Bad request: {e}"))? };
    let doc = || -> Result<LabelDocument, String> {
        let value = request.get("document").ok_or("The request has no document.")?;
        let doc = LabelDocument::deserialize(value).map_err(|e| format!("This is not an LBL42 label: {e}"))?;
        doc.validate()?;
        Ok(doc)
    };
    let lang = request.get("lang").and_then(Value::as_str).unwrap_or("en").to_owned();
    let index = request.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
    let response = match name {
        "stocks" => json!(stocks(request.get("query").and_then(Value::as_str).unwrap_or(""))?),
        "stock" => {
            let id = request.get("id").and_then(Value::as_str).ok_or("Which sheet?")?;
            let s = Stock::catalog()?.iter().find(|s| s.id == id).ok_or("This sheet is not in the catalogue.")?;
            json!({"stock": s, "analogs": analogs(s)?})
        }
        "printers" => json!(printers::printers()),
        "templates" => json!(templates::templates(&lang)),
        "template" => {
            let id = request.get("id").and_then(Value::as_str).ok_or("Which template?")?;
            let diameter = request.get("diameter").and_then(Value::as_f64);
            json!(templates::template(id, &lang, diameter)?)
        }
        // Layouts of one template for a sheet (`stock`) or a roll label (`width`, `height`, `shape`, `printer`) that
        // pass every check, best first. Measured with the fonts loaded now: the browser loads `neededFonts` and asks
        // again for exact results.
        "variants" => {
            let id = request.get("id").and_then(Value::as_str).ok_or("Which template?")?;
            let placement = templates::Placement::deserialize(&request).map_err(|e| format!("Bad request: {e}"))?;
            let variants = templates::variants(id, &lang, &placement)?;
            json!({"variants": variants, "neededFonts": needed_fonts(variants.iter().map(|v| &v.document))})
        }
        // The gallery for one sheet or roll size: every template with the layouts that fit it (empty when none does).
        "gallery" => {
            let placement = templates::Placement::deserialize(&request).map_err(|e| format!("Bad request: {e}"))?;
            let mut docs = vec![];
            let mut out = vec![];
            for info in templates::templates(&lang) {
                let variants = templates::variants(info.id, &lang, &placement)?;
                docs.extend(variants.iter().map(|v| v.document.clone()));
                out.push(json!({"template": info, "variants": variants}));
            }
            json!({"templates": out, "neededFonts": needed_fonts(docs.iter())})
        }
        "classes" => json!(crate::showcase::Class::ALL),
        "symbols" => json!(crate::symbols()
            .iter()
            .map(|s| json!({"id": s.id, "name": s.name_in(&lang), "category": s.category_in(&lang), "unverified": s.unverified}))
            .collect::<Vec<_>>()),
        "symbolSvg" => {
            let id = request.get("id").and_then(Value::as_str).ok_or("Which mark?")?;
            json!(crate::symbols().iter().find(|s| s.id == id).ok_or("Unknown mark.")?.svg)
        }
        "fonts" => json!(crate::fonts::fonts()
            .iter()
            .map(|f| json!({"id": f.id, "name": f.name, "category": f.category, "bold": f.bold,
                            "loaded": crate::fonts::is_loaded(f.id), "files": crate::fonts::files(f.id)}))
            .collect::<Vec<_>>()),
        // Fonts the document uses that this build has not loaded yet, with the files to fetch.
        "neededFonts" => json!(crate::fonts::needed(&doc()?)
            .into_iter()
            .map(|id| json!({"id": id, "files": crate::fonts::files(id)}))
            .collect::<Vec<_>>()),
        "registerFont" => {
            let id = request.get("id").and_then(Value::as_str).ok_or("Which font?")?;
            let bytes = |key: &str| -> Result<Option<Vec<u8>>, String> {
                request.get(key).and_then(Value::as_str).map(|b| STANDARD.decode(b.trim()).map_err(|_| "The font data is damaged.".to_string())).transpose()
            };
            crate::fonts::register(id, bytes("regular")?.ok_or("The request has no font data.")?, bytes("bold")?)?;
            json!({"ok": true})
        }
        // Scripts in the document's text that no loaded or system font covers, with the Noto file to fetch for each
        // (the browser build has no system fonts; it fetches the file and calls `registerScriptFont`).
        "neededScripts" => json!(crate::scripts::needed(&doc()?)
            .into_iter()
            .map(|s| json!({"id": s.id, "name": s.name, "file": s.web}))
            .collect::<Vec<_>>()),
        "registerScriptFont" => {
            let id = request.get("script").and_then(Value::as_str).ok_or("Which script?")?;
            let data = request.get("data").and_then(Value::as_str).ok_or("The request has no font data.")?;
            crate::scripts::register(id, STANDARD.decode(data.trim()).map_err(|_| "The font data is damaged.".to_string())?)?;
            json!({"ok": true})
        }
        "palettes" => json!(crate::palettes::PALETTES),
        "iconCategories" => json!(crate::icons::categories()
            .iter()
            .map(|c| json!({"id": c.id, "name": if lang == "ru" { &c.ru } else { &c.en }}))
            .collect::<Vec<_>>()),
        "icons" => {
            let query = request.get("query").and_then(Value::as_str).unwrap_or("");
            let category = request.get("category").and_then(Value::as_str).filter(|c| !c.is_empty());
            json!(crate::icons::search(query, category)
                .into_iter()
                .take(1000)
                .map(|i| json!({"id": i.id, "name": if lang == "ru" { &i.ru } else { &i.en }, "categories": i.categories}))
                .collect::<Vec<_>>())
        }
        "iconSvg" => {
            let id = request.get("id").and_then(Value::as_str).ok_or("Which icon?")?;
            let color = request.get("color").and_then(Value::as_str).filter(|c| crate::design::parse_color(c).is_some()).unwrap_or("#000000");
            json!(crate::icons::svg(id, color).ok_or("Unknown icon.")?)
        }
        "formats" => json!(crate::Format::ALL.iter().map(|f| json!({"id": f.id(), "name": f.name(), "linear": f.is_linear()})).collect::<Vec<_>>()),
        "validate" => {
            doc()?;
            json!({"ok": true})
        }
        "check" => json!(batch::check(&doc()?)?),
        "labelSvg" => json!(output::label_svg(&doc()?, index)?),
        "labelPng" => {
            let dpi = request.get("dpi").and_then(Value::as_f64).unwrap_or(300.0);
            json!(STANDARD.encode(output::label_png(&doc()?, index, dpi)?))
        }
        "labelPdf" => json!(STANDARD.encode(output::label_pdf(&doc()?, index)?)),
        "sheetPreview" => json!(output::sheet_preview(&doc()?, index)?),
        "sheetPng" | "sheetPreviewPng" => {
            let width = u32::try_from(request.get("width").and_then(Value::as_u64).unwrap_or(1000))
                .map_err(|_| "Choose a width of 100–4000 pixels.")?;
            if name == "sheetPng" {
                json!(STANDARD.encode(output::sheet_png(&doc()?, index, width)?))
            } else {
                let (mut preview, png) = output::sheet_preview_png(&doc()?, index, width)?;
                // The native viewer uses the bitmap, so do not send the SVG as well.
                preview.svg = String::new();
                json!({"preview": preview, "png": STANDARD.encode(png)})
            }
        }
        "sheetPdf" => {
            let test = request.get("test").and_then(Value::as_bool).unwrap_or(false);
            json!(STANDARD.encode(output::sheet_pdf(&doc()?, test)?))
        }
        "rollPdf" => json!(STANDARD.encode(output::roll_pdf(&doc()?)?)),
        "printerFile" => {
            let (bytes, extension) = output::printer_file(&doc()?)?;
            json!({"data": STANDARD.encode(bytes), "extension": extension})
        }
        "import" => {
            #[derive(Deserialize)]
            struct Import {
                #[serde(default)]
                name: String,
                #[serde(default)]
                data: Option<String>,
                #[serde(default)]
                text: Option<String>,
                #[serde(default = "yes")]
                header: bool,
            }
            fn yes() -> bool {
                true
            }
            let r = Import::deserialize(&request).map_err(|e| format!("Bad import request: {e}"))?;
            let table = match (r.text, r.data) {
                (Some(text), _) => import_text(&text, r.header)?,
                (None, Some(data)) => {
                    let bytes = STANDARD.decode(data.trim()).map_err(|_| "The file data is damaged.")?;
                    import_file(&r.name, &bytes, r.header)?
                }
                _ => return Err("Nothing to import.".into()),
            };
            json!(table)
        }
        "applyPalette" => {
            let mut d = doc()?;
            let id = request.get("palette").and_then(Value::as_str).ok_or("Which palette?")?;
            let palette = crate::palettes::find(id).ok_or("Unknown palette.")?;
            crate::palettes::apply(&mut d, palette, request.get("fonts").and_then(Value::as_bool).unwrap_or(true));
            d.validate()?;
            json!(d)
        }
        "arrange" | "group" | "ungroup" | "withGroups" => {
            let mut d = doc()?;
            let ids: Vec<String> = serde_json::from_value(request.get("ids").cloned().unwrap_or(json!([]))).map_err(|e| format!("Bad ids: {e}"))?;
            let changed = match name {
                "arrange" => {
                    let order = serde_json::from_value(request.get("order").cloned().ok_or("Which order?")?).map_err(|e| format!("Bad order: {e}"))?;
                    crate::arrange::reorder(&mut d, &ids, order)
                }
                "group" => crate::arrange::group(&mut d, &ids).is_some(),
                "ungroup" => crate::arrange::ungroup(&mut d, &ids),
                _ => return Ok(json!(crate::arrange::with_groups(&d, &ids)).to_string()),
            };
            json!({"changed": changed, "document": d})
        }
        "new" => {
            let width = request.get("width").and_then(Value::as_f64).unwrap_or(70.0);
            let height = request.get("height").and_then(Value::as_f64).unwrap_or(37.0);
            let doc = LabelDocument::new(width, height);
            doc.validate()?;
            json!(doc)
        }
        _ => return Err(format!("Unknown request {name}.")),
    };
    Ok(response.to_string())
}

fn needed_fonts<'a>(docs: impl Iterator<Item = &'a LabelDocument>) -> Vec<Value> {
    let mut ids: Vec<&'static str> = vec![];
    for d in docs {
        for id in crate::fonts::needed(d) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids.into_iter().map(|id| json!({"id": id, "files": crate::fonts::files(id)})).collect()
}

/// Catalogue sheets matching a pack number or size ("L7160", "01284", "70x37", "24"); all when empty.
pub fn stocks(query: &str) -> Result<Vec<Value>, String> {
    let q = query.trim().to_lowercase();
    let digits: String = q.chars().filter(char::is_ascii_alphanumeric).collect();
    let size = parse_size(&q);
    let count: Option<usize> = q.parse().ok();
    Ok(Stock::catalog()?
        .iter()
        .filter(|s| {
            if q.is_empty() {
                return true;
            }
            let key: String = format!("{} {}", s.id, s.name).to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
            (digits.len() >= 3 && key.contains(&digits))
                || size.is_some_and(|(w, h)| (s.width - w).abs() < 1.0 && (s.height - h).abs() < 1.0)
                || count == Some(s.columns * s.rows)
        })
        .map(|s| {
            json!({"id": s.id, "name": s.name, "width": s.width, "height": s.height, "columns": s.columns, "rows": s.rows,
                   "perSheet": s.columns * s.rows, "shape": s.shape})
        })
        .collect())
}

fn parse_size(q: &str) -> Option<(f64, f64)> {
    let q = q.replace(['×', 'х', '*'], "x").replace(',', ".");
    let (a, b) = q.split_once('x')?;
    let num = |s: &str| s.trim().trim_end_matches("mm").trim_end_matches("мм").trim().parse::<f64>().ok();
    Some((num(a)?, num(b)?))
}

/// Sheets with the same die-cut (sizes, grid and margins within 0.5 mm): what else to buy.
pub fn analogs(stock: &Stock) -> Result<Vec<Value>, String> {
    let close = |a: f64, b: f64| (a - b).abs() <= 0.5;
    Ok(Stock::catalog()?
        .iter()
        .filter(|s| {
            s.id != stock.id
                && s.columns == stock.columns
                && s.rows == stock.rows
                && s.shape == stock.shape
                && close(s.width, stock.width)
                && close(s.height, stock.height)
                && close(s.margin_left, stock.margin_left)
                && close(s.margin_top, stock.margin_top)
                && close(s.gap_x, stock.gap_x)
                && close(s.gap_y, stock.gap_y)
        })
        .map(|s| json!({"id": s.id, "name": s.name}))
        .collect())
}

/// Pasted or CSV/TSV text. The separator is the one that splits the first line most (tab, semicolon, comma).
/// Cells stay exactly as written: `000742` stays `000742`.
pub fn import_text(text: &str, header: bool) -> Result<DataTable, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or("");
    let delimiter = [b'\t', b';', b','].into_iter().max_by_key(|d| first.bytes().filter(|b| b == d).count()).unwrap_or(b',');
    let mut reader = csv::ReaderBuilder::new().delimiter(delimiter).has_headers(false).flexible(true).from_reader(text.as_bytes());
    let mut grid = vec![];
    for record in reader.records() {
        let record = record.map_err(|e| format!("Line {}: {e}", grid.len() + 1))?;
        grid.push(record.iter().map(str::to_owned).collect::<Vec<_>>());
        if grid.len() > MAX_ROWS + 1 {
            return Err(format!("Use at most {MAX_ROWS} rows."));
        }
    }
    table(grid, header, 1.., String::new())
}

/// A CSV/TSV/TXT file (UTF-8 or Windows-1251) or a spreadsheet (XLSX, XLS, ODS: the first sheet's displayed values).
pub fn import_file(name: &str, bytes: &[u8], header: bool) -> Result<DataTable, String> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "xlsx" | "xlsm" | "xls" | "ods" => {
            let book = xls42_core::Workbook::from_office_bytes(bytes, &ext).map_err(|e| format!("Cannot read {name}: {e}"))?;
            let cells = book.display_cells();
            let rows = cells.keys().map(|k| k.0).max().map_or(0, |r| r + 1);
            let cols = cells.keys().map(|k| k.1).max().map_or(0, |c| c + 1);
            if rows > MAX_ROWS + 1 || cols > MAX_COLUMNS {
                return Err(format!("Use at most {MAX_ROWS} rows and {MAX_COLUMNS} columns."));
            }
            let mut grid = vec![vec![String::new(); cols]; rows];
            for ((r, c), v) in cells {
                grid[r][c] = v;
            }
            let sheet = book.sheets().into_iter().find(|s| s.0 == book.active_sheet()).map(|s| s.1).unwrap_or_default();
            // Spreadsheet rows are numbered from 1.
            let numbers = 1..;
            table(grid, header, numbers, format!("{name} — {sheet}"))
        }
        _ => {
            let text = match std::str::from_utf8(bytes) {
                Ok(t) => t.to_owned(),
                Err(_) => encoding_rs::WINDOWS_1251.decode(bytes).0.into_owned(),
            };
            let mut t = import_text(&text, header)?;
            t.source = name.to_owned();
            Ok(t)
        }
    }
}

/// Rows without trailing empty rows/columns; headers from the first row or "Column 1…". `numbers` yields the
/// source number of each grid row.
fn table(mut grid: Vec<Vec<String>>, header: bool, numbers: std::ops::RangeFrom<usize>, source: String) -> Result<DataTable, String> {
    let mut numbers: Vec<usize> = numbers.take(grid.len()).collect();
    while grid.last().is_some_and(|r| r.iter().all(|c| c.trim().is_empty())) {
        grid.pop();
        numbers.pop();
    }
    let width = grid.iter().map(|r| r.iter().rposition(|c| !c.trim().is_empty()).map_or(0, |i| i + 1)).max().unwrap_or(0);
    if width == 0 {
        return Err("The table is empty.".into());
    }
    if width > MAX_COLUMNS {
        return Err(format!("Use at most {MAX_COLUMNS} columns."));
    }
    for row in &mut grid {
        row.resize(width, String::new());
        if row.iter().any(|c| c.len() > MAX_CELL) {
            return Err("A cell is longer than 4096 bytes.".into());
        }
    }
    let headers = if header {
        numbers.remove(0);
        let mut seen = std::collections::HashSet::new();
        grid.remove(0)
            .into_iter()
            .enumerate()
            .map(|(i, h)| {
                let h = h.trim().replace(['{', '}'], "");
                let mut name = if h.is_empty() { format!("Column {}", i + 1) } else { h };
                while !seen.insert(name.clone()) {
                    name.push('′');
                }
                name
            })
            .collect()
    } else {
        (1..=width).map(|i| format!("Column {i}")).collect()
    };
    // Empty rows in the middle stay: they keep row numbers meaningful, and the check reports their empty values.
    if grid.len() > MAX_ROWS {
        return Err(format!("Use at most {MAX_ROWS} rows."));
    }
    Ok(DataTable { headers, rows: grid, row_numbers: numbers, source })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_keeps_cells_and_row_numbers() {
        let t = import_text("Артикул;Наименование;Кол-во\n000742;Винт М4;3\n000743;\"Шайба; 4 мм\";2\n\n", true).unwrap();
        assert_eq!(t.headers, ["Артикул", "Наименование", "Кол-во"]);
        assert_eq!(t.rows[0][0], "000742");
        assert_eq!(t.rows[1][1], "Шайба; 4 мм");
        assert_eq!(t.row_numbers, [2, 3]);
        let tsv = import_text("a\tb\n1\t2", false).unwrap();
        assert_eq!(tsv.headers, ["Column 1", "Column 2"]);
        assert_eq!(tsv.rows.len(), 2);
        let cp1251 = encoding_rs::WINDOWS_1251.encode("Имя\nАнна\n").0;
        assert_eq!(import_file("list.csv", &cp1251, true).unwrap().rows[0][0], "Анна");
    }

    #[test]
    fn stock_search_and_analogs() {
        assert!(stocks("01284").unwrap().iter().any(|s| s["id"] == "apli-01284"));
        assert!(stocks("70x37").unwrap().len() >= 5);
        let s = Stock::catalog().unwrap().iter().find(|s| s.id == "apli-01212").unwrap();
        assert!(!analogs(s).unwrap().is_empty());
    }

    #[test]
    fn desktop_preview_matches_separate_layout_and_png() {
        let doc = call("template", r#"{"id":"stock-items","lang":"en"}"#).unwrap();
        let request = format!(r#"{{"document":{doc},"index":0,"width":320}}"#);
        let result: Value = serde_json::from_str(&call("sheetPreviewPng", &request).unwrap()).unwrap();
        let mut layout: Value = serde_json::from_str(&call("sheetPreview", &request).unwrap()).unwrap();
        assert!(!layout["svg"].as_str().unwrap().is_empty());
        layout["svg"] = json!("");
        assert_eq!(result["preview"], layout);
        assert_eq!(result["png"], serde_json::from_str::<Value>(&call("sheetPng", &request).unwrap()).unwrap());
        for name in ["sheetPreviewPng", "sheetPng"] {
            assert!(call(name, &request.replace(r#""width":320"#, r#""width":4294967616"#)).is_err());
        }
    }

    #[test]
    fn calls_round_trip() {
        let doc = call("template", r#"{"id":"stock-items","lang":"ru"}"#).unwrap();
        let req = format!(r#"{{"document":{doc}}}"#);
        let report: Value = serde_json::from_str(&call("check", &req).unwrap()).unwrap();
        assert_eq!(report["labels"], 6, "copies come from the quantity column");
        assert!(call("sheetPdf", &req).unwrap().len() > 100);
        assert!(call("nope", "{}").is_err());
        let recoloured: Value = serde_json::from_str(&call("applyPalette", &format!(r#"{{"document":{doc},"palette":"sea"}}"#)).unwrap()).unwrap();
        assert_ne!(recoloured.to_string(), doc);
        let arranged: Value = serde_json::from_str(&call("arrange", &format!(r#"{{"document":{doc},"ids":["e1"],"order":"front"}}"#)).unwrap()).unwrap();
        assert_eq!(arranged["changed"], true);
        assert_eq!(arranged["document"]["elements"].as_array().unwrap().last().unwrap()["id"], "e1");
        let grouped: Value = serde_json::from_str(&call("group", &format!(r#"{{"document":{doc},"ids":["e1","e2"]}}"#)).unwrap()).unwrap();
        assert_eq!(grouped["document"]["elements"][0]["group"], "g1");
        let v: Value = serde_json::from_str(&call("variants", r#"{"id":"prices","lang":"ru","stock":"apli-12847"}"#).unwrap()).unwrap();
        let first = &v["variants"][0];
        assert_eq!(first["class"], "square");
        assert_eq!(first["document"]["output"]["stock"], "apli-12847");
        let roll: Value = serde_json::from_str(&call("variants", r#"{"id":"location","width":62,"height":29,"printer":"brother-ql800-300"}"#).unwrap()).unwrap();
        assert_eq!(roll["variants"][0]["document"]["output"]["target"], "roll");
        let g: Value = serde_json::from_str(&call("gallery", r#"{"lang":"en","width":20,"height":10}"#).unwrap()).unwrap();
        let fitting: Vec<_> = g["templates"].as_array().unwrap().iter().filter(|t| !t["variants"].as_array().unwrap().is_empty()).collect();
        assert!(!fitting.is_empty() && fitting.len() < 15, "a 20 × 10 mm label fits some templates but not GS1-128");
        let latin: Value = serde_json::from_str(&call("neededScripts", &req).unwrap()).unwrap();
        assert_eq!(latin, json!([]), "Russian text needs no fallback");
        assert!(call("registerScriptFont", r#"{"script":"thai","data":"AAAA"}"#).is_err() || crate::scripts::is_available(crate::scripts::find("thai").unwrap()));
    }
}
