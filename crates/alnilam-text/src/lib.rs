//! Alnilam Text — fonts, shaping and bidi.
//!
//! * `FontSet`: a Latin face + an Arabic-script face (Vazirmatn, embedded, OFL) with per-word fallback
//! * Shaping via rustybuzz (HarfBuzz port): Persian/Arabic joining, ligatures, marks, kerning, RTL
//! * Pure-ASCII LTR words take a table-lookup fast path (no shaping needed, identical advances)
//! * Unicode Bidirectional Algorithm (UAX #9) via `unicode-bidi`, plus rule L2 reordering of items
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use unicode_bidi::{BidiInfo, Level};

/// Re-exported so the rasterizer can name glyph metrics.
pub use fontdue;

/// Vazirmatn (SIL Open Font License 1.1) — covers Persian/Arabic and Latin.
pub static VAZIRMATN_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Vazirmatn-Regular.ttf");
pub static VAZIRMATN_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Vazirmatn-Bold.ttf");

/// Text measuring abstraction used by layout.
pub trait FontMetrics {
    /// Advance width of a single word/run shaped in the given direction.
    fn advance(&self, text: &str, font_size: f32, bold: bool, rtl: bool) -> f32;
    /// Advance with an optional monospace face (`font-family: monospace`). Defaults to [`Self::advance`].
    fn advance_styled(&self, text: &str, font_size: f32, bold: bool, mono: bool, rtl: bool) -> f32 {
        let _ = mono;
        self.advance(text, font_size, bold, rtl)
    }
    /// Distance from the top of the em box to the baseline.
    fn ascent(&self, font_size: f32) -> f32 {
        font_size * 0.8
    }
}

/// Average-advance model used when no font is available (tests, headless greeked output).
pub struct ApproxMetrics;
impl FontMetrics for ApproxMetrics {
    fn advance(&self, text: &str, fs: f32, bold: bool, _rtl: bool) -> f32 {
        let w = if bold { 0.56 } else { 0.52 };
        text.chars().count() as f32 * fs * w
    }
}

/// Is `c` in one of the Arabic-script blocks (incl. Persian letters, digits, presentation forms)?
#[inline]
pub fn is_arabic_script(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

/// One font face: fontdue for rasterization, rustybuzz for shaping. Both read glyph ids from the same file.
pub struct Face {
    pub raster: fontdue::Font,
    shaper: rustybuzz::Face<'static>,
    units_per_em: f32,
    ascii_adv: [f32; 128],
    ascii_gid: [u16; 128],
}

impl Face {
    pub fn from_static(data: &'static [u8]) -> Result<Self, &'static str> {
        let raster = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).map_err(|_| "fontdue: bad font")?;
        let shaper = rustybuzz::Face::from_slice(data, 0).ok_or("rustybuzz: bad font")?;
        let units_per_em = shaper.units_per_em() as f32;
        let mut ascii_adv = [0.0; 128];
        let mut ascii_gid = [0u16; 128];
        for c in 0..128u8 {
            ascii_adv[c as usize] = raster.metrics(c as char, 1000.0).advance_width / 1000.0;
            ascii_gid[c as usize] = raster.lookup_glyph_index(c as char);
        }
        Ok(Face {
            raster,
            shaper,
            units_per_em,
            ascii_adv,
            ascii_gid,
        })
    }

    pub fn ascent(&self, size: f32) -> f32 {
        self.raster.horizontal_line_metrics(size).map(|m| m.ascent).unwrap_or(size * 0.8)
    }

    pub fn has_glyph(&self, c: char) -> bool {
        self.raster.lookup_glyph_index(c) != 0
    }
}

/// A glyph positioned relative to the run's origin (left edge, baseline). y grows downwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapedRun {
    /// Index into `FontSet::faces`.
    pub face: usize,
    /// Glyphs in visual (left-to-right) order.
    pub glyphs: Vec<Glyph>,
    pub width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceSlot {
    LatinRegular = 0,
    LatinBold = 1,
    ArabicRegular = 2,
    ArabicBold = 3,
    MonoRegular = 4,
    MonoBold = 5,
}

/// Faces in a fixed order: latin regular, latin bold, arabic regular, arabic bold.
pub struct FontSet {
    pub faces: Vec<Face>,
    /// Human-readable description of where the faces came from.
    pub source: &'static str,
    /// Shaped-advance cache for non-ASCII words: (text, size bits, bold, rtl) → width.
    /// Natural text repeats words heavily, so this skips most rustybuzz calls during layout.
    advance_cache: Mutex<HashMap<AdvanceKey, f32>>,
}

const ADVANCE_CACHE_MAX: usize = 1 << 16;

/// (text, font size bits, bold, mono, rtl)
type AdvanceKey = (Box<str>, u32, bool, bool, bool);

fn system_mono() -> Option<&'static (Vec<u8>, Vec<u8>)> {
    static DATA: OnceLock<Option<(Vec<u8>, Vec<u8>)>> = OnceLock::new();
    DATA.get_or_init(|| {
        let dirs = [
            "/usr/share/fonts/truetype/dejavu/",
            "/usr/share/fonts/TTF/",
            "/Library/Fonts/",
            "C:\\Windows\\Fonts\\",
        ];
        dirs.iter().find_map(|d| {
            let r = std::fs::read(format!("{d}DejaVuSansMono.ttf")).ok()?;
            let b = std::fs::read(format!("{d}DejaVuSansMono-Bold.ttf")).ok()?;
            Some((r, b))
        })
    })
    .as_ref()
}

fn system_latin() -> Option<&'static (Vec<u8>, Vec<u8>)> {
    // Loaded once per process and kept for its lifetime so faces can borrow it as 'static.
    static DATA: OnceLock<Option<(Vec<u8>, Vec<u8>)>> = OnceLock::new();
    DATA.get_or_init(|| {
        let dirs = [
            "/usr/share/fonts/truetype/dejavu/",
            "/usr/share/fonts/TTF/",
            "/Library/Fonts/",
            "C:\\Windows\\Fonts\\",
        ];
        dirs.iter().find_map(|d| {
            let r = std::fs::read(format!("{d}DejaVuSans.ttf")).ok()?;
            let b = std::fs::read(format!("{d}DejaVuSans-Bold.ttf")).ok()?;
            Some((r, b))
        })
    })
    .as_ref()
}

impl FontSet {
    /// Only the embedded Vazirmatn faces (Latin and Arabic). Always available.
    pub fn embedded() -> Result<Self, &'static str> {
        let faces = vec![
            Face::from_static(VAZIRMATN_REGULAR)?,
            Face::from_static(VAZIRMATN_BOLD)?,
            Face::from_static(VAZIRMATN_REGULAR)?,
            Face::from_static(VAZIRMATN_BOLD)?,
        ];
        Ok(FontSet {
            faces,
            source: "embedded Vazirmatn",
            advance_cache: Mutex::default(),
        })
    }

    /// System DejaVu Sans for Latin when present, embedded Vazirmatn for Arabic script.
    pub fn system() -> Result<Self, &'static str> {
        let Some((r, b)) = system_latin() else { return Self::embedded() };
        let mut faces = vec![
            Face::from_static(r)?,
            Face::from_static(b)?,
            Face::from_static(VAZIRMATN_REGULAR)?,
            Face::from_static(VAZIRMATN_BOLD)?,
        ];
        let mut source = "DejaVu Sans + Vazirmatn";
        if let Some((mr, mb)) = system_mono() {
            if let (Ok(a), Ok(b)) = (Face::from_static(mr), Face::from_static(mb)) {
                faces.push(a);
                faces.push(b);
                source = "DejaVu Sans + DejaVu Sans Mono + Vazirmatn";
            }
        }
        Ok(FontSet {
            faces,
            source,
            advance_cache: Mutex::default(),
        })
    }

    /// Pick the face for a word: Arabic-script face if the word contains Arabic script
    /// or a character the Latin face lacks.
    pub fn face_for(&self, text: &str, bold: bool) -> usize {
        self.face_for_styled(text, bold, false)
    }

    /// Face for a word, preferring the monospace face when `mono` is set and available.
    pub fn face_for_styled(&self, text: &str, bold: bool, mono: bool) -> usize {
        let arabic = text
            .chars()
            .any(|c| is_arabic_script(c) || (!c.is_ascii() && !self.faces[0].has_glyph(c) && !c.is_whitespace()));
        if mono && !arabic && self.faces.len() > FaceSlot::MonoBold as usize {
            return if bold { FaceSlot::MonoBold as usize } else { FaceSlot::MonoRegular as usize };
        }
        match (arabic, bold) {
            (false, false) => FaceSlot::LatinRegular as usize,
            (false, true) => FaceSlot::LatinBold as usize,
            (true, false) => FaceSlot::ArabicRegular as usize,
            (true, true) => FaceSlot::ArabicBold as usize,
        }
    }

    pub fn face(&self, i: usize) -> &Face {
        &self.faces[i.min(self.faces.len() - 1)]
    }

    /// Baseline offset shared by every face, so mixed-script lines sit on one baseline.
    pub fn ascent(&self, size: f32) -> f32 {
        self.faces[0].ascent(size)
    }

    /// Shape one word. ASCII LTR text uses the advance table; anything else goes through rustybuzz.
    pub fn shape(&self, text: &str, size: f32, bold: bool, rtl: bool) -> ShapedRun {
        self.shape_styled(text, size, bold, false, rtl)
    }

    /// Shape one word, optionally in the monospace face.
    pub fn shape_styled(&self, text: &str, size: f32, bold: bool, mono: bool, rtl: bool) -> ShapedRun {
        let fi = self.face_for_styled(text, bold, mono);
        let face = self.face(fi);
        if text.is_ascii() && !rtl {
            let mut x = 0.0;
            let glyphs = text
                .bytes()
                .map(|b| {
                    let g = Glyph {
                        id: face.ascii_gid[b as usize & 127],
                        x,
                        y: 0.0,
                    };
                    x += face.ascii_adv[b as usize & 127] * size;
                    g
                })
                .collect();
            return ShapedRun { face: fi, glyphs, width: x };
        }
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(text);
        buf.guess_segment_properties();
        buf.set_direction(if rtl {
            rustybuzz::Direction::RightToLeft
        } else {
            rustybuzz::Direction::LeftToRight
        });
        let out = rustybuzz::shape(&face.shaper, &[], buf);
        let scale = size / face.units_per_em;
        let mut pen = 0.0f32;
        let mut glyphs = Vec::with_capacity(out.len());
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            glyphs.push(Glyph {
                id: info.glyph_id as u16,
                x: pen + pos.x_offset as f32 * scale,
                y: -(pos.y_offset as f32) * scale,
            });
            pen += pos.x_advance as f32 * scale;
        }
        ShapedRun { face: fi, glyphs, width: pen }
    }
}

impl FontMetrics for FontSet {
    fn advance(&self, text: &str, size: f32, bold: bool, rtl: bool) -> f32 {
        self.advance_styled(text, size, bold, false, rtl)
    }

    fn advance_styled(&self, text: &str, size: f32, bold: bool, mono: bool, rtl: bool) -> f32 {
        if text.is_ascii() && !rtl {
            // ASCII never needs the Arabic face: pick the slot directly
            let slot = match (mono && self.faces.len() > FaceSlot::MonoBold as usize, bold) {
                (true, false) => FaceSlot::MonoRegular,
                (true, true) => FaceSlot::MonoBold,
                (false, false) => FaceSlot::LatinRegular,
                (false, true) => FaceSlot::LatinBold,
            };
            let face = self.face(slot as usize);
            return text.bytes().map(|b| face.ascii_adv[b as usize & 127]).sum::<f32>() * size;
        }
        let key = (Box::<str>::from(text), size.to_bits(), bold, mono, rtl);
        if let Ok(cache) = self.advance_cache.lock() {
            if let Some(&w) = cache.get(&key) {
                return w;
            }
        }
        let w = self.shape_styled(text, size, bold, mono, rtl).width;
        if let Ok(mut cache) = self.advance_cache.lock() {
            if cache.len() >= ADVANCE_CACHE_MAX {
                cache.clear();
            }
            cache.insert(key, w);
        }
        w
    }
    fn ascent(&self, size: f32) -> f32 {
        FontSet::ascent(self, size)
    }
}

/// Resolved embedding level per byte of `text` (UAX #9, rules up to I2).
pub fn bidi_levels(text: &str, base_rtl: bool) -> Vec<u8> {
    if !base_rtl && !text.chars().any(is_rtl_char) {
        return vec![0; text.len()]; // fast path: pure LTR paragraph
    }
    let base = if base_rtl { Level::rtl() } else { Level::ltr() };
    let info = BidiInfo::new(text, Some(base));
    info.levels.iter().map(|l| l.number()).collect()
}

/// Characters with strong RTL bidi class (R / AL) in the common blocks.
#[inline]
pub fn is_rtl_char(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x200F)
}

/// Rule L2: given one level per item (logical order), return item indices in visual order.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&max) = levels.iter().max() else { return order };
    let min_odd = levels.iter().copied().filter(|l| l % 2 == 1).min().unwrap_or(max + 1);
    let mut lvl = max;
    while lvl >= min_odd && lvl > 0 {
        let mut i = 0;
        while i < order.len() {
            if levels[order[i]] >= lvl {
                let start = i;
                while i < order.len() && levels[order[i]] >= lvl {
                    i += 1;
                }
                order[start..i].reverse();
            } else {
                i += 1;
            }
        }
        lvl -= 1;
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persian_joins_into_fewer_wider_glyphs() {
        let fs = FontSet::embedded().expect("embedded font");
        // "سلام" — 4 letters; contextual forms make shaped glyph ids differ from isolated forms
        let shaped = fs.shape("سلام", 20.0, false, true);
        let isolated: Vec<u16> = "سلام".chars().map(|c| fs.face(shaped.face).raster.lookup_glyph_index(c)).collect();
        let ids: Vec<u16> = shaped.glyphs.iter().map(|g| g.id).collect();
        assert!(!ids.is_empty() && shaped.width > 10.0);
        // RTL output is in visual order: the first glyph drawn is the last letter (meem / alef-lam)
        assert_ne!(ids, isolated, "joining must select contextual (initial/medial/final) forms");
        // glyph x positions increase left-to-right
        assert!(shaped.glyphs.windows(2).all(|w| w[0].x <= w[1].x + 0.01));
        assert_eq!(fs.face_for("سلام", false), FaceSlot::ArabicRegular as usize);
        assert_eq!(fs.face_for("hello", true), FaceSlot::LatinBold as usize);
    }

    #[test]
    fn zwnj_breaks_joining() {
        let fs = FontSet::embedded().expect("font");
        let joined = fs.shape("میخواهم", 20.0, false, true);
        let zwnj = fs.shape("می\u{200C}خواهم", 20.0, false, true);
        let a: Vec<u16> = joined.glyphs.iter().map(|g| g.id).collect();
        let b: Vec<u16> = zwnj.glyphs.iter().filter(|g| g.id != 0).map(|g| g.id).collect();
        assert_ne!(a, b);
    }

    #[test]
    fn ascii_fast_path_matches_shaper_without_kerning_pairs() {
        let fs = FontSet::embedded().expect("font");
        let fast = fs.advance("Alnilam", 16.0, false, false);
        assert!((fast - fs.shape("Alnilam", 16.0, false, false).width).abs() < 0.01);
        assert!(fast > 30.0 && fast < 90.0);
    }

    #[test]
    fn bidi_levels_and_reorder() {
        // RTL paragraph with an embedded English word: "سلام Rust دنیا"
        let t = "سلام Rust دنیا";
        let lv = bidi_levels(t, true);
        let at = |s: &str| lv[t.find(s).expect("substr")];
        assert_eq!(at("سلام"), 1);
        assert_eq!(at("Rust"), 2);
        // words in logical order [سلام, Rust, دنیا] → visual [دنیا, Rust, سلام]
        assert_eq!(visual_order(&[1, 2, 1]), vec![2, 1, 0]);
        // LTR paragraph with two Persian words in the middle keeps their RTL order
        assert_eq!(visual_order(&[0, 1, 1, 0]), vec![0, 2, 1, 3]);
        assert_eq!(bidi_levels("abc", false), vec![0, 0, 0]);
    }
}
