//! Thin-stroke interface icons from the suite set (suite_icons.rs, generated from
//! design/icons/suite-icons.json). Each icon is a 24×24 SVG drawn in white, rasterised once with
//! resvg when the window starts, and tinted with the current text or accent colour when painted.
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, TextureHandle, Vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Menu,
    Search,
    Globe,
    Help,
    Plus,
    Minus,
    Upload,
    Download,
    Folder,
    NewFile,
    Undo,
    Redo,
    ChevronDown,
    ChevronRight,
    Bold,
    Italic,
    Underline,
    TextColor,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Justify,
    Bullets,
    Numbers,
    Table,
    Image,
    ZoomIn,
    ZoomOut,
    Close,
    Check,
    Info,
    Lock,
    More,
    Outline,
    List,
    Rotate,
    Trash,
    Copy,
    Scan,
    Text,
    Comment,
    Slide,
    Shape,
    Play,
    Sort,
    Filter,
    Function,
    Merge,
    Link,
    Page,
    SelectRange,
    NumberFormat,
    Chart,
    Barcode,
    Stamp,
    Printer,
    Command,
    /// DOC42's Text view: code brackets.
    Code,
    Sidebar,
    Inspector,
    Share,
    Pin,
    Settings,
    Keyboard,
}

/// The suite icon (design/icons/suite-icons.json) drawn for each interface icon.
fn suite_name(icon: Icon) -> &'static str {
    use Icon::*;
    match icon {
        Menu => "menu",
        Search => "search",
        Globe => "globe",
        Help => "help",
        Plus => "plus",
        Minus => "minus",
        Upload => "open",
        Download => "download",
        Folder => "folder",
        NewFile => "newFile",
        Undo => "undo",
        Redo => "redo",
        ChevronDown => "down",
        ChevronRight => "next",
        Bold => "bold",
        Italic => "italic",
        Underline => "underline",
        TextColor => "textColor",
        AlignLeft => "alignLeft",
        AlignCenter => "alignCenter",
        AlignRight => "alignRight",
        Justify => "alignJustify",
        Bullets => "bulletList",
        Numbers => "numberedList",
        Table => "table",
        Image => "picture",
        ZoomIn => "zoomIn",
        ZoomOut => "zoomOut",
        Close => "close",
        Check => "check",
        Info => "info",
        Lock => "lock",
        More => "more",
        Outline => "outline",
        List => "list",
        Rotate => "rotate",
        Trash => "trash",
        Copy => "copy",
        Scan => "scanner",
        Text => "text",
        Comment => "comment",
        Slide => "slides",
        Shape => "shapes",
        Play => "play",
        Sort => "sortAsc",
        Filter => "filter",
        Function => "function",
        Merge => "merge",
        Link => "link",
        Page => "file",
        SelectRange => "dashedFrame",
        NumberFormat => "number",
        Chart => "chart",
        Barcode => "barcode",
        Stamp => "stamp",
        Printer => "print",
        Command => "shortcut",
        Code => "code",
        Sidebar => "sidebar",
        Inspector => "inspector",
        Share => "share",
        Pin => "pin",
        Settings => "settings",
        Keyboard => "key",
    }
}

const ALL: [Icon; 64] = {
    use Icon::*;
    [
        Menu, Search, Globe, Help, Plus, Minus, Upload, Download, Folder, NewFile, Undo, Redo,
        ChevronDown, ChevronRight, Bold, Italic, Underline, TextColor, AlignLeft, AlignCenter,
        AlignRight, Justify, Bullets, Numbers, Table, Image, ZoomIn, ZoomOut, Close, Check, Info,
        Lock, More, Outline, List, Rotate, Trash, Copy, Scan, Text, Comment, Slide, Shape, Play,
        Sort, Filter, Function, Merge, Link, Page, SelectRange, NumberFormat, Chart, Barcode, Stamp,
        Printer, Command, Code, Sidebar, Inspector, Share, Pin, Settings, Keyboard,
    ]
};

/// Raster size of each icon; drawn at 18–20 points, so this stays sharp up to 2× scaling.
const PIXELS: u32 = 48;

pub fn rasterize(icon: Icon, pixels: u32) -> Option<egui::ColorImage> {
    let source = crate::suite_icons::svg(suite_name(icon), "white")?;
    let tree = resvg::usvg::Tree::from_str(&source, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / 24.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied(
        [pixels as usize, pixels as usize],
        pixmap.data(),
    ))
}

/// A suite icon by its name in design/icons/suite-icons.json (for icons an app names, such as a status badge's).
pub fn rasterize_named(name: &str, pixels: u32) -> Option<egui::ColorImage> {
    let source = crate::suite_icons::svg(name, "white")?;
    let tree = resvg::usvg::Tree::from_str(&source, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / 24.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied([pixels as usize, pixels as usize], pixmap.data()))
}

#[derive(Default)]
pub struct Icons {
    textures: HashMap<Icon, TextureHandle>,
    /// Suite icons loaded by name on first use (`named`).
    named: HashMap<&'static str, Option<TextureHandle>>,
    /// Suite icons an app model names at run time (pane apps: `Button::icon`, `Row::icon`, …).
    by_name: HashMap<String, Option<TextureHandle>>,
}

impl Icons {
    pub fn load(&mut self, ctx: &egui::Context) {
        if !self.textures.is_empty() {
            return;
        }
        for icon in ALL {
            if let Some(image) = rasterize(icon, PIXELS) {
                let texture = ctx.load_texture(format!("icon-{icon:?}"), image, egui::TextureOptions::LINEAR);
                self.textures.insert(icon, texture);
            }
        }
    }
    pub fn image(&self, icon: Icon, size: f32) -> egui::Image<'static> {
        match self.textures.get(&icon) {
            Some(t) => egui::Image::new((t.id(), Vec2::splat(size))),
            None => egui::Image::new((egui::TextureId::default(), Vec2::splat(size))),
        }
    }
    /// Paint a suite icon given by name, loading it on first use; false when the set has no such icon.
    pub fn paint_named(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: Rect, name: &'static str, color: Color32) -> bool {
        let texture = self.named.entry(name).or_insert_with(|| {
            rasterize_named(name, PIXELS).map(|image| ctx.load_texture(format!("icon-{name}"), image, egui::TextureOptions::LINEAR))
        });
        let Some(t) = texture else { return false };
        painter.image(t.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
        true
    }
    /// The texture of a suite icon named at run time, loaded on first use; `None` when the set has no such icon.
    pub fn texture(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureId> {
        if let Some(t) = self.by_name.get(name) {
            return t.as_ref().map(|t| t.id());
        }
        let texture = rasterize_named(name, PIXELS).map(|image| ctx.load_texture(format!("icon-{name}"), image, egui::TextureOptions::LINEAR));
        let id = texture.as_ref().map(|t| t.id());
        self.by_name.insert(name.to_string(), texture);
        id
    }
    /// Paint a suite icon named at run time; false when the set has no such icon.
    pub fn paint_name(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: Rect, name: &str, color: Color32) -> bool {
        let Some(id) = self.texture(ctx, name) else { return false };
        painter.image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
        true
    }
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
        if let Some(t) = self.textures.get(&icon) {
            painter.image(
                t.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                color,
            );
        }
    }
}

/// App marks: a sheet with a folded corner in the app's accent, carrying a small white glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Logo {
    Document,
    Sheet,
    Slides,
    Pdf,
    Image,
    Scan,
    /// LBL42: a white tag with its string hole on the coral sheet.
    Label,
    /// EML42: an envelope.
    Mail,
    /// CAL42: a calendar page with its rings.
    Calendar,
    /// NOT42: a note with ruled lines and a check.
    Notes,
    /// COM42: a speech bubble.
    Calls,
}

pub fn paint_logo(painter: &egui::Painter, rect: Rect, logo: Logo, accent: Color32) {
    // 28×32 design grid, as in the web mark.
    let s = (rect.width() / 28.0).min(rect.height() / 32.0);
    let o = rect.center() - Vec2::new(14.0 * s, 16.0 * s);
    let p = |x: f32, y: f32| o + Vec2::new(x * s, y * s);
    let fold = crate::theme::mix(accent, Color32::WHITE, 0.55);
    painter.add(Shape::convex_polygon(
        vec![p(3.0, 2.0), p(18.0, 2.0), p(25.0, 9.0), p(25.0, 30.0), p(3.0, 30.0)],
        accent,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(vec![p(18.0, 2.0), p(25.0, 9.0), p(18.0, 9.0)], fold, Stroke::NONE));
    let white = Stroke::new(2.0 * s, Color32::WHITE);
    match logo {
        Logo::Document | Logo::Pdf => {
            painter.line_segment([p(8.0, 15.0), p(20.0, 15.0)], white);
            painter.line_segment([p(8.0, 19.0), p(20.0, 19.0)], white);
            painter.line_segment([p(8.0, 23.0), p(16.0, 23.0)], white);
        }
        Logo::Sheet => {
            let thin = Stroke::new(1.6 * s, Color32::WHITE);
            painter.rect_stroke(Rect::from_min_max(p(7.5, 13.5), p(20.5, 25.5)), 0.0, thin, egui::StrokeKind::Middle);
            painter.line_segment([p(7.5, 17.5), p(20.5, 17.5)], thin);
            painter.line_segment([p(7.5, 21.5), p(20.5, 21.5)], thin);
            painter.line_segment([p(12.5, 13.5), p(12.5, 25.5)], thin);
        }
        Logo::Slides => {
            painter.rect_filled(Rect::from_min_max(p(7.5, 14.0), p(20.5, 23.0)), 1.0 * s, Color32::WHITE);
            painter.rect_filled(Rect::from_min_max(p(9.5, 16.0), p(15.0, 18.0)), 0.0, accent);
        }
        Logo::Image => {
            painter.add(Shape::convex_polygon(
                vec![p(7.0, 25.0), p(12.0, 17.0), p(16.0, 23.0)],
                Color32::WHITE,
                Stroke::NONE,
            ));
            painter.add(Shape::convex_polygon(
                vec![p(13.0, 25.0), p(17.0, 19.0), p(21.0, 25.0)],
                Color32::WHITE,
                Stroke::NONE,
            ));
            painter.circle_filled(p(18.5, 14.5), 1.8 * s, Color32::WHITE);
        }
        Logo::Scan => {
            painter.line_segment([p(8.0, 15.0), p(20.0, 15.0)], white);
            painter.line_segment([p(6.0, 20.0), p(22.0, 20.0)], Stroke::new(2.4 * s, Color32::WHITE));
            painter.line_segment([p(8.0, 25.0), p(16.0, 25.0)], white);
        }
        Logo::Label => {
            painter.add(Shape::convex_polygon(
                vec![p(6.5, 14.0), p(17.0, 14.0), p(22.0, 19.5), p(17.0, 25.0), p(6.5, 25.0)],
                Color32::WHITE,
                Stroke::NONE,
            ));
            painter.circle_filled(p(16.8, 19.5), 1.5 * s, accent);
            painter.line_segment([p(9.0, 18.0), p(13.5, 18.0)], Stroke::new(1.4 * s, accent));
            painter.line_segment([p(9.0, 21.0), p(12.5, 21.0)], Stroke::new(1.4 * s, accent));
        }
        Logo::Mail => {
            let thin = Stroke::new(1.6 * s, accent);
            painter.rect_filled(Rect::from_min_max(p(6.5, 14.0), p(21.5, 25.0)), 1.5 * s, Color32::WHITE);
            painter.line_segment([p(7.0, 15.0), p(14.0, 20.5)], thin);
            painter.line_segment([p(21.0, 15.0), p(14.0, 20.5)], thin);
        }
        Logo::Calendar => {
            painter.rect_filled(Rect::from_min_max(p(6.5, 13.5), p(21.5, 26.0)), 1.5 * s, Color32::WHITE);
            painter.rect_filled(Rect::from_min_max(p(6.5, 13.5), p(21.5, 16.5)), 1.5 * s, crate::theme::mix(accent, Color32::WHITE, 0.4));
            painter.line_segment([p(10.0, 12.0), p(10.0, 15.0)], white);
            painter.line_segment([p(18.0, 12.0), p(18.0, 15.0)], white);
            painter.circle_filled(p(14.0, 21.5), 2.0 * s, accent);
        }
        Logo::Notes => {
            painter.line_segment([p(8.0, 15.0), p(20.0, 15.0)], white);
            painter.line_segment([p(8.0, 19.5), p(20.0, 19.5)], white);
            painter.line_segment([p(8.0, 24.0), p(13.0, 24.0)], white);
            painter.line_segment([p(15.0, 24.0), p(17.0, 26.0)], white);
            painter.line_segment([p(17.0, 26.0), p(21.0, 21.5)], white);
        }
        Logo::Calls => {
            painter.rect_filled(Rect::from_min_max(p(6.5, 13.0), p(21.5, 23.0)), 4.0 * s, Color32::WHITE);
            painter.add(Shape::convex_polygon(vec![p(9.0, 22.0), p(13.0, 22.0), p(9.0, 26.5)], Color32::WHITE, Stroke::NONE));
            for x in [10.5, 14.0, 17.5] {
                painter.circle_filled(p(x, 18.0), 1.3 * s, accent);
            }
        }
    }
    if logo == Logo::Pdf {
        // The PDF mark keeps the text lines; a darker band marks it apart from documents.
        painter.rect_filled(Rect::from_min_max(p(3.0, 26.0), p(25.0, 30.0)), 0.0, crate::theme::mix(accent, Color32::BLACK, 0.25));
    }
}

/// Icon for a command title, so app commands get the same glyphs on every platform.
pub fn for_command(title: &str) -> Option<Icon> {
    let t = title.trim_end_matches(['…', '.']).trim().to_ascii_lowercase();
    Some(match t.as_str() {
        "bold" | "toggle bold" | "b" => Icon::Bold,
        "i" | "toggle italic" => Icon::Italic,
        "u" | "toggle underline" => Icon::Underline,
        "select range" | "select cells" => Icon::SelectRange,
        "number format" | "format cells" => Icon::NumberFormat,
        "insert chart" | "chart" | "add chart" => Icon::Chart,
        "copy cells" => Icon::Copy,
        "italic" => Icon::Italic,
        "underline" => Icon::Underline,
        "text color" | "text colour" => Icon::TextColor,
        "align left" => Icon::AlignLeft,
        "center" | "align center" | "centre" => Icon::AlignCenter,
        "align right" => Icon::AlignRight,
        "justify" => Icon::Justify,
        "bulleted list" => Icon::Bullets,
        "numbered list" => Icon::Numbers,
        "insert table" | "table" => Icon::Table,
        "insert image" | "insert picture" | "image from file" => Icon::Image,
        "zoom in" => Icon::ZoomIn,
        "zoom out" => Icon::ZoomOut,
        "add comment" => Icon::Comment,
        "navigator" => Icon::Outline,
        "new slide" | "add slide" => Icon::Slide,
        "copy selected text" | "copy" => Icon::Copy,
        "view and select text" => Icon::Text,
        "source" => Icon::List,
        "from scanner" | "recognize image text" | "recognize text" => Icon::Scan,
        "stop scanning" => Icon::Close,
        "sort range" => Icon::Sort,
        "filter" | "auto filter" => Icon::Filter,
        "merge selection" => Icon::Merge,
        "insert or edit link" => Icon::Link,
        _ if t.starts_with("rotate") => Icon::Rotate,
        "delete page" | "delete slide" | "delete pages" | "delete" | "delete element" => Icon::Trash,
        "add text" => Icon::Text,
        "add qr or barcode" => Icon::Barcode,
        "add picture" => Icon::Image,
        "add mark" => Icon::Stamp,
        "add frame" | "add shape" => Icon::Shape,
        "add icon" => Icon::Stamp,
        "label view" => Icon::Page,
        "sheet view" => Icon::Table,
        "test sheet" => Icon::Page,
        "save pdf" => Icon::Download,
        "save printer file" => Icon::Printer,
        _ => return None,
    })
}

#[cfg(test)]
mod suite_icon_tests {
    use super::*;

    #[test]
    fn every_interface_icon_draws_from_the_suite_set() {
        for icon in ALL {
            let image = rasterize(icon, 48).unwrap_or_else(|| panic!("{icon:?} has no suite icon"));
            let ink = image.pixels.iter().filter(|p| p.a() > 80).count();
            assert!(ink > 40, "{icon:?} renders almost blank ({ink} px)");
        }
    }

    #[test]
    fn badge_icons_draw_by_name() {
        for name in ["camera", "magic", "pen", "warn", "seal"] {
            let image = rasterize_named(name, 48).unwrap_or_else(|| panic!("{name} is not in the suite set"));
            assert!(image.pixels.iter().filter(|p| p.a() > 80).count() > 40, "{name} renders almost blank");
        }
        assert!(rasterize_named("no-such-icon", 48).is_none());
    }
}
