//! Conservative common-format projection; unsupported custom codes retain raw display.
use crate::{
    CellContent, Workbook,
    formula::Value,
};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
pub(super) fn format_cell(
    book: &Workbook,
    sheet: crate::SheetId,
    r: usize,
    c: usize,
    calculated: Option<&Value>,
    text: &mut String,
) {
    let Some(source) = book.history.current().sheets.iter().find(|s| s.id == sheet) else {
        return;
    };
    let cell = source.cells.get(&(r, c));
    let code = cell
        .and_then(|c| book.history.current().styles.get(c.style))
        .map_or("", |s| s.number_format.trim());
    let content = cell.map(|c| &c.text);
    if calculated.is_some_and(|v| !matches!(v, Value::Number(_))) {
        return;
    }
    if let Some(CellContent::Date(_)) = content {
        if let Some(date) = parse_date(text) {
            let rendered = match code.to_ascii_lowercase().as_str() {
                "m/d/yy" => Some(format!(
                    "{}/{}/{:02}",
                    date.month(),
                    date.day(),
                    date.year() % 100
                )),
                "mm-dd-yy" => Some(format!(
                    "{:02}-{:02}-{:02}",
                    date.month(),
                    date.day(),
                    date.year() % 100
                )),
                "yyyy-mm-dd" => Some(date.format("%Y-%m-%d").to_string()),
                "d-mmm-yy" => Some(date.format("%-d-%b-%y").to_string()),
                "d-mmm" => Some(date.format("%-d-%b").to_string()),
                "mmm-yy" => Some(date.format("%b-%y").to_string()),
                "" | "general" => Some(if text.contains('T') {
                    text.replace('T', " ")
                } else {
                    date.format("%Y-%m-%d").to_string()
                }),
                _ => NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
                    .ok()
                    .or_else(|| date.and_hms_opt(0, 0, 0))
                    .and_then(|moment| date_time_code(code, moment)),
            };
            if let Some(v) = rendered {
                *text = v
            }
        }
        return;
    }
    if calculated.is_none()
        && !matches!(
            content,
            Some(CellContent::Number(_) | CellContent::Formula(_))
        )
    {
        return;
    }
    let Ok(value) = text.parse::<f64>() else {
        return;
    };
    if !value.is_finite() {
        return;
    }
    if code.is_empty() || code.eq_ignore_ascii_case("general") {
        *text = general(value);
        return;
    }
    if !book.history.current().date_1904 && value.floor() == 60.0 {
        let rendered = match code.to_ascii_lowercase().as_str() {
            "yyyy-mm-dd" => Some("1900-02-29"),
            "m/d/yy" => Some("2/29/00"),
            "mm-dd-yy" => Some("02-29-00"),
            "d-mmm-yy" => Some("29-Feb-00"),
            _ => None,
        };
        if let Some(value) = rendered {
            *text = value.into();
            return;
        }
    }
    if let Some(date) = workbook_serial_to_date(book, value) {
        let rendered = match code.to_ascii_lowercase().as_str() {
            "yyyy-mm-dd" => Some(date.format("%Y-%m-%d").to_string()),
            "m/d/yy" => Some(format!(
                "{}/{}/{:02}",
                date.month(),
                date.day(),
                date.year() % 100
            )),
            "mm-dd-yy" => Some(format!(
                "{:02}-{:02}-{:02}",
                date.month(),
                date.day(),
                date.year() % 100
            )),
            "d-mmm-yy" => Some(date.format("%-d-%b-%y").to_string()),
            _ => {
                let seconds = ((value - value.floor()) * 86_400.0).round() as i64;
                date.and_hms_opt(0, 0, 0)
                    .map(|midnight| midnight + chrono::Duration::seconds(seconds))
                    .and_then(|moment| date_time_code(code, moment))
            }
        };
        if let Some(v) = rendered {
            *text = v;
            return;
        }
    }
    if let Some(rendered) = number_pattern(value, code) {
        *text = rendered;
    }
}

/// Renders a date/time format code (yyyy yy mmmm mmm mm m dddd ddd dd d hh h mm ss AM/PM, quoted or escaped literals and
/// separators); None for codes that are not date or time codes, which keep the number projection.
pub(crate) fn date_time_code(code: &str, moment: NaiveDateTime) -> Option<String> {
    use chrono::Timelike;
    let code = code.split(';').next().unwrap_or("");
    let mut tokens: Vec<(String, bool)> = Vec::new(); // (token, literal)
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '"' => {
                let end = chars[i + 1..].iter().position(|&c| c == '"').map_or(chars.len(), |p| i + 1 + p);
                tokens.push((chars[i + 1..end.min(chars.len())].iter().collect(), true));
                i = end + 1;
            }
            '\\' => {
                if let Some(&next) = chars.get(i + 1) {
                    tokens.push((next.to_string(), true));
                }
                i += 2;
            }
            '[' => {
                // Locale and colour tags ([$-409], [Red]) are skipped; elapsed-time codes are not supported.
                let end = chars[i..].iter().position(|&c| c == ']').map(|p| i + p)?;
                if chars[i + 1..end].iter().any(|c| matches!(c.to_ascii_lowercase(), 'h' | 'm' | 's')) && chars[i + 1] != '$' {
                    return None;
                }
                i = end + 1;
            }
            _ if chars[i..].iter().take(5).collect::<String>().eq_ignore_ascii_case("am/pm") => {
                tokens.push(("AM/PM".into(), false));
                i += 5;
            }
            _ if matches!(ch.to_ascii_lowercase(), 'y' | 'm' | 'd' | 'h' | 's') => {
                let lc = ch.to_ascii_lowercase();
                let mut j = i;
                while j < chars.len() && chars[j].to_ascii_lowercase() == lc {
                    j += 1;
                }
                tokens.push((std::iter::repeat_n(lc, j - i).collect(), false));
                i = j;
            }
            '0' | '#' | '?' | '%' | '@' | 'E' | 'e' => return None,
            _ => {
                tokens.push((ch.to_string(), true));
                i += 1;
            }
        }
    }
    if !tokens.iter().any(|(t, literal)| !literal && !t.is_empty()) {
        return None;
    }
    let twelve = tokens.iter().any(|(t, l)| !l && t == "AM/PM");
    let fields: Vec<usize> = (0..tokens.len()).filter(|&k| !tokens[k].1).collect();
    let mut out = String::new();
    for k in 0..tokens.len() {
        let (token, literal) = &tokens[k];
        if *literal {
            out.push_str(token);
            continue;
        }
        let position = fields.iter().position(|&f| f == k).unwrap_or(0);
        let previous = position.checked_sub(1).map(|p| tokens[fields[p]].0.as_str());
        let next = fields.get(position + 1).map(|&f| tokens[f].0.as_str());
        let minutes = token.starts_with('m')
            && token.len() <= 2
            && (previous.is_some_and(|p| p.starts_with('h')) || next.is_some_and(|n| n.starts_with('s')));
        let text = match token.as_str() {
            "AM/PM" => (if moment.hour() < 12 { "AM" } else { "PM" }).to_string(),
            "yy" | "y" => format!("{:02}", moment.year() % 100),
            t if t.starts_with('y') => format!("{:04}", moment.year()),
            "m" if minutes => moment.minute().to_string(),
            "mm" if minutes => format!("{:02}", moment.minute()),
            "m" => moment.month().to_string(),
            "mm" => format!("{:02}", moment.month()),
            "mmm" => moment.format("%b").to_string(),
            "mmmmm" => moment.format("%B").to_string().chars().next().map(String::from).unwrap_or_default(),
            t if t.starts_with('m') => moment.format("%B").to_string(),
            "d" => moment.day().to_string(),
            "dd" => format!("{:02}", moment.day()),
            "ddd" => moment.format("%a").to_string(),
            t if t.starts_with('d') => moment.format("%A").to_string(),
            t if t.starts_with('h') => {
                let h = if twelve { (moment.hour() + 11) % 12 + 1 } else { moment.hour() };
                if t.len() > 1 { format!("{h:02}") } else { h.to_string() }
            }
            "s" => moment.second().to_string(),
            t if t.starts_with('s') => format!("{:02}", moment.second()),
            _ => return None,
        };
        out.push_str(&text);
    }
    Some(out)
}

pub(crate) fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().or_else(|| {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
            .ok()
            .map(|d| d.date())
    })
}
pub(crate) fn workbook_serial_to_date(book: &Workbook, serial: f64) -> Option<NaiveDate> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    serial_to_date(if book.history.current().date_1904 {
        serial + 1462.0
    } else {
        serial
    })
}
pub(crate) fn workbook_date_to_serial(book: &Workbook, date: NaiveDate) -> Option<f64> {
    let value = date_to_serial(date)?
        - if book.history.current().date_1904 {
            1462.0
        } else {
            0.0
        };
    if value < 0.0 {
        None
    } else {
        Some(value)
    }
}
pub(crate) fn workbook_parse_serial(book: &Workbook, input: &str) -> Option<f64> {
    let value = parse_serial(input)?
        - if book.history.current().date_1904 {
            1462.0
        } else {
            0.0
        };
    if value < 0.0 {
        None
    } else {
        Some(value)
    }
}
pub(crate) fn serial_to_date(serial: f64) -> Option<NaiveDate> {
    if !serial.is_finite() || serial < 0.0 || serial > 2_958_465.0 || serial.floor() == 60.0 {
        return None;
    }
    let n = serial.floor() as i64;
    let days = if n < 60 { n } else { n - 1 };
    NaiveDate::from_ymd_opt(1899, 12, 31)?.checked_add_signed(chrono::Duration::days(days))
}
pub(crate) fn date_to_serial(date: NaiveDate) -> Option<f64> {
    let base = NaiveDate::from_ymd_opt(1899, 12, 31)?;
    let mut n = date.signed_duration_since(base).num_days();
    if n < 0 {
        return None;
    }
    if n >= 60 {
        n += 1
    }
    Some(n as f64)
}

pub(crate) fn parse_serial(s: &str) -> Option<f64> {
    use chrono::Timelike;
    if let Ok(dt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
        let day = date_to_serial(dt.date())?;
        let time = dt.time();
        return Some(
            day + (time.num_seconds_from_midnight() as f64
                + time.nanosecond() as f64 / 1_000_000_000.0)
                / 86_400.0,
        );
    }
    parse_date(s).and_then(date_to_serial)
}

/// Match the macOS General projection without feeding rounded display text back into calculations.
pub(super) fn general(value: f64) -> String {
    if !value.is_finite() {
        return "#NUM!".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(1e-9..1e11).contains(&magnitude) {
        let source = format!("{value:.5E}");
        let (mantissa, exponent) = source.split_once('E').unwrap();
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exponent = exponent.parse::<i32>().unwrap();
        format!("{mantissa}E{exponent:+03}")
    } else {
        let decimals = (10.0 - magnitude.log10().floor()).clamp(0.0, 10.0) as usize;
        let result = format!("{:.*}", decimals, value);
        if result.contains('.') {
            result.trim_end_matches('0').trim_end_matches('.').into()
        } else {
            result
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellStyle, Range};
    #[test]
    fn date_and_time_codes_render_serials_and_dates() {
        let moment = NaiveDate::from_ymd_opt(2025, 12, 9).unwrap().and_hms_opt(14, 5, 7).unwrap();
        for (code, expected) in [
            ("m/d/yyyy", "12/9/2025"),
            ("dd.mm.yyyy", "09.12.2025"),
            ("d mmmm yyyy", "9 December 2025"),
            ("ddd, mmm d", "Tue, Dec 9"),
            ("hh:mm", "14:05"),
            ("h:mm:ss AM/PM", "2:05:07 PM"),
            ("dd/mm/yyyy hh:mm", "09/12/2025 14:05"),
            ("yyyy\"年\"m\"月\"d\"日\"", "2025年12月9日"),
            ("[$-409]mmm-yy", "Dec-25"),
        ] {
            assert_eq!(date_time_code(code, moment).as_deref(), Some(expected), "{code}");
        }
        for code in ["0.00", "#,##0", "@", "0%", "[h]:mm", "General"] {
            assert_eq!(date_time_code(code, moment), None, "{code}");
        }
        let mut book = Workbook::new(4, 2).unwrap();
        book.set_cell(0, 0, "46000.5".into()).unwrap();
        book.set_cell(1, 0, "2026-12-03".into()).unwrap();
        for (format, first, second) in [("m/d/yyyy", "12/9/2025", "12/3/2026"), ("dd.mm.yyyy hh:mm", "09.12.2025 12:00", "03.12.2026 00:00")] {
            let style = CellStyle { number_format: format.into(), ..Default::default() };
            book.set_style(Range { top: 0, left: 0, bottom: 1, right: 0 }, style).unwrap();
            let grid = book.display_grid();
            assert_eq!((grid[0][0].as_str(), grid[1][0].as_str()), (first, second), "{format}");
        }
    }
    #[test]
    fn general_matches_actual_swift_formatter_at_boundaries_and_wide_exponents() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/macos-number-display-cases.json"))
                .unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() > 100);
        for case in cases {
            let input = case["input"].as_str().unwrap();
            let value = input.parse::<f64>().unwrap();
            assert_eq!(
                general(value),
                case["expected"].as_str().unwrap(),
                "{input}"
            );
        }
        for case in fixture["patterns"].as_array().unwrap() {
            let input = case["input"].as_str().unwrap();
            let pattern = case["pattern"].as_str().unwrap();
            let actual = number_pattern(input.parse::<f64>().unwrap(), pattern);
            assert_eq!(
                actual.as_deref(),
                case["expected"].as_str(),
                "{input}: {pattern}"
            );
        }
        assert!(number_pattern(1.0, &format!("0.{}", "0".repeat(128))).is_none());
    }
    #[test]
    fn text_formula_uses_the_same_optional_decimals_and_scientific_rounding_as_cells() {
        let mut book = Workbook::new(2, 4).unwrap();
        for (column, formula, expected) in [
            (0, "=TEXT(0.1234,\"0.0##%\")", "12.34%"),
            (1, "=TEXT(999.999,\"0.00E+00\")", "1.00E+03"),
            (2, "=TEXT(1E-323,\"0.00E-00\")", "9.88E-324"),
            (3, "=TEXT(-0.0001,\"0.##\")", "0"),
        ] {
            book.set_cell(0, column, formula.into()).unwrap();
            assert_eq!(book.display_grid()[0][column], expected);
        }
    }
    #[test]
    fn display_and_clipboard_round_without_changing_calculations_or_office_values() {
        let mut b = Workbook::new(8, 12).unwrap();
        for (r, c, f) in [
            (0, 0, "=1/3"),
            (0, 1, "=A1*3"),
            (0, 2, "=TEXT(7,\"0000\")"),
            (0, 3, "=TEXTSPLIT(\"0007,=1+2\",\",\")"),
            (0, 6, "=SEQUENCE(2)"),
            (0, 8, "3.141592653589793"),
        ] {
            b.set_cell(r, c, f.into()).unwrap();
        }
        for (r, c, code) in [(0, 2, "0.00"), (0, 3, "0%"), (0, 4, "0.00"), (1, 6, "0.00")] {
            b.set_style(
                Range {
                    top: r,
                    left: c,
                    bottom: r,
                    right: c,
                },
                CellStyle {
                    number_format: code.into(),
                    ..CellStyle::default()
                },
            )
            .unwrap();
        }
        let displayed = b.display_grid();
        assert_eq!(
            &displayed[0][..5],
            &["0.3333333333", "1", "0007", "0007", "=1+2"]
        );
        assert_eq!(displayed[1][6], "2.00");
        assert_eq!(displayed[0][8], "3.1415926536");
        assert_eq!(b.cell(0, 8), Some("3.141592653589793"));
        assert_eq!(b.calculated_grid()[0][0], "0.3333333333333333");
        assert_eq!(b.calculated_grid()[1][6], "2");
        let (text, payload) = b.copy_clipboard_mapped(&[0], &[0, 1, 2]).unwrap();
        assert_eq!(text, "0.3333333333\t1\t0007");
        let payload: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(payload["cells"][0]["content"]["value"]["raw"], "=1/3");
        // Native ODS custom-number-format export is still guarded; verify its raw numeric cache on a plain workbook.
        let mut ods_book = Workbook::new(2, 2).unwrap();
        ods_book.set_cell(0, 0, "=1/3".into()).unwrap();
        for (kind, bytes, path, ns, tag, attr) in [
            (
                "xlsx",
                b.xlsx_bytes().unwrap(),
                "xl/worksheets/sheet1.xml",
                "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
                "c",
                "r",
            ),
            (
                "ods",
                ods_book.ods_bytes().unwrap(),
                "content.xml",
                "urn:oasis:names:tc:opendocument:xmlns:table:1.0",
                "table-cell",
                "formula",
            ),
        ] {
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
            let mut source = String::new();
            use std::io::Read;
            archive
                .by_name(path)
                .unwrap()
                .read_to_string(&mut source)
                .unwrap();
            let doc = roxmltree::Document::parse(&source).unwrap();
            let cell = doc
                .descendants()
                .find(|n| {
                    n.has_tag_name((ns, tag))
                        && (if kind == "xlsx" {
                            n.attribute(attr)
                        } else {
                            n.attribute((ns, attr))
                        }) == Some(if kind == "xlsx" { "A1" } else { "of:=1/3" })
                })
                .unwrap();
            let value = if kind == "xlsx" {
                cell.children()
                    .find(|n| n.has_tag_name((ns, "v")))
                    .unwrap()
                    .text()
                    .unwrap()
            } else {
                cell.attribute(("urn:oasis:names:tc:opendocument:xmlns:office:1.0", "value"))
                    .unwrap()
            };
            assert_eq!(
                value.parse::<f64>().unwrap().to_bits(),
                (1.0_f64 / 3.0).to_bits(),
                "{kind} full precision"
            );
        }
        b.set_cell(0, 0, "=2/3".into()).unwrap();
        assert_eq!(b.display_grid()[0][0], "0.6666666667");
        assert_eq!(b.calculated_grid()[0][1], "2");
        b.undo();
        assert_eq!(b.display_grid(), displayed);
        b.redo();
        assert_eq!(b.display_grid()[0][0], "0.6666666667");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Exponent {
    pub digits: usize,
    pub show_plus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct NumberPattern {
    pub integer: usize,
    pub decimals: usize,
    pub minimum_decimals: usize,
    pub grouping: bool,
    pub percent: bool,
    pub exponent: Option<Exponent>,
    pub currency: Option<Currency>,
}

/// Currency symbols a number format may carry before or after the number, as a quoted literal (`"€"#,##0.00`,
/// `#,##0.00 "₽"`) or, for the dollar, also bare (`$#,##0.00`).
pub(super) const CURRENCY_SYMBOLS: [&str; 26] = [
    "$", "€", "£", "¥", "₽", "₹", "₩", "₺", "₫", "฿", "₱", "₴", "₪", "zł", "Ft", "R$", "RM", "Rp", "Kč", "kr", "CHF",
    "NT$", "HK$", "A$", "C$", "lei",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Currency {
    /// Index into [`CURRENCY_SYMBOLS`].
    pub symbol: u8,
    pub prefix: bool,
    pub space: bool,
}

impl Currency {
    pub fn symbol(self) -> &'static str {
        CURRENCY_SYMBOLS[self.symbol as usize]
    }
    pub fn find(symbol: &str) -> Option<u8> {
        CURRENCY_SYMBOLS.iter().position(|s| *s == symbol).map(|i| i as u8)
    }
    /// Splits a currency literal off the start or end of a format code: `(code without it, currency)`.
    /// A space between symbol and number may be written plain or escaped (`\ `).
    fn split(code: &str) -> Option<(&str, Option<Self>)> {
        let literal = |text: &str| -> Option<(u8, usize)> {
            if let Some(rest) = text.strip_prefix('"') {
                let end = rest.find('"')?;
                Some((Self::find(&rest[..end])?, end + 2))
            } else if text.starts_with('$') {
                Some((0, 1))
            } else {
                None
            }
        };
        if let Some((symbol, used)) = literal(code) {
            let rest = &code[used..];
            let (rest, space) = match rest.strip_prefix("\\ ").or_else(|| rest.strip_prefix(' ')) {
                Some(r) => (r, true),
                None => (rest, false),
            };
            return Some((rest, Some(Self { symbol, prefix: true, space })));
        }
        if code.ends_with('"') || code.ends_with('$') {
            let open = if code.ends_with('"') { code[..code.len() - 1].rfind('"')? } else { code.len() - 1 };
            let (symbol, used) = literal(&code[open..])?;
            if open + used != code.len() {
                return None;
            }
            let rest = &code[..open];
            let (rest, space) = match rest.strip_suffix("\\ ").or_else(|| rest.strip_suffix(' ')) {
                Some(r) => (r, true),
                None => (rest, false),
            };
            return Some((rest, Some(Self { symbol, prefix: false, space })));
        }
        Some((code, None))
    }
}

impl NumberPattern {
    pub fn parse(code: &str) -> Option<Self> {
        let (code, currency) = Currency::split(code)?;
        let (pattern, percent) = code.strip_suffix('%').map_or((code, false), |p| (p, true));
        let (pattern, exponent) = match pattern.split_once(['E', 'e']) {
            Some((mantissa, suffix)) => {
                let (show_plus, zeros) = match suffix.as_bytes().first()? {
                    b'+' => (true, &suffix[1..]),
                    b'-' => (false, &suffix[1..]),
                    _ => return None,
                };
                if zeros.is_empty() || !zeros.bytes().all(|c| c == b'0') {
                    return None;
                }
                (
                    mantissa,
                    Some(Exponent {
                        digits: zeros.len(),
                        show_plus,
                    }),
                )
            }
            None => (pattern, None),
        };
        let (integer, fraction) = pattern.split_once('.').unwrap_or((pattern, ""));
        let (grouping, integer) = integer
            .strip_prefix("#,##")
            .map_or((false, integer), |digits| (true, digits));
        let mandatory = fraction.trim_end_matches('#');
        if !integer.bytes().all(|c| c == b'0') || !mandatory.bytes().all(|c| c == b'0') {
            return None;
        }
        let parsed = Self {
            integer: integer.len(),
            decimals: fraction.len(),
            minimum_decimals: mandatory.len(),
            grouping,
            percent,
            exponent,
            currency,
        };
        parsed.is_valid().then_some(parsed)
    }

    pub fn is_valid(self) -> bool {
        (1..=255).contains(&self.integer)
            && self.minimum_decimals <= self.decimals
            && self.decimals <= 127
            && self.exponent.is_none_or(|exp| {
                self.integer == 1
                    && !self.grouping
                    && !self.percent
                    && (1..=12).contains(&exp.digits)
            })
            && (self.currency.is_none() || (!self.percent && self.exponent.is_none()))
            && self.currency.is_none_or(|c| (c.symbol as usize) < CURRENCY_SYMBOLS.len())
    }

    pub fn code(self) -> String {
        let mut code = if self.grouping {
            "#,##".to_owned()
        } else {
            String::new()
        };
        code.push_str(&"0".repeat(self.integer));
        if self.decimals > 0 {
            code.push('.');
            code.push_str(&"0".repeat(self.minimum_decimals));
            code.push_str(&"#".repeat(self.decimals - self.minimum_decimals));
        }
        if let Some(exponent) = self.exponent {
            code.push_str(if exponent.show_plus { "E+" } else { "E-" });
            code.push_str(&"0".repeat(exponent.digits));
        }
        if self.percent {
            code.push('%');
        }
        match self.currency {
            Some(c) if c.prefix => format!("\"{}\"{}{code}", c.symbol(), if c.space { " " } else { "" }),
            Some(c) => format!("{code}{}\"{}\"", if c.space { " " } else { "" }, c.symbol()),
            None => code,
        }
    }

    pub fn render(self, value: f64) -> String {
        let scaled = if self.percent { value * 100.0 } else { value };
        if !scaled.is_finite() {
            return "#NUM!".into();
        }
        let (rendered, suffix) = if let Some(exponent) = self.exponent {
            let scientific = format!("{:.*E}", self.decimals, scaled.abs());
            let (mantissa, power) = scientific.split_once('E').expect("scientific formatting");
            let power = power.parse::<i32>().expect("finite f64 exponent");
            let sign = if power < 0 {
                "-"
            } else if exponent.show_plus {
                "+"
            } else {
                ""
            };
            let magnitude = power.unsigned_abs();
            let width = exponent.digits;
            (mantissa.to_owned(), format!("E{sign}{magnitude:0width$}"))
        } else {
            (
                format!("{:.*}", self.decimals, scaled.abs()),
                if self.percent {
                    "%".into()
                } else {
                    String::new()
                },
            )
        };
        let (whole, fraction) = rendered.split_once('.').unwrap_or((&rendered, ""));
        let length = fraction
            .trim_end_matches('0')
            .len()
            .max(self.minimum_decimals);
        let fraction = &fraction[..length];
        let mut whole = "0".repeat(self.integer.saturating_sub(whole.len())) + whole;
        if self.grouping {
            let mut i = whole.len();
            while i > 3 {
                i -= 3;
                whole.insert(i, ',');
            }
        }
        let sign = if scaled < 0.0 && rendered.bytes().any(|digit| matches!(digit, b'1'..=b'9')) {
            "-"
        } else {
            ""
        };
        let point = if fraction.is_empty() { "" } else { "." };
        match self.currency {
            Some(c) if c.prefix => {
                let gap = if c.space { " " } else { "" };
                format!("{sign}{}{gap}{whole}{point}{fraction}{suffix}", c.symbol())
            }
            Some(c) => {
                let gap = if c.space { " " } else { "" };
                format!("{sign}{whole}{point}{fraction}{suffix}{gap}{}", c.symbol())
            }
            None => format!("{sign}{whole}{point}{fraction}{suffix}"),
        }
    }
}

/// Bounded numeric patterns shared by cell display, Office output and TEXT.
pub(super) fn number_pattern(value: f64, code: &str) -> Option<String> {
    Some(NumberPattern::parse(code)?.render(value))
}
#[cfg(test)]
mod filter_tests {
    use super::*;
    #[test]
    fn filters_summaries_and_saved_rows_use_the_same_presentation() {
        let mut b = Workbook::new(6, 4).unwrap();
        for (r, c, v) in [
            (0, 0, "Value"),
            (1, 0, "=1/3"),
            (2, 0, "=2/3"),
            (0, 1, "=SUBTOTAL(9,A2:A3)"),
        ] {
            b.set_cell(r, c, v.into()).unwrap();
        }
        let filter = crate::SheetFilter {
            range: crate::Range {
                top: 0,
                left: 0,
                bottom: 2,
                right: 0,
            },
            column: 0,
            contains: "0.3333333333".into(),
        };
        b.set_filter(Some(filter.clone())).unwrap();
        let excluded =
            crate::formula::filter_hidden_rows_at(&b, chrono::Local::now().naive_local(), &filter);
        assert_eq!(excluded, std::collections::BTreeSet::from([2]));
        assert_eq!(b.display_grid()[0][1], "0.3333333333");
        assert_eq!(b.calculated_grid()[0][1], "0.3333333333333333");
        let bytes = b.xlsx_bytes().unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut text = String::new();
        use std::io::Read;
        archive
            .by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        for (row, hidden) in [("2", false), ("3", true)] {
            let node = doc
                .descendants()
                .find(|n| n.has_tag_name("row") && n.attribute("r") == Some(row))
                .unwrap();
            assert_eq!(node.attribute("hidden") == Some("1"), hidden);
        }
        b.set_cell(1, 0, "=1E-100".into()).unwrap();
        b.set_filter(Some(crate::SheetFilter {
            contains: "1E-100".into(),
            ..filter
        }))
        .unwrap();
        let mut view = b.sheet_view().clone();
        view.hidden_rows.insert(1);
        b.set_sheet_view(view).unwrap();
        let saved = b.xlsx_bytes().unwrap();
        let mut input = zip::ZipArchive::new(std::io::Cursor::new(saved)).unwrap();
        let mut output = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for index in 0..input.len() {
            let entry = input.by_index(index).unwrap();
            if entry.name() != "xls42/project.json" {
                output.raw_copy_file(entry).unwrap();
            }
        }
        let plain = output.finish().unwrap().into_inner();
        let reopened = Workbook::from_office_bytes(&plain, "xlsx").unwrap();
        assert_eq!(
            reopened.sheet_view().hidden_rows,
            std::collections::BTreeSet::from([1])
        );
        assert_eq!(reopened.display_grid()[0][1], "1E-100");
    }
}
