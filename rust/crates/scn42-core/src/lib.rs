//! Image-page workflow with project/PDF export and optional external Tesseract OCR.
mod pdf_export;
pub use pdf_export::{searchable_pdf, PdfExportOptions, PdfRaster};
#[cfg(test)]
use lopdf::Document;
use std::sync::Arc;
use std::{io::Read, path::Path};
use suite42_core::write_new;
const MAX_PAGES: usize = 32;
// Each current document holds at most 224 MiB of RGBA pixels. Retained unique
// pixel/word history targets 512 MiB; pending snapshots and work buffers are separate.
const MAX_BYTES: usize = 224 * 1024 * 1024;
const MAX_OCR_BYTES: usize = 64 * 1024 * 1024;
const MAX_DOCUMENT_PAYLOAD: usize = 256 * 1024 * 1024 - 64 * 1024;
const MAX_RETAINED_BYTES: usize = 512 * 1024 * 1024;
pub use suite42_core::ocr::Word as OcrWord;
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub id: u64,
    pub ocr_language: String,
    pub width: u32,
    pub height: u32,
    pub dpi_x: u32,
    pub dpi_y: u32,
    pub pixels: Arc<[u8]>,
    pub words: Arc<[OcrWord]>,
}
/// SCN-specific snapshots share immutable payloads and evict oldest history if
/// distinct retained raster/word allocations exceed the budget.
struct PageHistory {
    current: Vec<Page>,
    saved: Vec<Page>,
    undo: Vec<Vec<Page>>,
    redo: Vec<Vec<Page>>,
    limit: usize,
    budget: usize,
}
impl PageHistory {
    fn new(initial: Vec<Page>, limit: usize) -> Self {
        Self {
            current: initial.clone(),
            saved: initial,
            undo: Vec::new(),
            redo: Vec::new(),
            limit,
            budget: MAX_RETAINED_BYTES,
        }
    }
    fn current(&self) -> &Vec<Page> {
        &self.current
    }
    fn snapshot(&self) -> Vec<Page> {
        self.current.clone()
    }
    fn retained_bytes(&self) -> usize {
        Self::measure(
            std::iter::once(&self.current)
                .chain(std::iter::once(&self.saved))
                .chain(self.undo.iter())
                .chain(self.redo.iter()),
        )
    }
    fn measure<'a>(snapshots: impl Iterator<Item = &'a Vec<Page>>) -> usize {
        let mut pixel_ids = std::collections::HashSet::new();
        let mut word_ids = std::collections::HashSet::new();
        let mut total = 0usize;
        for pages in snapshots {
            total = total.saturating_add(pages.capacity() * std::mem::size_of::<Page>());
            for p in pages {
                total = total.saturating_add(p.ocr_language.capacity());
                if pixel_ids.insert(Arc::as_ptr(&p.pixels) as *const u8 as usize) {
                    total = total
                        .saturating_add(p.pixels.len())
                        .saturating_add(2 * std::mem::size_of::<usize>());
                }
                if word_ids.insert(Arc::as_ptr(&p.words) as *const OcrWord as usize) {
                    total = total
                        .saturating_add(p.words.len() * std::mem::size_of::<OcrWord>())
                        .saturating_add(2 * std::mem::size_of::<usize>());
                    for word in p.words.iter() {
                        total = total.saturating_add(word.text.capacity());
                    }
                }
            }
        }
        total
    }
    fn trim(&mut self) {
        while self.retained_bytes() > self.budget {
            if !self.undo.is_empty() {
                self.undo.remove(0);
            } else if !self.redo.is_empty() {
                self.redo.remove(0);
            } else {
                break;
            }
        }
    }
    fn apply(&mut self, value: Vec<Page>) -> bool {
        if value == self.current {
            return false;
        }
        if self.limit > 0 {
            if self.undo.len() == self.limit {
                self.undo.remove(0);
            }
            self.undo.push(self.current.clone());
        }
        self.current = value;
        self.redo.clear();
        self.trim();
        true
    }
    fn undo(&mut self) -> bool {
        if let Some(v) = self.undo.pop() {
            if self.limit > 0 {
                if self.redo.len() == self.limit {
                    self.redo.remove(0);
                }
                self.redo.push(self.current.clone());
            }
            self.current = v;
            self.trim();
            true
        } else {
            false
        }
    }
    fn redo(&mut self) -> bool {
        if let Some(v) = self.redo.pop() {
            if self.limit > 0 {
                if self.undo.len() == self.limit {
                    self.undo.remove(0);
                }
                self.undo.push(self.current.clone());
            }
            self.current = v;
            self.trim();
            true
        } else {
            false
        }
    }
    fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    fn is_dirty(&self) -> bool {
        self.current != self.saved
    }
    fn mark_saved_snapshot(&mut self, snapshot: Vec<Page>) {
        self.saved = snapshot;
        self.trim();
    }
}
pub struct SaveState(Vec<Page>);

pub struct ScanDocument {
    history: PageHistory,
    next_id: u64,
}
impl Default for ScanDocument {
    fn default() -> Self {
        Self::new()
    }
}
impl ScanDocument {
    pub fn new() -> Self {
        Self {
            history: PageHistory::new(Vec::new(), 5),
            next_id: 1,
        }
    }
    pub fn pages(&self) -> &[Page] {
        self.history.current()
    }
    /// Remaining acquisition budget before transient processing buffers.
    pub fn acquisition_capacity(&self) -> (usize, usize) {
        let pixels = self.pages().iter().map(|p| p.pixels.len()).sum::<usize>();
        let overhead = std::mem::size_of::<Page>() * MAX_PAGES + 65536;
        let bytes = MAX_BYTES.saturating_sub(pixels).min(
            MAX_DOCUMENT_PAYLOAD
                .saturating_sub(PageHistory::measure(std::iter::once(&self.history.current)))
                .saturating_sub(overhead),
        );
        (bytes, MAX_PAGES.saturating_sub(self.pages().len()))
    }
    /// A replacement can reuse the target page's current-document allocation and slot.
    pub fn replacement_capacity(&self, target: u64) -> Result<(usize, usize), String> {
        if !self.pages().iter().any(|page| page.id == target) {
            return Err("The page to rescan is no longer in the project".into());
        }
        let candidate = Self {
            history: PageHistory::new(
                self.pages()
                    .iter()
                    .filter(|page| page.id != target)
                    .cloned()
                    .collect(),
                0,
            ),
            next_id: self.next_id,
        };
        Ok(candidate.acquisition_capacity())
    }
    /// Replace the captured page identity with the first acquired image; append additional
    /// feeder images, matching the macOS rescan workflow. Validate the whole batch first.
    pub fn replace_acquired_page(
        &mut self,
        target: u64,
        images: Vec<(u32, u32, Vec<u8>, u32, u32)>,
    ) -> Result<usize, String> {
        let index = self
            .pages()
            .iter()
            .position(|page| page.id == target)
            .ok_or("The page to rescan is no longer in the project")?;
        if images.is_empty() {
            return Ok(index);
        }
        let mut pages = self.pages().to_vec();
        pages.remove(index);
        let appended = pages.len();
        let mut candidate = Self {
            history: PageHistory::new(pages, 0),
            next_id: self.next_id,
        };
        candidate.add_pages_with_dpi(images)?;
        let mut pages = candidate.pages().to_vec();
        let first = pages.remove(appended);
        pages.insert(index, first);
        self.next_id = candidate.next_id;
        self.history.apply(pages);
        Ok(index)
    }

    pub fn add_rgba(&mut self, width: u32, height: u32, pixels: Vec<u8>) -> Result<(), String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or("invalid dimensions")?;
        if width == 0
            || height == 0
            || width > 10000
            || height > 10000
            || pixels.len() != len
            || len > MAX_BYTES
            || self.pages().len() >= MAX_PAGES
            || self.pages().iter().map(|p| p.pixels.len()).sum::<usize>() + len > MAX_BYTES
        {
            return Err("invalid image or page/memory limit exceeded".into());
        }
        let mut pages = self.pages().to_vec();
        let id = self.next_id;
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or("page identity limit exceeded")?;
        pages.push(Page {
            id,
            ocr_language: String::new(),
            width,
            height,
            dpi_x: 150,
            dpi_y: 150,
            pixels: pixels.into(),
            words: Arc::from([]),
        });
        if PageHistory::measure(std::iter::once(&pages)) > MAX_DOCUMENT_PAYLOAD {
            return Err("document memory limit exceeded".into());
        }
        self.next_id = next_id;
        self.history.apply(pages);
        Ok(())
    }
    /// Validate and add acquired pages as one history entry.
    pub fn add_pages(&mut self, pages: Vec<(u32, u32, Vec<u8>)>) -> Result<(), String> {
        let mut candidate = Self {
            history: PageHistory::new(self.pages().to_vec(), 5),
            next_id: self.next_id,
        };
        for (width, height, pixels) in pages {
            candidate.add_rgba(width, height, pixels)?;
        }
        self.next_id = candidate.next_id;
        self.history.apply(candidate.pages().to_vec());
        Ok(())
    }
    /// Import pages and their physical resolutions as a single undoable transaction.
    pub fn add_pages_with_dpi(
        &mut self,
        pages: Vec<(u32, u32, Vec<u8>, u32, u32)>,
    ) -> Result<(), String> {
        let mut candidate = Self {
            history: PageHistory::new(self.pages().to_vec(), 5),
            next_id: self.next_id,
        };
        for (w, h, pixels, x, y) in pages {
            candidate.add_rgba(w, h, pixels)?;
            let i = candidate.pages().len() - 1;
            candidate.set_dpi(i, x, y)?;
        }
        self.next_id = candidate.next_id;
        self.history.apply(candidate.pages().to_vec());
        Ok(())
    }
    /// Set physical resolution without changing pixels; part of undoable project state.
    pub fn set_dpi(&mut self, index: usize, x: u32, y: u32) -> Result<(), String> {
        if !(1..=9600).contains(&x) || !(1..=9600).contains(&y) {
            return Err("Resolution must be 1–9600 DPI".into());
        }
        let mut pages = self.pages().to_vec();
        let page = pages.get_mut(index).ok_or("page index out of range")?;
        page.dpi_x = x;
        page.dpi_y = y;
        self.history.apply(pages);
        Ok(())
    }
    pub fn delete(&mut self, index: usize) -> Result<(), String> {
        if index >= self.pages().len() {
            return Err("page index out of range".into());
        }
        let mut p = self.pages().to_vec();
        p.remove(index);
        self.history.apply(p);
        Ok(())
    }
    pub fn move_page(&mut self, from: usize, to: usize) -> Result<(), String> {
        if from >= self.pages().len() || to >= self.pages().len() {
            return Err("page index out of range".into());
        }
        let mut p = self.pages().to_vec();
        let x = p.remove(from);
        p.insert(to, x);
        self.history.apply(p);
        Ok(())
    }
    pub fn rotate(&mut self, index: usize) -> Result<(), String> {
        let mut p = self.pages().to_vec();
        let page = p.get_mut(index).ok_or("page index out of range")?;
        let (w, h) = (page.width as usize, page.height as usize);
        let mut out = vec![0; page.pixels.len()];
        for y in 0..h {
            for x in 0..w {
                let a = (y * w + x) * 4;
                let b = (x * h + (h - 1 - y)) * 4;
                out[b..b + 4].copy_from_slice(&page.pixels[a..a + 4]);
            }
        }
        page.width = h as u32;
        page.height = w as u32;
        std::mem::swap(&mut page.dpi_x, &mut page.dpi_y);
        page.pixels = out.into();
        page.words = Arc::from([]);
        page.ocr_language.clear();
        self.history.apply(p);
        Ok(())
    }
    pub fn undo(&mut self) -> bool {
        self.history.undo()
    }
    pub fn redo(&mut self) -> bool {
        self.history.redo()
    }
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }
    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }
    /// Save an editable, versioned project to a new destination.
    pub fn save_snapshot(&self) -> (Vec<u8>, SaveState) {
        let state = self.history.snapshot();
        let mut bytes = b"SCN42\0\x04\0".to_vec();
        bytes.extend_from_slice(&(self.pages().len() as u32).to_le_bytes());
        for page in self.pages() {
            bytes.extend_from_slice(&page.id.to_le_bytes());
            bytes.extend_from_slice(&page.width.to_le_bytes());
            bytes.extend_from_slice(&page.height.to_le_bytes());
            bytes.extend_from_slice(&page.dpi_x.to_le_bytes());
            bytes.extend_from_slice(&page.dpi_y.to_le_bytes());
            bytes.extend_from_slice(&page.pixels);
            bytes.extend_from_slice(&(page.ocr_language.len() as u32).to_le_bytes());
            bytes.extend_from_slice(page.ocr_language.as_bytes());
            bytes.extend_from_slice(&(page.words.len() as u32).to_le_bytes());
            for word in page.words.iter() {
                for n in [
                    word.x,
                    word.y,
                    word.width,
                    word.height,
                    word.text.len() as u32,
                ] {
                    bytes.extend_from_slice(&n.to_le_bytes());
                }
                bytes.extend_from_slice(word.text.as_bytes());
            }
        }
        (bytes, SaveState(state))
    }
    pub fn mark_saved_snapshot(&mut self, state: SaveState) {
        self.history.mark_saved_snapshot(state.0);
    }
    pub fn save_project(&mut self, path: &Path) -> Result<(), String> {
        let (bytes, state) = self.save_snapshot();
        write_new(path, &bytes).map_err(|e| e.to_string())?;
        self.mark_saved_snapshot(state);
        Ok(())
    }
    /// Validate the complete input before returning a new clean document.
    pub fn open_project(path: &Path) -> Result<Self, String> {
        // v4 projects created before this release may contain up to 64 MiB of OCR data.
        const LIMIT: u64 = (MAX_BYTES + 64 * 1024 * 1024 + MAX_PAGES * 64 + 12) as u64;
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > LIMIT
            || bytes.len() < 12
            || !matches!(
                &bytes[..8],
                b"SCN42\0\x01\0" | b"SCN42\0\x02\0" | b"SCN42\0\x03\0" | b"SCN42\0\x04\0"
            )
        {
            return Err("invalid or oversized SCN42 project".into());
        }
        let read_u32 = |pos: usize| -> Result<u32, String> {
            Ok(u32::from_le_bytes(
                bytes
                    .get(pos..pos + 4)
                    .ok_or("truncated project")?
                    .try_into()
                    .unwrap(),
            ))
        };
        let version = bytes[6];
        let count = read_u32(8)? as usize;
        if count > MAX_PAGES {
            return Err("page limit exceeded".into());
        }
        let mut pos = 12usize;
        let mut doc = Self::new();
        let mut ids = std::collections::HashSet::new();
        for _ in 0..count {
            let id = if version >= 4 {
                let end = pos.checked_add(8).ok_or("invalid id")?;
                let id = u64::from_le_bytes(
                    bytes
                        .get(pos..end)
                        .ok_or("truncated project")?
                        .try_into()
                        .unwrap(),
                );
                pos = end;
                id
            } else {
                doc.next_id
            };
            if id == 0 || !ids.insert(id) {
                return Err("invalid or duplicate page identity".into());
            }
            let width = read_u32(pos)?;
            let height = read_u32(pos + 4)?;
            pos += 8;
            let (dpi_x, dpi_y) = if version >= 3 {
                let x = read_u32(pos)?;
                let y = read_u32(pos + 4)?;
                pos += 8;
                (x, y)
            } else {
                (150, 150)
            };
            if !(1..=9600).contains(&dpi_x) || !(1..=9600).contains(&dpi_y) {
                return Err("invalid page resolution".into());
            }
            let len = (width as usize)
                .checked_mul(height as usize)
                .and_then(|n| n.checked_mul(4))
                .ok_or("invalid dimensions")?;
            if len > MAX_BYTES {
                return Err("page limit exceeded".into());
            }
            let end = pos.checked_add(len).ok_or("invalid length")?;
            let pixels = bytes.get(pos..end).ok_or("truncated project")?.to_vec();
            doc.add_rgba(width, height, pixels)?;
            {
                let mut pages = doc.pages().to_vec();
                pages.last_mut().unwrap().id = id;
                doc.history.apply(pages);
            }
            doc.next_id = doc
                .next_id
                .max(id.checked_add(1).ok_or("page identity limit exceeded")?);
            doc.set_dpi(doc.pages().len() - 1, dpi_x, dpi_y)?;
            pos = end;
            if version >= 4 {
                let n = read_u32(pos)? as usize;
                pos += 4;
                if n > 256 {
                    return Err("OCR language too long".into());
                }
                let end = pos.checked_add(n).ok_or("invalid OCR language")?;
                let language =
                    std::str::from_utf8(bytes.get(pos..end).ok_or("truncated OCR language")?)
                        .map_err(|e| e.to_string())?
                        .to_string();
                if !language
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+' || c == '-')
                {
                    return Err("invalid OCR language".into());
                }
                let mut pages = doc.pages().to_vec();
                pages.last_mut().unwrap().ocr_language = language;
                doc.history.apply(pages);
                pos = end;
            }
            if version >= 2 {
                let count = read_u32(pos)? as usize;
                pos += 4;
                if count > 100_000 {
                    return Err("OCR word limit exceeded".into());
                }
                let mut words = Vec::with_capacity(count);
                for _ in 0..count {
                    let x = read_u32(pos)?;
                    let y = read_u32(pos + 4)?;
                    let w = read_u32(pos + 8)?;
                    let h = read_u32(pos + 12)?;
                    let n = read_u32(pos + 16)? as usize;
                    pos += 20;
                    let end = pos.checked_add(n).ok_or("invalid OCR length")?;
                    let text = std::str::from_utf8(bytes.get(pos..end).ok_or("truncated OCR")?)
                        .map_err(|e| e.to_string())?
                        .to_string();
                    if w == 0
                        || h == 0
                        || x.checked_add(w).is_none_or(|v| v > width)
                        || y.checked_add(h).is_none_or(|v| v > height)
                    {
                        return Err("invalid OCR geometry".into());
                    }
                    words.push(OcrWord {
                        text,
                        x,
                        y,
                        width: w,
                        height: h,
                    });
                    pos = end;
                }
                let mut pages = doc.pages().to_vec();
                pages.last_mut().unwrap().words = words.into();
                doc.history.apply(pages);
            }
        }
        if pos != bytes.len() {
            return Err("trailing project data".into());
        }
        if PageHistory::measure(std::iter::once(&doc.history.current)) > MAX_DOCUMENT_PAYLOAD {
            return Err("document memory limit exceeded".into());
        }
        doc.history = PageHistory::new(doc.pages().to_vec(), 5);
        Ok(doc)
    }
    pub fn place_mark(
        &mut self,
        index: usize,
        source_width: u32,
        source_height: u32,
        rgba: &[u8],
        rect: [u32; 4],
    ) -> Result<(), String> {
        let page = self.pages().get(index).ok_or("page index out of range")?;
        let [x, y, width, height] = rect;
        if source_width == 0
            || source_height == 0
            || u64::from(source_width) * u64::from(source_height) > 4_000_000
            || rgba.len() as u64 != u64::from(source_width) * u64::from(source_height) * 4
            || width == 0
            || height == 0
            || x.checked_add(width).is_none_or(|end| end > page.width)
            || y.checked_add(height).is_none_or(|end| end > page.height)
        {
            return Err("Place the mark entirely inside the page.".into());
        }
        let source = image::RgbaImage::from_raw(source_width, source_height, rgba.to_vec())
            .ok_or("Invalid mark image.")?;
        let mark = image::imageops::resize(
            &source,
            width,
            height,
            image::imageops::FilterType::Triangle,
        );
        let mut canvas = image::RgbaImage::from_raw(page.width, page.height, page.pixels.to_vec())
            .ok_or("Invalid page pixels.")?;
        image::imageops::overlay(&mut canvas, &mark, i64::from(x), i64::from(y));
        if canvas.as_raw() == page.pixels.as_ref() {
            return Ok(());
        }
        let mut pages = self.pages().to_vec();
        pages[index].pixels = canvas.into_raw().into();
        pages[index].words = Arc::from([]);
        pages[index].ocr_language.clear();
        self.history.apply(pages);
        Ok(())
    }

    pub fn flip(&mut self, index: usize, horizontal: bool) -> Result<(), String> {
        let mut pages = self.pages().to_vec();
        let page = pages.get_mut(index).ok_or("page index out of range")?;
        let (w, h) = (page.width as usize, page.height as usize);
        let mut pixels = vec![0; page.pixels.len()];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = if horizontal {
                    (w - 1 - x, y)
                } else {
                    (x, h - 1 - y)
                };
                let src = (y * w + x) * 4;
                let dst = (dy * w + dx) * 4;
                pixels[dst..dst + 4].copy_from_slice(&page.pixels[src..src + 4]);
            }
        }
        page.pixels = pixels.into();
        page.words = Arc::from([]);
        page.ocr_language.clear();
        self.history.apply(pages);
        Ok(())
    }
    /// Apply a page crop in pixel coordinates as one undoable operation.
    pub fn crop(
        &mut self,
        index: usize,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let mut pages = self.pages().to_vec();
        let p = pages.get_mut(index).ok_or("page index out of range")?;
        if width == 0
            || height == 0
            || x.checked_add(width).is_none_or(|v| v > p.width)
            || y.checked_add(height).is_none_or(|v| v > p.height)
        {
            return Err("invalid crop rectangle".into());
        }
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in y..y + height {
            let start = ((row * p.width + x) * 4) as usize;
            pixels.extend_from_slice(&p.pixels[start..start + width as usize * 4]);
        }
        p.width = width;
        p.height = height;
        p.pixels = pixels.into();
        p.words = Arc::from([]);
        p.ocr_language.clear();
        self.history.apply(pages);
        Ok(())
    }
    /// Rectify a quadrilateral given clockwise source corners (top-left first).
    pub fn perspective(
        &mut self,
        index: usize,
        corners: [(f64, f64); 4],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let other_bytes: usize = self
            .pages()
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, p)| p.pixels.len())
            .sum();
        let mut pages = self.pages().to_vec();
        let page = pages.get_mut(index).ok_or("page index out of range")?;
        if width < 2 || height < 2 || width > 10_000 || height > 10_000 {
            return Err("Invalid correction bounds".into());
        }
        let output_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Invalid correction dimensions")?;
        if output_len > MAX_BYTES
            || other_bytes
                .checked_add(output_len)
                .is_none_or(|n| n > MAX_BYTES)
        {
            return Err("Page memory limit exceeded".into());
        }
        if corners.iter().any(|(x, y)| {
            !x.is_finite()
                || !y.is_finite()
                || *x < 0.0
                || *y < 0.0
                || *x > (page.width - 1) as f64
                || *y > (page.height - 1) as f64
        }) {
            return Err("Invalid correction bounds".into());
        }
        // Solve destination-to-source projective transform with h22=1.
        let dest = [
            (0.0, 0.0),
            ((width - 1) as f64, 0.0),
            ((width - 1) as f64, (height - 1) as f64),
            (0.0, (height - 1) as f64),
        ];
        let mut a = [[0.0f64; 9]; 8];
        for i in 0..4 {
            let (x, y) = dest[i];
            let (u, v) = corners[i];
            a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
            a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
        }
        for i in 0..8 {
            let pivot = (i..8)
                .max_by(|&j, &k| a[j][i].abs().total_cmp(&a[k][i].abs()))
                .unwrap();
            if a[pivot][i].abs() < 1e-9 {
                return Err("Degenerate correction quadrilateral".into());
            }
            a.swap(i, pivot);
            let v = a[i][i];
            for k in i..9 {
                a[i][k] /= v;
            }
            for j in 0..8 {
                if j != i {
                    let v = a[j][i];
                    for k in i..9 {
                        a[j][k] -= v * a[i][k];
                    }
                }
            }
        }
        let h: Vec<f64> = a.iter().map(|r| r[8]).collect();
        let mut pixels = vec![255u8; output_len];
        for y in 0..height {
            for x in 0..width {
                let (x, y) = (x as f64, y as f64);
                let d = h[6] * x + h[7] * y + 1.0;
                if d.abs() < 1e-9 {
                    continue;
                }
                let sx = (h[0] * x + h[1] * y + h[2]) / d;
                let sy = (h[3] * x + h[4] * y + h[5]) / d;
                if sx < 0.0
                    || sy < 0.0
                    || sx > (page.width - 1) as f64
                    || sy > (page.height - 1) as f64
                {
                    continue;
                }
                let x0 = sx.floor() as u32;
                let y0 = sy.floor() as u32;
                let x1 = (x0 + 1).min(page.width - 1);
                let y1 = (y0 + 1).min(page.height - 1);
                let fx = sx - x0 as f64;
                let fy = sy - y0 as f64;
                let out = (y as usize * width as usize + x as usize) * 4;
                for c in 0..4 {
                    let v = |xx: u32, yy: u32| {
                        page.pixels[((yy * page.width + xx) * 4) as usize + c] as f64
                    };
                    pixels[out + c] = ((v(x0, y0) * (1.0 - fx) + v(x1, y0) * fx) * (1.0 - fy)
                        + (v(x0, y1) * (1.0 - fx) + v(x1, y1) * fx) * fy)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
        page.width = width;
        page.height = height;
        page.pixels = pixels.into();
        page.words = Arc::from([]);
        page.ocr_language.clear();
        if PageHistory::measure(std::iter::once(&pages)) > MAX_DOCUMENT_PAYLOAD {
            return Err("document memory limit exceeded".into());
        }
        self.history.apply(pages);
        Ok(())
    }
    /// Rotate around the page centre, expanding to fit the existing page dimensions.
    pub fn deskew(&mut self, index: usize, degrees: f64) -> Result<(), String> {
        if !degrees.is_finite() || !(-45.0..=45.0).contains(&degrees) {
            return Err("Deskew angle must be between -45 and 45 degrees".into());
        }
        let p = self.pages().get(index).ok_or("page index out of range")?;
        if p.width < 2 || p.height < 2 {
            return Err("Page is too small".into());
        }
        let (w, h) = ((p.width - 1) as f64, (p.height - 1) as f64);
        let (cx, cy) = (w / 2.0, h / 2.0);
        let angle = degrees.to_radians();
        let (sin, cos) = angle.sin_cos();
        // Largest centred inscribed rectangle keeps all sampling coordinates valid.
        let scale = (w / (w * cos.abs() + h * sin.abs())).min(h / (h * cos.abs() + w * sin.abs()));
        let map = |x: f64, y: f64| {
            let (x, y) = ((x - cx) * scale, (y - cy) * scale);
            (
                (cx + x * cos - y * sin).clamp(0.0, w),
                (cy + x * sin + y * cos).clamp(0.0, h),
            )
        };
        let corners = [map(0.0, 0.0), map(w, 0.0), map(w, h), map(0.0, h)];
        self.perspective(index, corners, p.width, p.height)
    }
    /// Convert a page to grayscale or thresholded black and white.
    pub fn document_cleanup(&mut self, index: usize, threshold: Option<u8>) -> Result<(), String> {
        let mut pages = self.pages().to_vec();
        let page = pages.get_mut(index).ok_or("page index out of range")?;
        page.words = Arc::from([]);
        page.ocr_language.clear();
        for p in Arc::make_mut(&mut page.pixels).chunks_exact_mut(4) {
            let gray =
                ((u32::from(p[0]) * 2126 + u32::from(p[1]) * 7152 + u32::from(p[2]) * 722 + 5000)
                    / 10000) as u8;
            let gray = threshold.map_or(gray, |t| if gray >= t { 255 } else { 0 });
            p[0] = gray;
            p[1] = gray;
            p[2] = gray;
        }
        self.history.apply(pages);
        Ok(())
    }
    /// Commit all pages as one history entry, only if every submitted page still matches.
    pub fn apply_ocr_batch(
        &mut self,
        batch: Vec<(Page, Vec<OcrWord>, String)>,
    ) -> Result<(), String> {
        if batch.is_empty() {
            return Err("No pages to recognize".into());
        }
        let mut pages = self.pages().to_vec();
        let mut ids = std::collections::HashSet::new();
        let mut ocr_bytes = 0usize;
        for (source, words, language) in batch {
            for word in &words {
                ocr_bytes = ocr_bytes
                    .checked_add(word.text.len() + 20)
                    .ok_or("OCR output too large")?;
            }
            if ocr_bytes > MAX_OCR_BYTES {
                return Err("OCR output too large".into());
            }
            if !ids.insert(source.id) {
                return Err("Duplicate OCR page".into());
            }
            if language.is_empty()
                || language.len() > 256
                || !language
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+' || c == '-')
            {
                return Err("Invalid OCR language".into());
            }
            let page = pages
                .iter_mut()
                .find(|p| p.id == source.id)
                .ok_or("page no longer exists")?;
            if *page != source {
                return Err("page changed while recognition was running".into());
            }
            if words.len() > 100_000
                || words.iter().any(|w| {
                    w.text.is_empty()
                        || w.width == 0
                        || w.height == 0
                        || w.x.checked_add(w.width).is_none_or(|v| v > page.width)
                        || w.y.checked_add(w.height).is_none_or(|v| v > page.height)
                })
            {
                return Err("Invalid OCR result".into());
            }
            page.words = words.into();
            page.ocr_language = language;
        }
        let stored_bytes = pages
            .iter()
            .try_fold(0usize, |sum, p| {
                p.words
                    .iter()
                    .try_fold(sum.checked_add(p.ocr_language.len())?, |n, w| {
                        n.checked_add(w.text.len())?.checked_add(20)
                    })
            })
            .ok_or("OCR output too large")?;
        if stored_bytes > MAX_OCR_BYTES
            || PageHistory::measure(std::iter::once(&pages)) > MAX_DOCUMENT_PAYLOAD
        {
            return Err("OCR output exceeds document memory limit".into());
        }
        self.history.apply(pages);
        Ok(())
    }
    pub fn apply_ocr(
        &mut self,
        index: usize,
        source: &Page,
        words: Vec<OcrWord>,
    ) -> Result<(), String> {
        if self.pages().get(index).map(|p| p.id) != Some(source.id) {
            return Err("page changed while recognition was running".into());
        }
        self.apply_ocr_batch(vec![(source.clone(), words, "und".into())])
    }
    pub fn recognized_text(&self) -> String {
        self.pages()
            .iter()
            .map(|p| {
                p.words
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    /// Execute Tesseract with cancellation and return validated word geometry.
    pub fn recognize_page(
        page: &Page,
        executable: &str,
        language: &str,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<OcrWord>, String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        if language.is_empty()
            || !language
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+')
        {
            return Err("Invalid Tesseract language".into());
        }
        if executable.trim().is_empty() {
            return Err("Enter the path to the installed Tesseract executable".into());
        }
        let mut child = Command::new(executable)
            .args(["stdin", "stdout", "-l", language, "tsv"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start Tesseract at {executable}: {e}. Install Tesseract with the required language data, then enter its executable path."))?;
        let mut ppm = format!("P6\n{} {}\n255\n", page.width, page.height).into_bytes();
        for p in page.pixels.chunks_exact(4) {
            let a = u32::from(p[3]);
            for c in &p[..3] {
                ppm.push(((u32::from(*c) * a + 255 * (255 - a) + 127) / 255) as u8);
            }
        }
        let mut stdin = child.stdin.take().ok_or("OCR input unavailable")?;
        let stdout = child.stdout.take().ok_or("OCR output unavailable")?;
        let stderr = child.stderr.take().ok_or("OCR diagnostics unavailable")?;
        let writer = std::thread::spawn(move || stdin.write_all(&ppm));
        let reader = std::thread::spawn(move || {
            let mut data = Vec::new();
            stdout
                .take(32 * 1024 * 1024 + 1)
                .read_to_end(&mut data)
                .map(|_| data)
        });
        let errors = std::thread::spawn(move || {
            let mut data = Vec::new();
            stderr
                .take(1024 * 1024 + 1)
                .read_to_end(&mut data)
                .map(|_| data)
        });
        let start = std::time::Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = writer.join();
                    let _ = reader.join();
                    let _ = errors.join();
                    return Err(format!("OCR process monitoring failed: {e}"));
                }
            }
            if cancel.load(std::sync::atomic::Ordering::Relaxed)
                || start.elapsed() >= std::time::Duration::from_secs(60)
            {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                let _ = reader.join();
                let _ = errors.join();
                return Err("OCR cancelled or timed out".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let written = writer.join().map_err(|_| "OCR input worker failed")?;
        let output = reader
            .join()
            .map_err(|_| "OCR output worker failed")?
            .map_err(|e| e.to_string())?;
        let diagnostics = errors
            .join()
            .map_err(|_| "OCR diagnostics worker failed")?
            .map_err(|e| e.to_string())?;
        if output.len() > 32 * 1024 * 1024 || diagnostics.len() > 1024 * 1024 {
            return Err("OCR output exceeds limits".into());
        }
        if !status.success() {
            return Err(format!(
                "Tesseract failed: {}",
                String::from_utf8_lossy(&diagnostics)
            ));
        }
        written.map_err(|e| e.to_string())?;
        let text = String::from_utf8(output).map_err(|e| e.to_string())?;
        let mut words = Vec::new();
        for line in text.lines().skip(1) {
            let fields: Vec<_> = line.splitn(12, '\t').collect();
            if fields.len() != 12 || fields[0] != "5" || fields[11].trim().is_empty() {
                continue;
            }
            let parse = |i: usize| {
                fields[i]
                    .parse::<u32>()
                    .map_err(|_| "Invalid Tesseract geometry".to_string())
            };
            let (x, y, w, h) = (parse(6)?, parse(7)?, parse(8)?, parse(9)?);
            if w == 0
                || h == 0
                || x.checked_add(w).is_none_or(|v| v > page.width)
                || y.checked_add(h).is_none_or(|v| v > page.height)
            {
                return Err("Invalid Tesseract geometry".into());
            }
            words.push(OcrWord {
                text: fields[11].to_string(),
                x,
                y,
                width: w,
                height: h,
            });
            if words.len() > 100_000 {
                return Err("OCR word limit exceeded".into());
            }
        }
        Ok(words)
    }

}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn perspective_limits_are_atomic_and_boundary_roundtrips() {
        let mut d = ScanDocument::new();
        d.add_rgba(2, 2, vec![255; 16]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let before = dir.path().join("before.scn42");
        d.save_project(&before).unwrap();
        let source = d.pages().to_vec();
        let can_undo = d.can_undo();
        let can_redo = d.can_redo();
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for (w, h) in [
            (10001, 2),
            (2, 10001),
            (u32::MAX, u32::MAX),
            (u32::MAX, 2),
            (2, u32::MAX),
        ] {
            assert!(d.perspective(0, corners, w, h).is_err());
            assert_eq!(d.pages(), source);
            assert!(!d.is_dirty());
            assert_eq!(d.can_undo(), can_undo);
            assert_eq!(d.can_redo(), can_redo);
        }
        d.perspective(0, corners, 10000, 2).unwrap();
        let path = dir.path().join("boundary.scn42");
        d.save_project(&path).unwrap();
        let reopened = ScanDocument::open_project(&path).unwrap();
        assert_eq!(reopened.pages(), d.pages());
    }
    #[test]
    fn multiple_a4_pages_share_snapshots_and_pixel_edits_are_isolated() {
        let (width, height) = (2480, 3508);
        let len = width as usize * height as usize * 4;
        let mut first = vec![255; len];
        first[1] = 0;
        let mut d = ScanDocument::new();
        d.add_rgba(width, height, first).unwrap();
        d.add_rgba(width, height, vec![255; len]).unwrap();
        let (remaining, slots) = d.acquisition_capacity();
        assert_eq!(remaining, MAX_BYTES - 2 * len);
        assert_eq!(slots, 30);
        let original0 = d.pages()[0].pixels.clone();
        let original1 = d.pages()[1].pixels.clone();
        d.set_dpi(0, 300, 300).unwrap();
        d.set_dpi(1, 300, 300).unwrap();
        let source = d.pages().to_vec();
        let words = vec![OcrWord {
            text: "hello".into(),
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        }];
        d.apply_ocr_batch(vec![(source[0].clone(), words, "eng".into())])
            .unwrap();
        assert!(Arc::ptr_eq(&original0, &d.pages()[0].pixels));
        assert!(Arc::ptr_eq(&original1, &d.pages()[1].pixels));
        assert!(d.history.retained_bytes() < len * 2 + 1024 * 1024);
        d.document_cleanup(0, None).unwrap();
        assert!(!Arc::ptr_eq(&original0, &d.pages()[0].pixels));
        assert!(Arc::ptr_eq(&original1, &d.pages()[1].pixels));
        assert_eq!(&original0[..4], &[255, 0, 255, 255]);
        assert_ne!(&d.pages()[0].pixels[..4], &original0[..4]);
        assert!(d.undo());
        assert!(Arc::ptr_eq(&original0, &d.pages()[0].pixels));
        assert!(d.redo());
        assert_ne!(&d.pages()[0].pixels[..4], &original0[..4]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("multipage.scn42");
        d.save_project(&path).unwrap();
        let reopened = ScanDocument::open_project(&path).unwrap();
        assert_eq!(reopened.pages(), d.pages());
        assert!(!reopened.is_dirty());
    }
    #[test]
    fn history_evicts_oldest_snapshots_to_fit_budget() {
        let mut d = ScanDocument::new();
        let mut pixels = vec![255; 64 * 64 * 4];
        pixels[0] = 0;
        d.add_rgba(64, 64, pixels).unwrap();
        let saved = d.history.snapshot();
        d.history.mark_saved_snapshot(saved);
        let initial = d.history.retained_bytes();
        d.history.budget = initial + 2 * 64 * 64 * 4 + 4096;
        for _ in 0..5 {
            d.flip(0, true).unwrap();
        }
        assert!(d.history.retained_bytes() <= d.history.budget);
        assert!(d.history.undo.len() < 5);
        assert!(d.can_undo());
        let before = d.pages()[0].pixels.clone();
        assert!(d.undo());
        assert!(!Arc::ptr_eq(&before, &d.pages()[0].pixels));
        assert!(d.redo());
        assert!(Arc::ptr_eq(&before, &d.pages()[0].pixels));
    }
    #[test]
    fn batch_ocr_is_one_history_entry_with_stable_ids_and_project_roundtrip() {
        let mut d = ScanDocument::new();
        d.add_rgba(2, 1, vec![255; 8]).unwrap();
        d.add_rgba(2, 1, vec![250; 8]).unwrap();
        let ids: Vec<_> = d.pages().iter().map(|p| p.id).collect();
        assert_ne!(ids[0], ids[1]);
        let dir = tempfile::tempdir().unwrap();
        let initial = dir.path().join("before.scn42");
        d.save_project(&initial).unwrap();
        let pages = d.pages().to_vec();
        let word = |text: &str| {
            vec![OcrWord {
                text: text.into(),
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            }]
        };
        d.apply_ocr_batch(vec![
            (pages[0].clone(), word("Hello"), "eng".into()),
            (pages[1].clone(), word("Привет"), "rus".into()),
        ])
        .unwrap();
        assert!(d.is_dirty());
        assert_eq!(d.pages()[0].ocr_language, "eng");
        assert_eq!(d.pages()[1].ocr_language, "rus");
        let project = dir.path().join("after.scn42");
        d.save_project(&project).unwrap();
        let reopened = ScanDocument::open_project(&project).unwrap();
        assert_eq!(reopened.pages(), d.pages());
        assert!(d.undo());
        assert!(d
            .pages()
            .iter()
            .all(|p| p.words.is_empty() && p.ocr_language.is_empty()));
        assert!(d.redo());
        assert_eq!(d.pages(), reopened.pages());
        let stale = d.pages().to_vec();
        d.delete(0).unwrap();
        d.add_rgba(2, 1, vec![255; 8]).unwrap();
        assert!(!ids.contains(&d.pages()[1].id));
        let before = d.pages().to_vec();
        assert!(d
            .apply_ocr_batch(vec![
                (stale[0].clone(), word("late"), "eng".into()),
                (stale[1].clone(), word("late"), "eng".into())
            ])
            .is_err());
        assert_eq!(d.pages(), before);
    }
    #[test]
    fn legacy_projects_migrate_with_stable_page_ids_and_words() {
        let dir = tempfile::tempdir().unwrap();
        for version in 1u8..=3 {
            let path = dir.path().join(format!("v{version}.scn42"));
            let mut bytes = b"SCN42\0".to_vec();
            bytes.extend_from_slice(&[version, 0]);
            bytes.extend_from_slice(&2u32.to_le_bytes());
            for _ in 0..2 {
                bytes.extend_from_slice(&1u32.to_le_bytes());
                bytes.extend_from_slice(&1u32.to_le_bytes());
                if version >= 3 {
                    bytes.extend_from_slice(&300u32.to_le_bytes());
                    bytes.extend_from_slice(&150u32.to_le_bytes());
                }
                bytes.extend_from_slice(&[255; 4]);
                if version >= 2 {
                    bytes.extend_from_slice(&1u32.to_le_bytes());
                    for v in [0u32, 0, 1, 1, 1] {
                        bytes.extend_from_slice(&v.to_le_bytes());
                    }
                    bytes.push(b'a');
                }
            }
            std::fs::write(&path, bytes).unwrap();
            let mut d = ScanDocument::open_project(&path).unwrap();
            assert_ne!(d.pages()[0].id, d.pages()[1].id);
            assert!(d.pages().iter().all(|p| p.ocr_language.is_empty()));
            assert_eq!(d.pages()[0].words.len(), if version >= 2 { 1 } else { 0 });
            let output = dir.path().join(format!("migrated{version}.scn42"));
            d.save_project(&output).unwrap();
            let reopened = ScanDocument::open_project(&output).unwrap();
            assert_eq!(d.pages(), reopened.pages());
        }
    }
    #[test]
    fn compressed_pdf_keeps_page_and_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = ScanDocument::new();
        d.add_rgba(20, 20, vec![255; 1600]).unwrap();
        let source = d.pages()[0].clone();
        d.apply_ocr(
            0,
            &source,
            vec![OcrWord {
                text: "Привет".into(),
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            }],
        )
        .unwrap();
        let path = dir.path().join("compressed.pdf");
        d.export_pdf_compressed(&path, true).unwrap();
        let doc = lopdf::Document::load(&path).unwrap();
        assert_eq!(doc.get_pages().len(), 1);
        if std::process::Command::new("pdftotext")
            .arg("-v")
            .output()
            .is_ok()
        {
            let output = std::process::Command::new("pdftotext")
                .args(["-enc", "UTF-8"])
                .arg(&path)
                .arg("-")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("Привет"),
                "{:?}",
                output.stdout
            );
        }
    }
    #[test]
    fn pdf_embeds_font_only_for_ocr_pages() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = ScanDocument::new();
        d.add_rgba(64, 32, vec![255; 64 * 32 * 4]).unwrap();
        let image_only = dir.path().join("image-only.pdf");
        d.export_pdf_compressed(&image_only, true).unwrap();
        assert!(fs::metadata(&image_only).unwrap().len() < 8 * 1024);
        let pdf = Document::load(&image_only).unwrap();
        let page = *pdf.get_pages().values().next().unwrap();
        let resources = pdf
            .get_dictionary(page)
            .unwrap()
            .get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap();
        assert!(resources.get(b"Font").is_err());
        assert!(!pdf.objects.values().any(|o| o
            .as_stream()
            .is_ok_and(|s| s.dict.get(b"Length1").is_ok())));

        d.add_rgba(64, 32, vec![255; 64 * 32 * 4]).unwrap();
        let source = d.pages()[1].clone();
        d.apply_ocr(
            1,
            &source,
            vec![OcrWord {
                text: "Searchable".into(),
                x: 0,
                y: 0,
                width: 60,
                height: 20,
            }],
        )
        .unwrap();
        let searchable = dir.path().join("searchable.pdf");
        d.export_pdf_compressed(&searchable, true).unwrap();
        assert!(fs::metadata(&searchable).unwrap().len() < 64 * 1024);
        let pdf = Document::load(&searchable).unwrap();
        let fonts: Vec<_> = pdf
            .get_pages()
            .values()
            .map(|&id| {
                pdf.get_dictionary(id)
                    .unwrap()
                    .get(b"Resources")
                    .unwrap()
                    .as_dict()
                    .unwrap()
                    .get(b"Font")
                    .is_ok()
            })
            .collect();
        assert_eq!(fonts, [false, true]);
        let text = pdf.extract_text(&[2]).unwrap();
        assert!(text.contains("Searchable"), "{text:?}");
    }
    #[test]
    fn dpi_and_perspective_roundtrip_undo() {
        let mut d = ScanDocument::new();
        d.add_rgba(3, 2, vec![255; 24]).unwrap();
        d.set_dpi(0, 300, 150).unwrap();
        d.perspective(0, [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)], 3, 2)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.scn42");
        d.save_project(&path).unwrap();
        let mut reopened = ScanDocument::open_project(&path).unwrap();
        assert_eq!(
            (reopened.pages()[0].dpi_x, reopened.pages()[0].dpi_y),
            (300, 150)
        );
        reopened.rotate(0).unwrap();
        assert_eq!(
            (reopened.pages()[0].dpi_x, reopened.pages()[0].dpi_y),
            (150, 300)
        );
        assert!(reopened.undo());
        assert_eq!(
            (reopened.pages()[0].dpi_x, reopened.pages()[0].dpi_y),
            (300, 150)
        );
    }
    #[test]
    fn ocr_roundtrip_and_stale_page_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = ScanDocument::new();
        d.add_rgba(2, 2, vec![255; 16]).unwrap();
        let source = d.pages()[0].clone();
        let words = vec![OcrWord {
            text: "Привет".into(),
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        }];
        d.apply_ocr(0, &source, words.clone()).unwrap();
        let project = dir.path().join("ocr.scn42");
        d.save_project(&project).unwrap();
        let mut reopened = ScanDocument::open_project(&project).unwrap();
        assert_eq!(reopened.pages()[0].words.as_ref(), words.as_slice());
        reopened
            .export_pdf(&dir.path().join("searchable.pdf"))
            .unwrap();
        if std::process::Command::new("pdftotext")
            .arg("-v")
            .output()
            .is_ok()
        {
            let extracted = std::process::Command::new("pdftotext")
                .args(["-enc", "UTF-8"])
                .arg(dir.path().join("searchable.pdf"))
                .arg("-")
                .output()
                .unwrap();
            assert!(
                extracted.status.success(),
                "pdftotext failed: status={} stderr={}",
                extracted.status,
                String::from_utf8_lossy(&extracted.stderr)
            );
            assert!(
                String::from_utf8_lossy(&extracted.stdout).contains("Привет"),
                "Unicode extraction mismatch: stdout={:?}, bytes={:02x?}, stderr={}",
                String::from_utf8_lossy(&extracted.stdout),
                extracted.stdout,
                String::from_utf8_lossy(&extracted.stderr)
            );
        }
        reopened.rotate(0).unwrap();
        assert!(reopened.pages()[0].words.is_empty());
        assert!(reopened.undo());
        assert_eq!(reopened.pages()[0].words.as_ref(), words.as_slice());
        reopened.document_cleanup(0, Some(128)).unwrap();
        assert!(reopened
            .apply_ocr(
                0,
                &Page {
                    pixels: vec![0; 16].into(),
                    ..source
                },
                words
            )
            .is_err());
    }
    #[test]
    fn project_roundtrip_export_and_validation() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project.scn42");
        let mut d = ScanDocument::new();
        d.add_rgba(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        d.add_rgba(1, 1, vec![9, 10, 11, 12]).unwrap();
        d.move_page(1, 0).unwrap();
        d.flip(1, true).unwrap();
        let expected = d.pages().to_vec();
        d.save_project(&project).unwrap();
        assert!(!d.is_dirty());
        let mut reopened = ScanDocument::open_project(&project).unwrap();
        assert_eq!(reopened.pages(), expected);
        assert!(!reopened.is_dirty());
        reopened.flip(1, true).unwrap();
        assert!(reopened.is_dirty());
        reopened.export_pdf(&dir.path().join("out.pdf")).unwrap();
        assert!(reopened.is_dirty());
        assert!(reopened.undo());
        assert!(!reopened.is_dirty());
        assert!(reopened.redo());
        assert!(reopened.is_dirty());
        assert!(reopened.save_project(&project).is_err());
        assert!(reopened.is_dirty());
        let raw = fs::read(&project).unwrap();
        for bytes in [
            raw[..raw.len() - 1].to_vec(),
            [raw.clone(), vec![0]].concat(),
            b"SCN42\0\x05\0\0\0\0\0".to_vec(),
        ] {
            let bad = dir.path().join("bad.scn42");
            fs::write(&bad, bytes).unwrap();
            assert!(ScanDocument::open_project(&bad).is_err());
        }
    }
    #[test]
    fn crop_cleanup_history() {
        let mut d = ScanDocument::new();
        d.add_rgba(2, 1, vec![255, 0, 0, 255, 255, 255, 255, 255])
            .unwrap();
        d.crop(0, 0, 0, 1, 1).unwrap();
        d.document_cleanup(0, Some(128)).unwrap();
        assert_eq!(d.pages()[0].pixels.as_ref(), &[0, 0, 0, 255]);
        assert!(d.undo());
        assert_eq!(d.pages()[0].pixels.as_ref(), &[255, 0, 0, 255]);
        assert!(d.undo());
        assert_eq!(d.pages()[0].width, 2);
        assert!(d.redo());
        assert!(d.redo());
        assert_eq!(d.pages()[0].pixels.as_ref(), &[0, 0, 0, 255]);
    }
    #[test]
    fn pages_history_and_pdf() {
        let mut d = ScanDocument::new();
        assert!(d.add_rgba(2, 1, vec![0; 7]).is_err());
        d.add_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 0])
            .unwrap();
        d.add_rgba(1, 1, vec![1, 2, 3, 255]).unwrap();
        d.rotate(0).unwrap();
        assert_eq!((d.pages()[0].width, d.pages()[0].height), (1, 2));
        assert!(d.undo());
        assert_eq!(d.pages()[0].width, 2);
        assert!(d.redo());
        d.move_page(1, 0).unwrap();
        let path = std::env::temp_dir().join(format!("scn42-test-{}.pdf", std::process::id()));
        let _ = fs::remove_file(&path);
        d.export_pdf(&path).unwrap();
        assert!(d.is_dirty());
        let pdf = Document::load(&path).unwrap();
        assert_eq!(pdf.get_pages().len(), 2);
        let first = *pdf.get_pages().values().next().unwrap();
        let media = pdf
            .get_dictionary(first)
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(media[2].as_float().unwrap(), 0.48);
        assert_eq!(media[3].as_float().unwrap(), 0.48);
        let images: Vec<_> = pdf
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .filter(|s| {
                s.dict.get(b"Subtype").ok().and_then(|v| v.as_name().ok()) == Some(b"Image")
            })
            .collect();
        assert_eq!(images.len(), 2);
        assert!(images
            .iter()
            .any(|s| s.content == vec![255, 0, 0, 255, 255, 255]));
        assert!(d.export_pdf(&path).is_err());
        fs::remove_file(path).unwrap();
        d.delete(0).unwrap();
        assert!(d.is_dirty());
        assert!(d.undo());
        assert!(d.is_dirty());
    }
}

#[cfg(test)]
mod mark_tests {
    use super::*;

    #[test]
    fn marks_clear_stale_ocr_and_restore_it_with_pixels_on_undo() {
        let mut document = ScanDocument::new();
        document.add_rgba(4, 4, vec![255; 64]).unwrap();
        let source = document.pages()[0].clone();
        document
            .apply_ocr(
                0,
                &source,
                vec![OcrWord {
                    text: "Board".into(),
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 1,
                }],
            )
            .unwrap();
        let before = document.pages()[0].clone();
        document
            .place_mark(0, 1, 1, &[0, 0, 255, 128], [1, 1, 2, 2])
            .unwrap();
        assert!(document.pages()[0].words.is_empty());
        assert_eq!(&document.pages()[0].pixels[..4], &[255; 4]);
        assert!(document.undo());
        assert_eq!(document.pages()[0], before);
        assert!(document.redo());
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("marked.scn42");
        document.save_project(&path).unwrap();
        let reopened = ScanDocument::open_project(&path).unwrap();
        assert_eq!(reopened.pages(), document.pages());
    }
}

#[cfg(test)]
mod rescan_tests {
    use super::*;
    fn document() -> ScanDocument {
        let mut doc = ScanDocument::new();
        doc.add_pages_with_dpi(vec![
            (1, 1, vec![1, 2, 3, 255], 150, 150),
            (1, 1, vec![4, 5, 6, 255], 200, 300),
            (1, 1, vec![7, 8, 9, 255], 600, 600),
        ])
        .unwrap();
        let source = doc.pages()[1].clone();
        doc.apply_ocr(
            1,
            &source,
            vec![OcrWord {
                text: "old OCR".into(),
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            }],
        )
        .unwrap();
        let (_, state) = doc.save_snapshot();
        doc.mark_saved_snapshot(state);
        doc
    }
    #[test]
    fn rescan_retains_other_pages_and_replaces_target_with_new_samples_and_identity_in_one_undo_step(
    ) {
        let mut doc = document();
        let before = doc.pages().to_vec();
        let index = doc
            .replace_acquired_page(
                before[1].id,
                vec![
                    (1, 2, vec![10, 20, 30, 255, 40, 50, 60, 255], 300, 600),
                    (2, 1, vec![70, 80, 90, 255, 100, 110, 120, 255], 150, 150),
                ],
            )
            .unwrap();
        assert_eq!(index, 1);
        assert_eq!(doc.pages().len(), 4);
        assert_eq!(doc.pages()[0], before[0]);
        assert_eq!(doc.pages()[2], before[2]);
        let page = &doc.pages()[1];
        assert_eq!(
            (page.width, page.height, page.dpi_x, page.dpi_y),
            (1, 2, 300, 600)
        );
        assert!(page.words.is_empty());
        assert_ne!(page.id, before[1].id);
        let after = doc.pages().to_vec();
        assert!(doc.is_dirty());
        doc.undo();
        assert_eq!(doc.pages(), before);
        assert!(!doc.is_dirty());
        doc.redo();
        assert_eq!(doc.pages(), after);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rescan.scn42");
        doc.save_project(&path).unwrap();
        assert_eq!(ScanDocument::open_project(&path).unwrap().pages(), after);
    }
    #[test]
    fn missing_target_empty_or_invalid_batch_never_changes_the_document_or_identity_counter() {
        let mut doc = document();
        let before = doc.pages().to_vec();
        let id = doc.next_id;
        let target = before[1].id;
        assert_eq!(doc.replace_acquired_page(target, vec![]).unwrap(), 1);
        assert_eq!(doc.pages(), before);
        assert!(doc
            .replace_acquired_page(
                target,
                vec![(1, 1, vec![255; 4], 150, 150), (1, 1, vec![255; 4], 0, 150)]
            )
            .is_err());
        assert_eq!(doc.pages(), before);
        assert_eq!(doc.next_id, id);
        assert!(!doc.is_dirty());
        doc.delete(1).unwrap();
        let deleted = doc.pages().to_vec();
        assert!(doc
            .replace_acquired_page(target, vec![(1, 1, vec![255; 4], 150, 150)])
            .is_err());
        assert_eq!(doc.pages(), deleted);
        assert_eq!(doc.next_id, id);
    }
    #[test]
    fn a_full_document_can_rescan_one_page_without_an_extra_slot() {
        let mut doc = ScanDocument::new();
        for _ in 0..MAX_PAGES {
            doc.add_rgba(1, 1, vec![255; 4]).unwrap();
        }
        assert_eq!(doc.acquisition_capacity().1, 0);
        let target = doc.pages()[10].id;
        assert_eq!(doc.replacement_capacity(target).unwrap().1, 1);
        let before = doc.pages().to_vec();
        assert!(doc
            .replace_acquired_page(
                target,
                vec![
                    (1, 1, vec![1, 2, 3, 255], 150, 150),
                    (1, 1, vec![4, 5, 6, 255], 150, 150)
                ]
            )
            .is_err());
        assert_eq!(doc.pages(), before);
        doc.replace_acquired_page(target, vec![(1, 1, vec![1, 2, 3, 255], 150, 150)])
            .unwrap();
        assert_eq!(doc.pages().len(), MAX_PAGES);
        doc.undo();
        assert_eq!(doc.pages(), before);
    }

    #[test]
    fn deskew_handles_extreme_angles_without_rounding_failure() {
        let mut doc = ScanDocument::new();
        doc.add_rgba(100, 100, vec![200; 100 * 100 * 4]).unwrap();
        doc.deskew(0, -45.0).unwrap();
        doc.deskew(0, 45.0).unwrap();
    }
}
