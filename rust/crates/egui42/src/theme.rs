//! Colours, fonts and widget style shared by every off42 window on Linux.
//!
//! The values follow the suite's web design: flat chrome on a neutral background, one rounded
//! toolbar strip, white paper with a soft shadow, thin separators and one accent per app.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, Vec2,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

pub const SEMIBOLD: &str = "semibold";

/// Font families of the installed font pack (fonts42) registered with egui, named `pack:<id>:<style>`.
static PACK_FAMILIES: RwLock<Option<HashSet<String>>> = RwLock::new(None);

/// Where the optional font pack is installed: `<off42 data>/fonts` (OFF42_FONTS_DIR overrides it).
pub fn font_pack_dir() -> Option<PathBuf> {
    std::env::var_os("OFF42_FONTS_DIR")
        .map(PathBuf::from)
        .or_else(|| suite42_app::storage::local_data().map(|d| d.join("fonts")))
}

fn pack_family(id: &str, style: fonts42::Style) -> String {
    format!("pack:{id}:{}", style.key())
}

/// The font to draw document text set in `family` with: the face of the font pack that `family` resolves to
/// (Calibri → Carlito, Arial → Liberation Sans, …) when the pack is installed, otherwise the interface font.
/// Returns whether italic must still be slanted by egui (the face is upright).
pub fn document_font(family: &str, bold: bool, italic: bool, size: f32) -> (FontId, bool) {
    let registered = PACK_FAMILIES.read().expect("font pack families");
    if let (Some(registered), Some((info, _))) = (registered.as_ref(), fonts42::resolve(family)) {
        let (style, _fake_bold, fake_italic) = info.face_for(fonts42::Style::from_flags(bold, italic));
        let name = pack_family(&info.id, style);
        if registered.contains(&name) {
            return (FontId::new(size, FontFamily::Name(name.into())), fake_italic);
        }
        let regular = pack_family(&info.id, fonts42::Style::Regular);
        if registered.contains(&regular) {
            return (FontId::new(size, FontFamily::Name(regular.into())), italic);
        }
    }
    (if bold { semibold(size) } else { FontId::proportional(size) }, italic)
}

/// Library fonts available for document text (the installed pack), in menu order.
pub fn document_fonts() -> Vec<&'static fonts42::FontInfo> {
    let registered = PACK_FAMILIES.read().expect("font pack families");
    let Some(registered) = registered.as_ref() else { return vec![] };
    fonts42::catalogue()
        .iter()
        .filter(|f| registered.contains(&pack_family(&f.id, fonts42::Style::Regular)))
        .collect()
}

/// Adds the faces of the pack installed in `dir`, each as its own family falling back to the interface fonts.
fn add_pack(fonts: &mut FontDefinitions, dir: &Path) -> HashSet<String> {
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let mut names = HashSet::new();
    for face in fonts42::pack::installed(dir) {
        let Ok(bytes) = std::fs::read(&face.path) else { continue };
        let name = pack_family(&face.id, face.style);
        fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
        let mut family = vec![name.clone()];
        family.extend(fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.clone().into()), family);
        names.insert(name);
    }
    names
}

/// Identity of one app: name shown on the home screen and its accent colours.
#[derive(Clone, Copy, Debug)]
pub struct AppInfo {
    pub exe: &'static str,
    pub title: &'static str,
    pub accent: Color32,
    /// Soft tint of the app's colour (kit `soft`): primary pills, active tools, selected rows.
    pub pill: Color32,
    /// Text and icons drawn on the soft tint (kit `on`).
    pub pill_text: Color32,
    pub logo: crate::icons::Logo,
}

/// App accents of the cross-platform kit (web kit tokens): accent, soft tint and the text drawn on the tint.
/// The document editors first, then the communication apps (accents from `pane42::accent`).
pub const APPS: [AppInfo; 11] = [
    AppInfo {
        exe: "DOC42",
        title: "Documents",
        accent: Color32::from_rgb(0x16, 0x59, 0xd6),
        pill: Color32::from_rgb(0xd6, 0xe3, 0xfb),
        pill_text: Color32::from_rgb(0x0b, 0x2f, 0x6b),
        logo: crate::icons::Logo::Document,
    },
    AppInfo {
        exe: "XLS42",
        title: "Spreadsheets",
        accent: Color32::from_rgb(0x0e, 0x8a, 0x4a),
        pill: Color32::from_rgb(0xcd, 0xeb, 0xd9),
        pill_text: Color32::from_rgb(0x07, 0x3d, 0x21),
        logo: crate::icons::Logo::Sheet,
    },
    AppInfo {
        exe: "PPT42",
        title: "Presentations",
        accent: Color32::from_rgb(0xe5, 0x67, 0x1a),
        pill: Color32::from_rgb(0xfb, 0xdd, 0xc9),
        pill_text: Color32::from_rgb(0x5c, 0x26, 0x06),
        logo: crate::icons::Logo::Slides,
    },
    AppInfo {
        exe: "PDF42",
        title: "PDF",
        accent: Color32::from_rgb(0xd8, 0x1e, 0x35),
        pill: Color32::from_rgb(0xf8, 0xd3, 0xd8),
        pill_text: Color32::from_rgb(0x5e, 0x0a, 0x15),
        logo: crate::icons::Logo::Pdf,
    },
    AppInfo {
        exe: "IMG42",
        title: "Images",
        accent: Color32::from_rgb(0x6a, 0x2b, 0xd9),
        pill: Color32::from_rgb(0xe2, 0xd5, 0xf8),
        pill_text: Color32::from_rgb(0x2c, 0x0f, 0x66),
        logo: crate::icons::Logo::Image,
    },
    AppInfo {
        exe: "SCN42",
        title: "Scans",
        accent: Color32::from_rgb(0x0f, 0x7c, 0x86),
        pill: Color32::from_rgb(0xcb, 0xe9, 0xec),
        pill_text: Color32::from_rgb(0x05, 0x3a, 0x3f),
        logo: crate::icons::Logo::Scan,
    },
    AppInfo {
        exe: "LBL42",
        title: "Labels",
        accent: Color32::from_rgb(0xe2, 0x52, 0x2c),
        pill: Color32::from_rgb(0xf9, 0xd8, 0xce),
        pill_text: Color32::from_rgb(0x5a, 0x1c, 0x0b),
        logo: crate::icons::Logo::Label,
    },
    AppInfo {
        exe: "EML42",
        title: "Mail",
        accent: Color32::from_rgb(0x25, 0x63, 0xeb),
        pill: Color32::from_rgb(0xd7, 0xe3, 0xfc),
        pill_text: Color32::from_rgb(0x0c, 0x2a, 0x66),
        logo: crate::icons::Logo::Mail,
    },
    AppInfo {
        exe: "CAL42",
        title: "Calendar",
        accent: Color32::from_rgb(0xe1, 0x1d, 0x48),
        pill: Color32::from_rgb(0xf9, 0xd2, 0xdb),
        pill_text: Color32::from_rgb(0x5c, 0x0a, 0x1c),
        logo: crate::icons::Logo::Calendar,
    },
    AppInfo {
        exe: "NOT42",
        title: "Notes",
        accent: Color32::from_rgb(0xd9, 0x77, 0x06),
        pill: Color32::from_rgb(0xf8, 0xe2, 0xc2),
        pill_text: Color32::from_rgb(0x5a, 0x31, 0x02),
        logo: crate::icons::Logo::Notes,
    },
    AppInfo {
        exe: "COM42",
        title: "Calls",
        accent: Color32::from_rgb(0x5b, 0x53, 0xf0),
        pill: Color32::from_rgb(0xde, 0xdc, 0xfc),
        pill_text: Color32::from_rgb(0x21, 0x1c, 0x6b),
        logo: crate::icons::Logo::Calls,
    },
];

pub fn app_info(name: &str) -> AppInfo {
    APPS.iter()
        .copied()
        .find(|a| a.exe.eq_ignore_ascii_case(name))
        .unwrap_or(APPS[0])
}

/// Semantic colours for one theme: the neutrals of the cross-platform kit (web kit tokens). Paper (pages, slides,
/// pictures) stays white in both.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// Content background (kit `bg`).
    pub bg: Color32,
    /// Header bar, status bar and sheet tab row (kit `chrome`).
    pub chrome: Color32,
    /// Side rails and the inspector.
    pub side: Color32,
    /// The desk around pages and slides.
    pub canvas: Color32,
    /// Search fields and wells (kit `field`).
    pub field: Color32,
    pub surface: Color32,
    /// The tool strip (kit `toolbar`).
    pub toolbar: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub menu_hover: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub icon: Color32,
    /// 1 px dividers (kit `line`).
    pub line: Color32,
    /// Control outlines (kit `line-strong`).
    pub separator: Color32,
    pub select: Color32,
    pub select_soft: Color32,
    pub toggled: Color32,
    pub toggled_text: Color32,
    pub snack: Color32,
    pub snack_text: Color32,
    pub snack_action: Color32,
    pub grid_head: Color32,
    pub grid_line: Color32,
    pub grid_cell: Color32,
    pub paper: Color32,
    pub paper_text: Color32,
    pub error: Color32,
}

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: Color32::WHITE,
    chrome: Color32::from_rgb(0xf6, 0xf6, 0xf7),
    side: Color32::from_rgb(0xf9, 0xf9, 0xfa),
    canvas: Color32::from_rgb(0xec, 0xec, 0xee),
    field: Color32::from_rgb(0xee, 0xf1, 0xf5),
    surface: Color32::WHITE,
    toolbar: Color32::from_rgb(0xed, 0xf1, 0xf7),
    hover: Color32::from_rgb(0xe6, 0xe7, 0xea),
    pressed: Color32::from_rgb(0xda, 0xdb, 0xdf),
    menu_hover: Color32::from_rgb(0xf0, 0xf1, 0xf3),
    text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
    muted: Color32::from_rgb(0x6e, 0x6e, 0x73),
    icon: Color32::from_rgb(0x3a, 0x3a, 0x3c),
    line: Color32::from_rgb(0xe2, 0xe2, 0xe5),
    separator: Color32::from_rgb(0xd2, 0xd2, 0xd7),
    select: Color32::from_rgb(0x16, 0x59, 0xd6),
    select_soft: Color32::from_rgb(0xd6, 0xe3, 0xfb),
    toggled: Color32::from_rgb(0xd6, 0xe3, 0xfb),
    toggled_text: Color32::from_rgb(0x0b, 0x2f, 0x6b),
    snack: Color32::from_rgb(0x2c, 0x2c, 0x2e),
    snack_text: Color32::from_rgb(0xf6, 0xf6, 0xf7),
    snack_action: Color32::from_rgb(0xa8, 0xc7, 0xfa),
    grid_head: Color32::from_rgb(0xf6, 0xf6, 0xf7),
    grid_line: Color32::from_rgb(0xe2, 0xe2, 0xe5),
    grid_cell: Color32::WHITE,
    paper: Color32::WHITE,
    paper_text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
    error: Color32::from_rgb(0xb3, 0x26, 0x1e),
};

pub const DARK: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(0x1f, 0x1f, 0x21),
    chrome: Color32::from_rgb(0x26, 0x26, 0x28),
    side: Color32::from_rgb(0x23, 0x23, 0x25),
    canvas: Color32::from_rgb(0x18, 0x18, 0x1a),
    field: Color32::from_rgb(0x33, 0x33, 0x36),
    surface: Color32::from_rgb(0x2c, 0x2c, 0x2e),
    toolbar: Color32::from_rgb(0x2a, 0x2b, 0x2f),
    hover: Color32::from_rgb(0x3a, 0x3a, 0x3d),
    pressed: Color32::from_rgb(0x45, 0x45, 0x49),
    menu_hover: Color32::from_rgb(0x36, 0x36, 0x39),
    text: Color32::from_rgb(0xec, 0xec, 0xee),
    muted: Color32::from_rgb(0xa1, 0xa1, 0xa6),
    icon: Color32::from_rgb(0xc7, 0xc7, 0xcc),
    line: Color32::from_rgb(0x38, 0x38, 0x3b),
    separator: Color32::from_rgb(0x4a, 0x4a, 0x4e),
    select: Color32::from_rgb(0x8a, 0xb4, 0xf8),
    select_soft: Color32::from_rgb(0x2b, 0x3a, 0x55),
    toggled: Color32::from_rgb(0x2b, 0x3a, 0x55),
    toggled_text: Color32::from_rgb(0xd6, 0xe3, 0xfb),
    snack: Color32::from_rgb(0xec, 0xec, 0xee),
    snack_text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
    snack_action: Color32::from_rgb(0x16, 0x59, 0xd6),
    grid_head: Color32::from_rgb(0x26, 0x26, 0x28),
    grid_line: Color32::from_rgb(0x38, 0x38, 0x3b),
    grid_cell: Color32::from_rgb(0x1f, 0x1f, 0x21),
    paper: Color32::WHITE,
    paper_text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
    error: Color32::from_rgb(0xf2, 0xb8, 0xb5),
};

pub fn palette(ctx: &egui::Context) -> Palette {
    if ctx.global_style().visuals.dark_mode {
        DARK
    } else {
        LIGHT
    }
}

/// The app's soft tint and the ink drawn on it: the light tint in light mode, a deep tint in dark mode.
pub fn pill(info: &AppInfo, p: &Palette) -> (Color32, Color32) {
    if p.dark {
        (mix(info.accent, p.bg, 0.55), mix(info.accent, Color32::WHITE, 0.8))
    } else {
        (info.pill, info.pill_text)
    }
}

/// Kit radii: capsules only for action buttons and search fields; chips, toggles, tool groups, menus and
/// tooltips 8; tool buttons and text fields 6; cards and dialogs 12.
pub const RADIUS_CHIP: u8 = 8;
pub const RADIUS_TOOL: u8 = 6;
pub const RADIUS_FIELD: u8 = 6;
pub const RADIUS_CARD: u8 = 12;

/// A capsule: fully rounded ends for a control `height` high.
pub fn capsule(height: f32) -> CornerRadius {
    CornerRadius::same((height / 2.0).round().min(255.0) as u8)
}

/// The frame of one group of tools in the tool strip: a faint fill (4.5 % of the text colour) with a 1 px
/// outline (8 %), radius 8.
pub fn tool_group(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.text.gamma_multiply(0.045))
        .stroke(Stroke::new(1.0, p.text.gamma_multiply(0.08)))
        .corner_radius(RADIUS_CHIP)
        .inner_margin(Margin::symmetric(3, 1))
}

/// An underline tab row's selected marker: the 3 px accent bar under `rect`.
pub fn underline(painter: &egui::Painter, rect: egui::Rect, accent: Color32) {
    let bar = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 3.0), rect.right_bottom());
    painter.rect_filled(bar, CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, accent);
}

/// The accent drawn as text on the window background: the accent itself in light mode, a lighter shade in dark.
pub fn accent_text(info: &AppInfo, p: &Palette) -> Color32 {
    if p.dark {
        mix(info.accent, Color32::WHITE, 0.35)
    } else {
        info.accent
    }
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn shadow(dark: bool) -> Shadow {
    Shadow {
        offset: [0, 4],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 40 }),
    }
}

/// The soft shadow under paper: pages, slides and pictures.
pub fn paper_shadow(dark: bool) -> Shadow {
    Shadow {
        offset: [0, 1],
        blur: 6,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 38 }),
    }
}

/// Inter for the interface, with egui's fonts and any installed CJK/Arabic/Thai font as fallbacks.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".into(),
        Arc::new(FontData::from_static(include_bytes!("../fonts/Inter-Regular.ttf"))),
    );
    fonts.font_data.insert(
        "Inter-SemiBold".into(),
        Arc::new(FontData::from_static(include_bytes!("../fonts/Inter-SemiBold.ttf"))),
    );
    let fallbacks = system_fallbacks(&mut fonts);
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "Inter".into());
    proportional.extend(fallbacks.iter().cloned());
    let mut bold = vec!["Inter-SemiBold".to_string()];
    bold.extend(fonts.families[&FontFamily::Proportional].iter().skip(1).cloned());
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), bold);
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    monospace.extend(fallbacks);
    let pack = font_pack_dir().map(|dir| add_pack(&mut fonts, &dir)).unwrap_or_default();
    *PACK_FAMILIES.write().expect("font pack families") = Some(pack);
    fonts
}

/// Language names and translated menus need scripts Inter lacks; use installed Noto fonts when present.
fn system_fallbacks(fonts: &mut FontDefinitions) -> Vec<String> {
    const CANDIDATES: [&str; 10] = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansThai-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    let mut names = Vec::new();
    for path in CANDIDATES {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let name = format!("system:{path}");
        fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
        names.push(name);
    }
    names
}

fn style_for(p: &Palette, base: &egui::Style) -> egui::Style {
    let mut style = base.clone();
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(12.0)),
        (TextStyle::Body, FontId::proportional(14.0)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Heading, semibold(18.0)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = Vec2::new(8.0, 6.0);
    s.button_padding = Vec2::new(8.0, 4.0);
    s.interact_size = Vec2::new(28.0, 28.0);
    s.menu_margin = Margin::symmetric(0, 6);
    s.window_margin = Margin::same(20);
    s.combo_height = 320.0;
    s.menu_width = 220.0;
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    style.animation_time = 0.1;
    let v = &mut style.visuals;
    v.dark_mode = p.dark;
    v.override_text_color = None;
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.window_corner_radius = CornerRadius::same(RADIUS_CARD);
    v.menu_corner_radius = CornerRadius::same(RADIUS_CHIP);
    v.window_shadow = shadow(p.dark);
    v.popup_shadow = shadow(p.dark);
    v.extreme_bg_color = p.surface;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.text_edit_bg_color = Some(p.surface);
    v.faint_bg_color = p.grid_head;
    v.code_bg_color = p.toolbar;
    v.hyperlink_color = p.select;
    v.error_fg_color = p.error;
    v.selection.bg_fill = p.select_soft;
    v.selection.stroke = Stroke::new(1.0, p.select);
    v.text_cursor.stroke = Stroke::new(1.5, p.text);
    v.striped = false;
    v.indent_has_left_vline = false;
    let radius = CornerRadius::same(RADIUS_TOOL);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = radius;
    w.inactive.bg_fill = p.toolbar;
    w.inactive.weak_bg_fill = p.toolbar;
    w.inactive.bg_stroke = Stroke::new(1.0, p.separator);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = radius;
    w.inactive.expansion = 0.0;
    w.hovered.bg_fill = p.hover;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.separator);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = p.pressed;
    w.active.weak_bg_fill = p.pressed;
    w.active.bg_stroke = Stroke::new(1.0, p.select);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;
    w.open.bg_fill = p.hover;
    w.open.weak_bg_fill = p.hover;
    w.open.bg_stroke = Stroke::NONE;
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = radius;
    style
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let light = style_for(&LIGHT, &ctx.style_of(Theme::Light));
    let dark = style_for(&DARK, &ctx.style_of(Theme::Dark));
    ctx.set_style_of(Theme::Light, light);
    ctx.set_style_of(Theme::Dark, dark);
}

/// Make widgets inside `ui` flat: no fill or outline until hovered (toolbars, title bars, lists).
pub fn flat(ui: &mut egui::Ui) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::NONE;
    w.hovered.bg_stroke = Stroke::NONE;
    w.active.bg_stroke = Stroke::NONE;
    w.open.bg_stroke = Stroke::NONE;
}

#[cfg(test)]
mod app_list_tests {
    /// The communication apps use the kit accents of `pane42::accent`.
    #[test]
    fn communication_apps_match_the_pane_accents() {
        for exe in pane42::APPS {
            let info = super::app_info(exe);
            assert_eq!(info.exe, exe);
            let a = pane42::accent(exe);
            let rgb = |c: super::Color32| [c.r(), c.g(), c.b()];
            assert_eq!((rgb(info.accent), rgb(info.pill), rgb(info.pill_text)), (a.accent, a.soft, a.on_soft), "{exe}");
        }
    }
}

#[cfg(test)]
mod font_pack_tests {
    use super::*;

    /// The pack built by fonts42 (skipped with a note when it was not built): Office fonts draw with their
    /// metric-compatible faces, missing styles fall back to the family's regular face.
    #[test]
    fn document_fonts_use_the_installed_pack() {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fonts42/dist");
        if !dist.join("manifest.json").exists() {
            eprintln!("fonts42/dist not built: skipping");
            return;
        }
        let tmp = std::env::temp_dir().join(format!("egui42-pack-{}", std::process::id()));
        let dir = tmp.join("fonts");
        fonts42::pack::install_from_dir(&dist, &dir).unwrap();
        let mut fonts = FontDefinitions::default();
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "Inter".into());
        let names = add_pack(&mut fonts, &dir);
        assert!(names.contains("pack:carlito:boldItalic") && names.contains("pack:liberation-serif:regular"));
        assert_eq!(fonts.families[&FontFamily::Name("pack:carlito:regular".into())][1], "Inter", "falls back to the UI font");
        *PACK_FAMILIES.write().unwrap() = Some(names);
        let (font, slant) = document_font("Calibri", true, true, 12.0);
        assert_eq!((font.family, slant), (FontFamily::Name("pack:carlito:boldItalic".into()), false));
        let (font, slant) = document_font("Oswald", false, true, 12.0);
        assert_eq!((font.family, slant), (FontFamily::Name("pack:oswald:regular".into()), true), "no italic face: slanted");
        let (font, _) = document_font("Wingdings", false, false, 12.0);
        assert_eq!(font.family, FontFamily::Proportional);
        assert_eq!(document_fonts().len(), fonts42::catalogue().len());
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
