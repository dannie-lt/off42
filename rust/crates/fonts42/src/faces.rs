//! Faces registered at run time, parsed once and kept for the life of the process, for renderers that turn text into
//! outlines themselves (label artwork, PDF and print export). Desktop apps register the installed pack
//! ([`register_installed`]); the browser hands over the bytes it fetched ([`register`]).
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use crate::{FontInfo, Style};

type Registry = RwLock<HashMap<(String, Style), &'static ttf_parser::Face<'static>>>;

fn registry() -> &'static Registry {
    static FACES: OnceLock<Registry> = OnceLock::new();
    FACES.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Adds one face of a library font. A face already registered is kept; the data must be a font with the family's
/// letters (Latin, and Cyrillic unless the catalogue says otherwise).
pub fn register(id: &str, style: Style, data: Vec<u8>) -> Result<(), String> {
    let info = crate::find(id).ok_or_else(|| format!("The font library has no font “{id}”."))?;
    if !info.has(style) {
        return Err(format!("{} has no {} face.", info.name, style.key()));
    }
    if is_registered(id, style) {
        return Ok(());
    }
    if data.len() > 8 * 1024 * 1024 {
        return Err("The font file is too large.".into());
    }
    {
        let face = ttf_parser::Face::parse(&data, 0).map_err(|_| format!("The {} file is not a font.", info.name))?;
        let required: &[char] = if info.cyrillic { &['A', 'z', 'Ж', 'я'] } else { &['A', 'z'] };
        if required.iter().any(|c| face.glyph_index(*c).is_none()) {
            return Err(format!("The {} file lacks letters the library promises.", info.name));
        }
    }
    let mut map = registry().write().expect("face registry");
    map.entry((info.id.clone(), style)).or_insert_with(|| {
        let leaked: &'static [u8] = Box::leak(data.into_boxed_slice());
        let face = ttf_parser::Face::parse(leaked, 0).expect("validated font face");
        &*Box::leak(Box::new(face))
    });
    Ok(())
}

pub fn is_registered(id: &str, style: Style) -> bool {
    registry().read().expect("face registry").contains_key(&(id.to_string(), style))
}

/// Registers every face of the pack installed in `dir`; returns how many faces are now available.
pub fn register_installed(dir: &std::path::Path) -> usize {
    let mut count = 0;
    for face in crate::pack::installed(dir) {
        if let Ok(data) = std::fs::read(&face.path) {
            if register(&face.id, face.style, data).is_ok() {
                count += 1;
            }
        }
    }
    count
}

/// The face to draw `family` in `style` with: the library font the name resolves to (see [`crate::resolve`]) if it
/// is registered, and whether bold and italic must be synthesised.
pub fn face(family: &str, style: Style) -> Option<(&'static FontInfo, &'static ttf_parser::Face<'static>, bool, bool)> {
    let (info, _) = crate::resolve(family)?;
    let (use_style, fake_bold, fake_italic) = info.face_for(style);
    let map = registry().read().expect("face registry");
    if let Some(face) = map.get(&(info.id.clone(), use_style)) {
        return Some((info, face, fake_bold, fake_italic));
    }
    // A face of the family that is not loaded yet: draw with the regular face if that one is.
    map.get(&(info.id.clone(), Style::Regular)).map(|face| (info, *face, style.bold(), style.italic()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_only_library_fonts_with_their_letters() {
        assert!(register("comic", Style::Regular, vec![]).is_err());
        assert!(register("oswald", Style::Italic, vec![]).is_err(), "Oswald has no italic");
        assert!(register("roboto", Style::Regular, b"not a font".to_vec()).is_err());
        assert!(face("Roboto", Style::Regular).is_none());
        let noto = include_bytes!("../../doc42-layout-probe/fixtures/NotoSans.ttf").to_vec();
        register("noto-sans", Style::Regular, noto).unwrap();
        let (info, f, fake_bold, _) = face("Segoe UI", Style::Bold).expect("Segoe UI draws with Noto Sans");
        assert_eq!(info.id, "noto-sans");
        assert!(fake_bold, "the bold face is not registered: bold is synthesised");
        assert!(f.glyph_index('Ж').is_some());
    }
}
