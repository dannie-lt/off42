mod artwork;
pub use artwork::{sheet_pdf_artwork_stock,bitmap_artwork_pdf};
use std::{fmt::Write as _, sync::OnceLock};

use serde::{Deserialize, Serialize};

use lopdf::{dictionary, Document, Object, Stream};
use rxing::{common::BitMatrix, BarcodeFormat, EncodeHints, MultiFormatWriter, Writer};
use suite42_pdf_text::PdfFont;

const PT_PER_MM: f64 = 72.0 / 25.4;
const A4: [f64; 2] = [210.0, 297.0];
pub const MAX_LABELS: usize = 5000;

pub mod api;
pub mod arrange;
pub mod batch;
pub mod design;
pub mod fonts;
mod geometry;
pub mod icons;
pub mod palettes;
pub mod output;
pub mod printers;
mod render;
pub mod scripts;
pub mod templates;
pub mod showcase;
#[cfg(test)]
mod lbl42_tests;
#[cfg(test)]
mod graphics_tests;
pub use batch::{check, Problem, Report};
pub use design::LabelDocument;
pub use render::ProblemKind;
#[cfg(feature = "mac-bridge")]
mod mac_bridge;
mod calibration;
pub use calibration::calibration_pdf;
mod marks_data;
mod technical;
mod vector;
pub use technical::{symbols, TechnicalElement, TechnicalSymbol, CATEGORIES};
pub use vector::TechnicalVector;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Format {
    Qr,
    DataMatrix,
    #[serde(rename = "code128")]
    Code128,
    Aztec,
    /// Data Matrix rectangular extension (ISO 21471): long narrow symbols for reels and small parts.
    #[serde(rename = "dataMatrixRect")]
    DataMatrixRect,
    /// GS1-128: Code 128 with FNC1 and application identifiers written as "(01)09501101530003(10)LOT".
    #[serde(rename = "gs1-128")]
    Gs1_128,
    #[serde(rename = "ean13")]
    Ean13,
    #[serde(rename = "upcA")]
    UpcA,
    #[serde(rename = "code39")]
    Code39,
    /// Interleaved 2 of 5.
    Itf,
    #[serde(rename = "pdf417")]
    Pdf417,
}

impl Format {
    pub const ALL: [Format; 11] = [
        Self::Qr,
        Self::DataMatrix,
        Self::DataMatrixRect,
        Self::Code128,
        Self::Gs1_128,
        Self::Ean13,
        Self::UpcA,
        Self::Code39,
        Self::Itf,
        Self::Pdf417,
        Self::Aztec,
    ];

    pub fn parse(name: &str) -> Result<Self, String> {
        let key: String = name.trim().to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        match key.as_str() {
            "qr" | "qrcode" => Ok(Self::Qr),
            "datamatrix" | "dm" => Ok(Self::DataMatrix),
            "datamatrixrect" | "dmre" | "datamatrixrectangular" => Ok(Self::DataMatrixRect),
            "code128" => Ok(Self::Code128),
            "gs1128" | "ean128" | "gs1" => Ok(Self::Gs1_128),
            "ean13" | "ean" => Ok(Self::Ean13),
            "upca" | "upc" => Ok(Self::UpcA),
            "code39" => Ok(Self::Code39),
            "itf" | "interleaved2of5" | "i2of5" | "itf14" => Ok(Self::Itf),
            "pdf417" => Ok(Self::Pdf417),
            "aztec" => Ok(Self::Aztec),
            _ => Err("Choose QR, Data Matrix, Data Matrix rectangular, Code 128, GS1-128, EAN-13, UPC-A, Code 39, ITF, PDF417 or Aztec.".into()),
        }
    }

    /// Stable id used in documents and APIs.
    pub fn id(self) -> &'static str {
        match self {
            Self::Qr => "qr",
            Self::DataMatrix => "dataMatrix",
            Self::DataMatrixRect => "dataMatrixRect",
            Self::Code128 => "code128",
            Self::Gs1_128 => "gs1-128",
            Self::Ean13 => "ean13",
            Self::UpcA => "upcA",
            Self::Code39 => "code39",
            Self::Itf => "itf",
            Self::Pdf417 => "pdf417",
            Self::Aztec => "aztec",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Qr => "QR",
            Self::DataMatrix => "Data Matrix",
            Self::DataMatrixRect => "Data Matrix (rectangular)",
            Self::Code128 => "Code 128",
            Self::Gs1_128 => "GS1-128",
            Self::Ean13 => "EAN-13",
            Self::UpcA => "UPC-A",
            Self::Code39 => "Code 39",
            Self::Itf => "ITF",
            Self::Pdf417 => "PDF417",
            Self::Aztec => "Aztec",
        }
    }

    /// Bars in one row (the height is free); 2D symbols have square modules.
    pub fn is_linear(self) -> bool {
        matches!(self, Self::Code128 | Self::Gs1_128 | Self::Ean13 | Self::UpcA | Self::Code39 | Self::Itf)
    }

    fn engine(self) -> BarcodeFormat {
        match self {
            Self::Qr => BarcodeFormat::QR_CODE,
            Self::DataMatrix | Self::DataMatrixRect => BarcodeFormat::DATA_MATRIX,
            Self::Code128 | Self::Gs1_128 => BarcodeFormat::CODE_128,
            Self::Aztec => BarcodeFormat::AZTEC,
            Self::Ean13 => BarcodeFormat::EAN_13,
            Self::UpcA => BarcodeFormat::UPC_A,
            Self::Code39 => BarcodeFormat::CODE_39,
            Self::Itf => BarcodeFormat::ITF,
            Self::Pdf417 => BarcodeFormat::PDF_417,
        }
    }

    fn quiet_zone(self) -> u32 {
        match self {
            Self::Qr => 4,
            Self::Code128 | Self::Gs1_128 | Self::Code39 | Self::Itf => 10,
            Self::Ean13 => 11,
            Self::UpcA => 9,
            Self::Pdf417 => 2,
            Self::DataMatrix | Self::DataMatrixRect | Self::Aztec => 1,
        }
    }

    /// Smallest printable module (narrow bar) in mm.
    pub fn min_module(self) -> f64 {
        match self {
            Self::DataMatrix | Self::DataMatrixRect => 0.19,
            _ => 0.25,
        }
    }
}

/// Checks a value for a symbology and returns what is encoded (FNC1-escaped for GS1-128, with check digits
/// completed for EAN/UPC) and the human-readable caption.
pub fn encode_value(format: Format, value: &str) -> Result<(String, String), String> {
    fn digits(value: &str) -> bool {
        !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
    }
    fn check_digit(body: &str) -> u32 {
        let sum: u32 = body
            .bytes()
            .rev()
            .enumerate()
            .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 3 } else { 1 })
            .sum();
        (10 - sum % 10) % 10
    }
    fn with_check(value: &str, body: usize, name: &str) -> Result<String, String> {
        if !digits(value) || !(value.len() == body || value.len() == body + 1) {
            return Err(format!("{name} needs {body} digits (or {} with the check digit).", body + 1));
        }
        let check = check_digit(&value[..body]);
        if value.len() == body + 1 && u32::from(value.as_bytes()[body] - b'0') != check {
            return Err(format!("The check digit of this {name} should be {check}."));
        }
        Ok(format!("{}{check}", &value[..body]))
    }
    match format {
        Format::Ean13 => with_check(value, 12, "EAN-13").map(|v| (v.clone(), v)),
        Format::UpcA => with_check(value, 11, "UPC-A").map(|v| (v.clone(), v)),
        Format::Itf => {
            if !digits(value) || value.len() % 2 != 0 || value.len() > 80 {
                return Err("ITF needs an even number of digits.".into());
            }
            Ok((value.into(), value.into()))
        }
        Format::Code39 => {
            let upper = value.to_ascii_uppercase();
            if upper.is_empty() || upper.len() > 80 || !upper.chars().all(|c| c.is_ascii_alphanumeric() || " -.$/+%".contains(c)) {
                return Err("Code 39 accepts A–Z, 0–9, space and - . $ / + %.".into());
            }
            Ok((upper.clone(), upper))
        }
        Format::Gs1_128 => gs1(value),
        _ => Ok((value.into(), value.into())),
    }
}

/// "(01)09501101530003(10)ABC" → FNC1-escaped data for the Code 128 writer and the caption.
fn gs1(value: &str) -> Result<(String, String), String> {
    const FNC1: char = '\u{00f1}';
    // Application identifiers with a fixed data length (GS1 General Specifications, figure 5.10.1-2).
    fn fixed(ai: &str) -> Option<usize> {
        let two = &ai[..2];
        Some(match two {
            "00" => 18,
            "01" | "02" => 14,
            "03" => 14,
            "04" => 16,
            "11" | "12" | "13" | "14" | "15" | "16" | "17" | "18" | "19" => 6,
            "20" => 2,
            "31" | "32" | "33" | "34" | "35" | "36" => 6,
            "41" => 13,
            _ => return None,
        })
    }
    let mut data = String::from(FNC1);
    let mut caption = String::new();
    let mut rest = value.trim();
    if !rest.starts_with('(') {
        return Err("Write GS1-128 data with application identifiers in brackets, e.g. (01)09501101530003(10)LOT1.".into());
    }
    let mut count = 0;
    while !rest.is_empty() {
        let close = rest.find(')').ok_or("A GS1 application identifier is not closed with ')'.")?;
        let ai = &rest[1..close];
        if !(2..=4).contains(&ai.len()) || !ai.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("({ai}) is not a GS1 application identifier."));
        }
        rest = &rest[close + 1..];
        let end = rest.find('(').unwrap_or(rest.len());
        let field = &rest[..end];
        rest = &rest[end..];
        let length = fixed(ai).map(|n| n - if ai.len() > 2 { ai.len() - 2 } else { 0 });
        match length {
            Some(n) if field.len() != n || !field.bytes().all(|b| b.is_ascii_digit()) => {
                return Err(format!("({ai}) needs {n} digits."));
            }
            None if field.is_empty() || field.len() > 30 || !field.bytes().all(|b| (33..=126).contains(&b)) => {
                return Err(format!("({ai}) needs 1–30 printable characters."));
            }
            _ => {}
        }
        if ai == "01" || ai == "02" {
            let check = {
                let body = &field[..13];
                let sum: u32 = body
                    .bytes()
                    .rev()
                    .enumerate()
                    .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 3 } else { 1 })
                    .sum();
                (10 - sum % 10) % 10
            };
            if u32::from(field.as_bytes()[13] - b'0') != check {
                return Err(format!("The check digit of ({ai}) should be {check}."));
            }
        }
        data.push_str(ai);
        data.push_str(field);
        if length.is_none() && !rest.is_empty() {
            data.push(FNC1);
        }
        caption.push_str(&format!("({ai}){field}"));
        count += 1;
    }
    if count == 0 {
        return Err("Enter at least one GS1 application identifier.".into());
    }
    Ok((data, caption))
}

struct Barcode {
    matrix: BitMatrix,
    format: Format,
}

impl Barcode {
    fn new(format: Format, value: &str) -> Result<Self, String> {
        if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
            return Err("Enter 1–1024 bytes of text without control characters.".into());
        }
        if format == Format::Code128 && !value.bytes().all(|b| (32..=126).contains(&b)) {
            return Err("Code 128 requires printable ASCII.".into());
        }
        let (encoded, _) = encode_value(format, value)?;
        let value = encoded.as_str();
        let matrix = if matches!(format, Format::DataMatrix | Format::DataMatrixRect) {
            let symbols = if format == Format::DataMatrixRect {
                datamatrix::SymbolList::with_extended_rectangles().enforce_rectangular()
            } else {
                datamatrix::SymbolList::default()
            };
            let code = datamatrix::DataMatrix::encode_str(value, symbols)
                .map_err(|e| format!("Cannot encode this Data Matrix: {e:?}"))?;
            let bitmap = code.bitmap();
            let mut matrix = BitMatrix::new(bitmap.width() as u32, bitmap.height() as u32)
                .map_err(|e| e.to_string())?;
            for (x, y) in bitmap.pixels() {
                matrix.set(x as u32, y as u32);
            }
            matrix
        } else {
            let hints = EncodeHints {
                Margin: Some("0".into()),
                CharacterSet: Some("UTF-8".into()),
                ..Default::default()
            };
            MultiFormatWriter
                .encode_with_hints(value, &format.engine(), 0, 0, &hints)
                .map_err(|e| format!("Cannot encode this barcode: {e}"))?
        };
        if matrix.getWidth() == 0
            || matrix.getHeight() == 0
            || matrix.getWidth() > 4096
            || matrix.getHeight() > 512
        {
            return Err("Barcode exceeds the supported size.".into());
        }
        Ok(Self { matrix, format })
    }

    fn geometry(&self, width: f64) -> Result<(f64, u32), String> {
        let quiet = self.format.quiet_zone();
        let columns = self.matrix.getWidth() + 2 * quiet;
        let module = width / f64::from(columns);
        let min = self.format.min_module();
        if module + 1e-9 < min {
            let required = (f64::from(columns) * min * 10.0).ceil() / 10.0;
            return Err(format!(
                "This barcode needs a width of at least {required:.1} mm."
            ));
        }
        let rows = if self.format.is_linear() {
            (10.0 / module).ceil().max(40.0) as u32
        } else {
            self.matrix.getHeight() + 2 * quiet
        };
        Ok((module, rows))
    }

    fn runs(&self, mut run: impl FnMut(u32, u32, u32)) {
        for y in 0..self.matrix.getHeight() {
            let mut x = 0;
            while x < self.matrix.getWidth() {
                if !self.matrix.get(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < self.matrix.getWidth() && self.matrix.get(x, y) {
                    x += 1;
                }
                run(start, y, x - start);
            }
        }
    }

    fn draw_pdf(&self, out: &mut String, x: f64, top: f64, module: f64, rows: u32) {
        let quiet = self.format.quiet_zone();
        self.runs(|col, row, length| {
            let (row, height) = if self.format.is_linear() {
                (rows, rows)
            } else {
                (quiet + row + 1, 1)
            };
            let x = x + f64::from(col + quiet) * module;
            let y = top - f64::from(row) * module;
            let w = f64::from(length) * module;
            let h = f64::from(height) * module;
            writeln!(out, "{x:.5} {y:.5} {w:.5} {h:.5} re f").unwrap();
        });
    }
}

pub fn barcode_png(format: Format, value: &str, width_mm: f64) -> Result<Vec<u8>, String> {
    if !width_mm.is_finite() || !(3.0..=250.0).contains(&width_mm) {
        return Err("Choose a barcode width between 3 and 250 mm.".into());
    }
    let barcode = Barcode::new(format, value)?;
    let (module, rows) = barcode.geometry(width_mm)?;
    let scale = (module * 300.0 / 25.4).ceil().max(4.0) as u32;
    let quiet = format.quiet_zone();
    let width = (barcode.matrix.getWidth() + 2 * quiet) * scale;
    let height = rows * scale;
    if u64::from(width) * u64::from(height) > 4_000_000 {
        return Err("Choose a smaller barcode width.".into());
    }
    let mut image = vec![255; width as usize * height as usize];
    barcode.runs(|col, row, length| {
        let left = (quiet + col) * scale;
        let (top, bottom) = if format.is_linear() {
            (0, height)
        } else {
            ((quiet + row) * scale, (quiet + row + 1) * scale)
        };
        for y in top..bottom {
            let start = (y * width + left) as usize;
            image[start..start + (length * scale) as usize].fill(0);
        }
    });
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    let ppm = (f64::from(width) * 1000.0 / width_mm).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: ppm,
        yppu: ppm,
        unit: png::Unit::Meter,
    }));
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&image).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    pub horizontal_gap: f64,
    pub vertical_gap: f64,
    pub first_slot: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stock {
    pub id: String,
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub columns: usize,
    pub rows: usize,
    pub margin_left: f64,
    pub margin_top: f64,
    pub gap_x: f64,
    pub gap_y: f64,
    pub source: String,
    pub note: String,
    /// Die-cut outline: rectangle (default), round or oval.
    #[serde(default, skip_serializing_if = "Shape::is_rectangle")]
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    #[default]
    Rectangle,
    Round,
    Oval,
}

impl Shape {
    pub(crate) fn is_rectangle(&self) -> bool {
        *self == Shape::Rectangle
    }
}

impl Stock {
    pub fn catalog() -> Result<&'static [Self], String> {
        static CATALOG: OnceLock<Result<Vec<Stock>, String>> = OnceLock::new();
        CATALOG
            .get_or_init(|| {
                let mut stocks: Vec<Stock> =
                    serde_json::from_str(include_str!("../resources/label-stocks.json"))
                        .map_err(|error| format!("Could not read label stock catalog: {error}"))?;
                for stock in &stocks {
                    stock
                        .validate()
                        .map_err(|error| format!("Invalid stock {}: {error}", stock.id))?;
                }
                stocks.sort_by(|left, right| left.name.cmp(&right.name));
                Ok(stocks)
            })
            .as_ref()
            .map(|stocks| stocks.as_slice())
            .map_err(Clone::clone)
    }

    pub fn custom(width: f64, height: f64, gap_x: f64, gap_y: f64) -> Result<Self, String> {
        if !(5.0..=A4[0]).contains(&width)
            || !(5.0..=A4[1]).contains(&height)
            || !(0.0..=50.0).contains(&gap_x)
            || !(0.0..=50.0).contains(&gap_y)
        {
            return Err("Choose label dimensions that fit A4 and gaps between 0 and 50 mm.".into());
        }
        let columns = ((A4[0] + gap_x) / (width + gap_x) + 1e-9).floor() as usize;
        let rows = ((A4[1] + gap_y) / (height + gap_y) + 1e-9).floor() as usize;
        let stock = Self {
            id: "custom".into(),
            name: "Custom".into(),
            width,
            height,
            columns,
            rows,
            margin_left: (A4[0] - columns as f64 * width - (columns - 1) as f64 * gap_x) / 2.0,
            margin_top: (A4[1] - rows as f64 * height - (rows - 1) as f64 * gap_y) / 2.0,
            gap_x,
            gap_y,
            source: String::new(),
            note: String::new(),
            shape: Shape::Rectangle,
        };
        stock.validate()?;
        Ok(stock)
    }

    pub fn validate(&self) -> Result<(), String> {
        let values = [
            self.width,
            self.height,
            self.margin_left,
            self.margin_top,
            self.gap_x,
            self.gap_y,
        ];
        if !(1..=100).contains(&self.columns)
            || !(1..=100).contains(&self.rows)
            || self.columns * self.rows > MAX_LABELS
            || values
                .iter()
                .any(|value| !value.is_finite() || *value < -1e-9)
            || self.width < 5.0
            || self.height < 5.0
            || self.margin_left
                + self.columns as f64 * self.width
                + (self.columns - 1) as f64 * self.gap_x
                > A4[0] + 0.01
            || self.margin_top
                + self.rows as f64 * self.height
                + (self.rows - 1) as f64 * self.gap_y
                > A4[1] + 0.01
        {
            return Err("The label layout does not fit on A4.".into());
        }
        Ok(())
    }
}

pub struct Label {
    pub text: String,
    pub code: Option<String>,
    pub copies: usize,
}

pub fn sheet_pdf(
    layout: Layout,
    format: Option<Format>,
    labels: &[Label],
) -> Result<Vec<u8>, String> {
    let stock = Stock::custom(
        layout.width,
        layout.height,
        layout.horizontal_gap,
        layout.vertical_gap,
    )?;
    sheet_pdf_stock(&stock, layout.first_slot, format, labels)
}

pub fn sheet_pdf_stock(
    stock: &Stock,
    first_slot: usize,
    format: Option<Format>,
    labels: &[Label],
) -> Result<Vec<u8>, String> {
    stock.validate()?;
    let (width, height) = (stock.width, stock.height);
    let (horizontal_gap, vertical_gap) = (stock.gap_x, stock.gap_y);
    let (cols, rows) = (stock.columns, stock.rows);
    let capacity = cols * rows;
    if !(1..=capacity).contains(&first_slot) {
        return Err(format!("Choose a first slot from 1 through {capacity}."));
    }
    let count = labels.iter().try_fold(0, |count, label| {
        if !(1..=MAX_LABELS).contains(&label.copies) || count + label.copies > MAX_LABELS {
            return Err("Choose between 1 and 5,000 total labels.".to_string());
        }
        Ok(count + label.copies)
    })?;
    let page_count = (count + first_slot - 1).div_ceil(capacity);
    if count == 0 || page_count > 500 {
        return Err("Label output must contain at least one label and at most 500 pages.".into());
    }
    let mut text = String::new();
    for (index, label) in labels.iter().enumerate() {
        if label.text.len() > 4096
            || label
                .text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r'))
        {
            return Err(format!(
                "Label {} contains too much text or invalid characters.",
                index + 1
            ));
        }
        text.extend(label.text.lines().flat_map(str::chars));
    }
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let font = if text.is_empty() {
        None
    } else {
        Some(PdfFont::embed_subset(&mut doc, &text)?)
    };
    let margin_x = stock.margin_left;
    let margin_y = stock.margin_top;
    let mut index = first_slot - 1;
    let mut render_bytes = 0;
    let mut streams = vec![String::new(); page_count];
    let mut resources = vec![lopdf::Dictionary::new(); page_count];
    for (row, label) in labels.iter().enumerate() {
        let commands = label_commands(label, format, width, height, font.as_ref())
            .map_err(|e| format!("Label {}: {e}", row + 1))?;
        render_bytes += commands.len();
        if render_bytes > 64 * 1024 * 1024 {
            return Err("The sheet is too complex. Split it into smaller batches.".into());
        }
        let mut dictionary = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), pdf_num(width * PT_PER_MM), pdf_num(height * PT_PER_MM)],
        };
        if let Some(font) = &font {
            dictionary.set(
                "Resources",
                dictionary! {"Font" => dictionary! {"Label" => font.id}},
            );
        }
        let form = doc.add_object(Stream::new(dictionary, commands.into_bytes()));
        let key = format!("L{row}");
        for _ in 0..label.copies {
            let (page, slot) = (index / capacity, index % capacity);
            let x = (margin_x + (slot % cols) as f64 * (width + horizontal_gap)) * PT_PER_MM;
            let y = (A4[1] - margin_y - (slot / cols) as f64 * (height + vertical_gap) - height)
                * PT_PER_MM;
            resources[page].set(key.as_str(), form);
            writeln!(streams[page], "q 1 0 0 1 {x:.5} {y:.5} cm /{key} Do Q").unwrap();
            index += 1;
        }
    }

    let mut children = Vec::with_capacity(page_count);
    for (stream, xobjects) in streams.into_iter().zip(resources) {
        let content = doc.add_object(Stream::new(dictionary! {}, stream.into_bytes()));
        children.push(doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages,
            "Contents" => content,
            "Resources" => dictionary! {"XObject" => xobjects},
        }));
    }
    doc.objects.insert(pages, Object::Dictionary(dictionary! {
        "Type" => "Pages",
        "Kids" => children.into_iter().map(Object::Reference).collect::<Vec<_>>(),
        "Count" => page_count as i64,
        "MediaBox" => vec![0.into(), 0.into(), pdf_num(A4[0] * PT_PER_MM), pdf_num(A4[1] * PT_PER_MM)],
    }));
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages,
        "ViewerPreferences" => dictionary! {"PrintScaling" => "None"},
    });
    doc.trailer.set("Root", catalog);
    doc.compress();
    let mut output = Vec::new();
    doc.save_to(&mut output).map_err(|e| e.to_string())?;
    Ok(output)
}

fn pdf_num(value: f64) -> Object {
    Object::Real(value as f32)
}

fn label_commands(
    label: &Label,
    format: Option<Format>,
    width: f64,
    height: f64,
    font: Option<&PdfFont>,
) -> Result<String, String> {
    const PAD: f64 = 1.5;
    let mut out = String::from("0 g\n");
    let mut text_width = width - 2.0 * PAD;
    let mut text_height = height - 2.0 * PAD;
    let lines = label.text.lines().collect::<Vec<_>>();
    let has_text = !label.text.trim().is_empty();
    if let Some(value) = &label.code {
        let format = format.ok_or("Select a barcode format.")?;
        let barcode = Barcode::new(format, value)?;
        let code_width = if has_text && format != Format::Code128 {
            (text_width * 0.43).min(text_height)
        } else if format == Format::Code128 {
            text_width
        } else {
            text_width.min(text_height)
        };
        let (module, rows) = barcode.geometry(code_width)?;
        let code_height = f64::from(rows) * module;
        if code_height > text_height + 1e-9 {
            return Err("The barcode does not fit. Increase the label height.".into());
        }
        let (x, top) = if !has_text {
            ((width - code_width) / 2.0, (height + code_height) / 2.0)
        } else if format == Format::Code128 {
            text_height -= code_height + PAD;
            (PAD, code_height + PAD)
        } else {
            text_width -= code_width + PAD;
            (width - PAD - code_width, (height + code_height) / 2.0)
        };
        barcode.draw_pdf(
            &mut out,
            x * PT_PER_MM,
            top * PT_PER_MM,
            module * PT_PER_MM,
            rows,
        );
    }
    if !has_text {
        return if label.code.is_some() {
            Ok(out)
        } else {
            Err("The label is empty.".into())
        };
    }
    let font = font.ok_or("Missing label font.")?;
    let max_width = lines
        .iter()
        .map(|line| {
            line.chars()
                .map(|c| f64::from(font.chars[&c].2) / 1000.0)
                .sum::<f64>()
        })
        .fold(0.0_f64, f64::max);
    let size = 11.0_f64
        .min(text_width * PT_PER_MM / max_width.max(1.0))
        .min(text_height * PT_PER_MM / (1.35 * lines.len() as f64));
    if size < 5.5 {
        return Err("The text does not fit. Choose fewer fields or a larger label.".into());
    }
    let left = PAD * PT_PER_MM;
    let top = (height - PAD) * PT_PER_MM;
    for (line, text) in lines.into_iter().enumerate() {
        let baseline = top - size * (1.0 + 1.35 * line as f64);
        let encoded = font.encode(text)?;
        writeln!(
            out,
            "BT /Label {size:.4} Tf {left:.4} {baseline:.4} Td <{encoded}> Tj ET"
        )
        .unwrap();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn stock_catalog_preserves_template_layout_origin() {
        let catalog = Stock::catalog().unwrap();
        assert_eq!(catalog.len(), 591);
        assert_eq!(catalog.iter().filter(|s| s.shape == Shape::Round).count(), 24);
        assert_eq!(catalog.iter().filter(|s| s.shape == Shape::Oval).count(), 8);
        let stock = catalog
            .iter()
            .find(|stock| stock.id == "avery-L4730")
            .unwrap();
        assert_eq!(stock.columns * stock.rows, 270);
        let labels = [Label {
            text: "ABC".into(),
            code: None,
            copies: 1,
        }];
        let bytes = sheet_pdf_stock(stock, 1, None, &labels).unwrap();
        let doc = Document::load_mem(&bytes).unwrap();
        let page = doc.get_pages()[&1];
        let content = String::from_utf8(doc.get_page_content(page)).unwrap();
        let position = content
            .split_whitespace()
            .skip(5)
            .take(2)
            .map(|v| v.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert!((position[0] - 6.0 * PT_PER_MM).abs() < 0.001);
        assert!((position[1] - 274.0 * PT_PER_MM).abs() < 0.001);
    }

    #[test]
    fn exported_codes_decode_with_the_original_values() {
        for (format, payload) in [
            (Format::Qr, "Узел 007^"),
            (Format::DataMatrix, "Узел 007^"),
            (Format::Aztec, "Узел 007^"),
            (Format::Code128, "PCB-0007"),
        ] {
            let bytes = barcode_png(format, payload, 55.0).unwrap();
            let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
            let pixels_per_metre = reader.info().pixel_dims.unwrap().xppu;
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels).unwrap();
            assert!(
                (f64::from(info.width) / f64::from(pixels_per_metre) * 1000.0 - 55.0).abs() < 0.01
            );
            if format == Format::DataMatrix {
                let matrix = Barcode::new(format, payload).unwrap().matrix;
                let scale = info.width / (matrix.getWidth() + 2);
                let bits = (0..matrix.getHeight())
                    .flat_map(|y| (0..matrix.getWidth()).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let col = (x + 1) * scale + scale / 2;
                        let row = (y + 1) * scale + scale / 2;
                        pixels[(row * info.width + col) as usize] == 0
                    })
                    .collect::<Vec<_>>();
                let (map, size) = datamatrix::placement::MatrixMap::try_from_bits(
                    &bits,
                    matrix.getWidth() as usize,
                )
                .unwrap();
                let mut words = map.codewords();
                datamatrix::errorcode::decode_error(&mut words, size).unwrap();
                let code =
                    datamatrix::DataMatrix::encode_str(payload, datamatrix::SymbolList::default())
                        .unwrap();
                assert_eq!(
                    datamatrix::data::decode_str(&words[..code.data_codewords().len()]).unwrap(),
                    payload
                );
                continue;
            }
            let result = rxing::helpers::detect_in_luma_slice(
                &pixels,
                info.width,
                info.height,
                Some(format.engine()),
            )
            .unwrap_or_else(|error| panic!("{format:?}: {error}"));
            assert_eq!(result.getText(), payload, "{format:?}");
        }
    }

    #[test]
    fn sheet_reuses_forms_for_copies_across_pages_and_skips_used_slots() {
        let layout = Layout {
            width: 100.0,
            height: 140.0,
            horizontal_gap: 2.0,
            vertical_gap: 2.0,
            first_slot: 4,
        };
        let labels = [Label {
            text: "Плата 007".into(),
            code: Some("PCB-0007".into()),
            copies: 2,
        }];
        let pdf = sheet_pdf(layout, Some(Format::Code128), &labels).unwrap();
        let doc = Document::load_mem(&pdf).unwrap();
        let pages = doc.get_pages();
        assert_eq!(pages.len(), 2);
        let first = String::from_utf8(doc.get_page_content(pages[&1])).unwrap();
        let second = String::from_utf8(doc.get_page_content(pages[&2])).unwrap();
        let first_coords = first
            .split_whitespace()
            .skip(5)
            .take(2)
            .map(|v| v.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        let second_coords = second
            .split_whitespace()
            .skip(5)
            .take(2)
            .map(|v| v.parse::<f64>().unwrap())
            .collect::<Vec<_>>();
        assert!((first_coords[0] - 106.0 * PT_PER_MM).abs() < 0.01);
        assert!((first_coords[1] - 7.5 * PT_PER_MM).abs() < 0.01);
        assert!((second_coords[0] - 4.0 * PT_PER_MM).abs() < 0.01);
        assert!((second_coords[1] - 149.5 * PT_PER_MM).abs() < 0.01);
        assert_eq!(first.matches("/L0 Do").count(), 1);
        assert_eq!(second.matches("/L0 Do").count(), 1);
        let form = doc
            .objects
            .values()
            .filter_map(|obj| obj.as_stream().ok())
            .find(|stream| {
                stream
                    .dict
                    .get(b"Subtype")
                    .and_then(Object::as_name)
                    .is_ok_and(|value| value == b"Form")
            })
            .unwrap();
        let contents = String::from_utf8(form.get_plain_content().unwrap()).unwrap();
        assert!(contents.contains(" re f"));
        assert!(contents.contains(" Tj ET"));
        assert!(form.dict.get(b"Resources").is_ok());
    }

    #[test]
    fn refuses_barcodes_that_cannot_fit_or_have_the_wrong_alphabet() {
        assert!(barcode_png(Format::Qr, "1234567890", 3.0).is_err());
        assert!(barcode_png(Format::Code128, "Привет", 100.0).is_err());
        assert!(barcode_png(Format::Aztec, "\n", 35.0).is_err());
    }

    #[test]
    fn gs1_longer_ai_starting_with_01_does_not_panic() {
        assert!(encode_value(Format::Gs1_128, "(0100)123456789012").is_ok());
        assert!(encode_value(Format::Gs1_128, "(010)1234567890123").is_ok());
    }
}
