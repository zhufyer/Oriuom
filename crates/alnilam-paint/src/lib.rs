//! Alnilam Paint — display list, parallel band rasterizer, glyph rendering, PNG encoding.
//!
//! The CPU rasterizer splits the surface into horizontal bands rendered on all cores
//! (`std::thread::scope`, no unsafe). The same display list will feed the wgpu backend in phase 3.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::Arc;

use alnilam_css::Color;
use alnilam_dom::NodeId;
pub use alnilam_image::Image;
pub use alnilam_layout::SharedStr;
use alnilam_layout::{Fragment, Rect};
pub use alnilam_text::FontSet;

/// Horizontal shear of synthesized oblique text (tan 12°).
const OBLIQUE_SKEW: f32 = 0.2126;

/// Decoded images by `<img>` node.
pub type ImageMap = HashMap<NodeId, Arc<Image>>;

#[derive(Debug, Clone, PartialEq)]
pub enum DisplayItem {
    Solid {
        rect: Rect,
        color: Color,
    },
    /// Per-side border: widths and colors are top, right, bottom, left.
    Border {
        rect: Rect,
        widths: [f32; 4],
        colors: [Color; 4],
    },
    Text {
        x: f32,
        y: f32,
        text: SharedStr,
        size: f32,
        bold: bool,
        /// draw with a synthetic oblique skew
        italic: bool,
        mono: bool,
        color: Color,
        rtl: bool,
        underline: bool,
    },
    /// Clip following items to `rect` (intersected with any enclosing clip) until `PopClip`.
    PushClip(Rect),
    PopClip,
    Image {
        rect: Rect,
        image: Arc<Image>,
    },
    /// Following items up to the matching `PopOpacity` form one group composited with `alpha`
    /// (CSS `opacity`). `y0..y1` bounds the group's items (rows outside are untouched).
    PushOpacity {
        alpha: f32,
        y0: f32,
        y1: f32,
    },
    PopOpacity,
}

impl DisplayItem {
    fn bounds(&self) -> (f32, f32) {
        match self {
            DisplayItem::Solid { rect, .. } | DisplayItem::Border { rect, .. } | DisplayItem::Image { rect, .. } => (rect.y, rect.y + rect.h),
            DisplayItem::Text { y, size, .. } => (*y - size * 0.3, *y + size * 1.4),
            DisplayItem::PushClip(_) | DisplayItem::PopClip | DisplayItem::PushOpacity { .. } | DisplayItem::PopOpacity => (f32::NEG_INFINITY, f32::INFINITY),
        }
    }

    /// The same item moved by `(dx, dy)`.
    pub fn translated(&self, dx: f32, dy: f32) -> DisplayItem {
        let mv = |r: &Rect| Rect {
            x: r.x + dx,
            y: r.y + dy,
            ..*r
        };
        let mut d = self.clone();
        match &mut d {
            DisplayItem::Solid { rect, .. } | DisplayItem::Border { rect, .. } | DisplayItem::Image { rect, .. } | DisplayItem::PushClip(rect) => {
                *rect = mv(rect)
            }
            DisplayItem::Text { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            DisplayItem::PushOpacity { y0, y1, .. } => {
                *y0 += dy;
                *y1 += dy;
            }
            DisplayItem::PopClip | DisplayItem::PopOpacity => {}
        }
        d
    }
}

/// Fill in the vertical extent of every opacity group from the items inside it.
fn bound_opacity_groups(dl: &mut [DisplayItem]) {
    let mut stack: Vec<(usize, f32, f32)> = Vec::new();
    for i in 0..dl.len() {
        match &dl[i] {
            DisplayItem::PushOpacity { .. } => stack.push((i, f32::INFINITY, f32::NEG_INFINITY)),
            DisplayItem::PopOpacity => {
                if let Some((at, lo, hi)) = stack.pop() {
                    if let DisplayItem::PushOpacity { y0, y1, .. } = &mut dl[at] {
                        *y0 = lo;
                        *y1 = hi;
                    }
                    if let Some(parent) = stack.last_mut() {
                        parent.1 = parent.1.min(lo);
                        parent.2 = parent.2.max(hi);
                    }
                }
            }
            DisplayItem::PushClip(_) | DisplayItem::PopClip => {}
            item => {
                let (top, bot) = item.bounds();
                if let Some(g) = stack.last_mut() {
                    g.1 = g.1.min(top);
                    g.2 = g.2.max(bot);
                }
            }
        }
    }
}

pub fn build_display_list(frags: &[Fragment]) -> Vec<DisplayItem> {
    build_display_list_with_images(frags, &ImageMap::new())
}

pub fn build_display_list_with_images(frags: &[Fragment], images: &ImageMap) -> Vec<DisplayItem> {
    let mut dl = Vec::with_capacity(frags.len());
    for f in frags {
        match f {
            Fragment::Box {
                border_box,
                background,
                border,
                border_colors,
                ..
            } => {
                if background.a > 0 && border_box.w > 0.0 && border_box.h > 0.0 {
                    dl.push(DisplayItem::Solid {
                        rect: *border_box,
                        color: *background,
                    });
                }
                if border.iter().zip(border_colors).any(|(w, c)| *w > 0.0 && c.a > 0) {
                    dl.push(DisplayItem::Border {
                        rect: *border_box,
                        widths: *border,
                        colors: *border_colors,
                    });
                }
            }
            Fragment::ClipStart { rect } => dl.push(DisplayItem::PushClip(*rect)),
            Fragment::ClipEnd => dl.push(DisplayItem::PopClip),
            Fragment::OpacityStart { alpha } => dl.push(DisplayItem::PushOpacity {
                alpha: *alpha,
                y0: 0.0,
                y1: 0.0,
            }),
            Fragment::OpacityEnd => dl.push(DisplayItem::PopOpacity),
            Fragment::LayerStart { .. }
            | Fragment::LayerEnd
            | Fragment::StickyStart { .. }
            | Fragment::StickyEnd
            | Fragment::ReparentStart { .. }
            | Fragment::ReparentEnd => {}
            Fragment::Text {
                x,
                y,
                text,
                font_size,
                bold,
                italic,
                mono,
                color,
                rtl,
                underline,
                ..
            } => {
                if color.a > 0 {
                    dl.push(DisplayItem::Text {
                        x: *x,
                        y: *y,
                        text: text.clone(),
                        size: *font_size,
                        bold: *bold,
                        italic: *italic,
                        mono: *mono,
                        color: *color,
                        rtl: *rtl,
                        underline: *underline,
                    });
                }
            }
            Fragment::Image { node, rect } => {
                if let Some(img) = images.get(node) {
                    if rect.w >= 0.5 && rect.h >= 0.5 {
                        dl.push(DisplayItem::Image {
                            rect: *rect,
                            image: Arc::clone(img),
                        });
                    }
                }
            }
        }
    }
    if dl.iter().any(|d| matches!(d, DisplayItem::PushOpacity { .. })) {
        bound_opacity_groups(&mut dl);
    }
    dl
}

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// RGBA8
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: usize, height: usize, bg: Color) -> Self {
        let mut pixels = vec![0u8; width * height * 4];
        for p in pixels.as_chunks_mut::<4>().0 {
            p.copy_from_slice(&[bg.r, bg.g, bg.b, 255]);
        }
        Canvas { width, height, pixels }
    }

    /// Rasterize the display list in parallel horizontal bands.
    pub fn paint(&mut self, dl: &[DisplayItem], fonts: Option<&FontSet>) {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(16);
        let rows_per_band = self.height.div_ceil(threads).max(32);
        let w = self.width;
        std::thread::scope(|sc| {
            for (bi, band) in self.pixels.chunks_mut(rows_per_band * w * 4).enumerate() {
                let y0 = bi * rows_per_band;
                sc.spawn(move || {
                    let rows = band.len() / (w * 4);
                    let mut b = Band {
                        px: band,
                        w,
                        y0,
                        y1: y0 + rows,
                        clip: Vec::new(),
                        groups: Vec::new(),
                        glyphs: HashMap::new(),
                    };
                    for item in dl {
                        let (top, bot) = item.bounds();
                        if bot < y0 as f32 || top > b.y1 as f32 {
                            continue; // culled: not in this band
                        }
                        b.draw(item, fonts);
                    }
                });
            }
        });
    }

    pub fn encode_png(&self) -> Vec<u8> {
        encode_png(self.width as u32, self.height as u32, &self.pixels)
    }
}

/// Rasterized glyph cache key: (face, glyph id, size bits).
type GlyphKey = (usize, u16, u32);

struct Band<'a> {
    px: &'a mut [u8],
    w: usize,
    y0: usize,
    y1: usize,
    /// Clip stack in device pixels: (x0, y0, x1, y1), each entry already intersected with its parent.
    clip: Vec<(i32, i32, i32, i32)>,
    /// Open opacity groups: alpha, first band-local row, and the saved backdrop of their rows.
    groups: Vec<(f32, usize, Vec<u8>)>,
    glyphs: HashMap<GlyphKey, (alnilam_text::fontdue::Metrics, Vec<u8>)>,
}

impl Band<'_> {
    /// Current drawable area: band ∩ clip.
    #[inline]
    fn bounds(&self) -> (i32, i32, i32, i32) {
        let (mut x0, mut y0, mut x1, mut y1) = (0, self.y0 as i32, self.w as i32, self.y1 as i32);
        if let Some(&(cx0, cy0, cx1, cy1)) = self.clip.last() {
            x0 = x0.max(cx0);
            y0 = y0.max(cy0);
            x1 = x1.min(cx1);
            y1 = y1.min(cy1);
        }
        (x0, y0, x1, y1)
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, c: Color, cov: u8) {
        let (bx0, by0, bx1, by1) = self.bounds();
        if x < bx0 || x >= bx1 || y < by0 || y >= by1 {
            return;
        }
        let a = (c.a as u32 * cov as u32) / 255;
        if a == 0 {
            return;
        }
        let i = ((y as usize - self.y0) * self.w + x as usize) * 4;
        let p = &mut self.px[i..i + 4];
        let ia = 255 - a;
        p[0] = ((c.r as u32 * a + p[0] as u32 * ia) / 255) as u8;
        p[1] = ((c.g as u32 * a + p[1] as u32 * ia) / 255) as u8;
        p[2] = ((c.b as u32 * a + p[2] as u32 * ia) / 255) as u8;
    }

    fn fill(&mut self, r: Rect, c: Color) {
        let (bx0, by0, bx1, by1) = self.bounds();
        let x0 = (r.x.round() as i32).max(bx0);
        let x1 = ((r.x + r.w).round() as i32).min(bx1);
        let y0 = (r.y.round() as i32).max(by0);
        let y1 = ((r.y + r.h).round() as i32).min(by1);
        if c.a == 255 {
            for y in y0..y1 {
                let row = (y as usize - self.y0) * self.w * 4;
                for x in x0..x1 {
                    let i = row + x as usize * 4;
                    self.px[i..i + 4].copy_from_slice(&[c.r, c.g, c.b, 255]);
                }
            }
        } else {
            for y in y0..y1 {
                for x in x0..x1 {
                    self.blend(x, y, c, 255);
                }
            }
        }
    }

    fn draw(&mut self, item: &DisplayItem, fonts: Option<&FontSet>) {
        match item {
            DisplayItem::Solid { rect, color } => self.fill(*rect, *color),
            DisplayItem::Border { rect: r, widths: w, colors: c } => {
                if w[0] > 0.0 {
                    self.fill(
                        Rect {
                            x: r.x,
                            y: r.y,
                            w: r.w,
                            h: w[0],
                        },
                        c[0],
                    );
                }
                if w[2] > 0.0 {
                    self.fill(
                        Rect {
                            x: r.x,
                            y: r.y + r.h - w[2],
                            w: r.w,
                            h: w[2],
                        },
                        c[2],
                    );
                }
                if w[3] > 0.0 {
                    self.fill(
                        Rect {
                            x: r.x,
                            y: r.y + w[0],
                            w: w[3],
                            h: (r.h - w[0] - w[2]).max(0.0),
                        },
                        c[3],
                    );
                }
                if w[1] > 0.0 {
                    self.fill(
                        Rect {
                            x: r.x + r.w - w[1],
                            y: r.y + w[0],
                            w: w[1],
                            h: (r.h - w[0] - w[2]).max(0.0),
                        },
                        c[1],
                    );
                }
            }
            DisplayItem::PushClip(r) => {
                let x0 = r.x.round() as i32;
                let y0 = r.y.round() as i32;
                let mut e = (x0, y0, (r.x + r.w).round() as i32, (r.y + r.h).round() as i32);
                if let Some(&(px0, py0, px1, py1)) = self.clip.last() {
                    e = (e.0.max(px0), e.1.max(py0), e.2.min(px1), e.3.min(py1));
                }
                self.clip.push(e);
            }
            DisplayItem::PopClip => {
                self.clip.pop();
            }
            DisplayItem::PushOpacity { alpha, y0, y1 } => {
                // the backdrop is opaque, so painting the group onto a copy of it and then mixing
                // `alpha` of the result back in is exact group compositing
                let rows = self.px.len() / (self.w * 4);
                let r0 = (y0.floor() as i64 - self.y0 as i64).clamp(0, rows as i64) as usize;
                let r1 = (y1.ceil() as i64 - self.y0 as i64 + 1).clamp(r0 as i64, rows as i64) as usize;
                let saved = self.px[r0 * self.w * 4..r1 * self.w * 4].to_vec();
                self.groups.push((alpha.clamp(0.0, 1.0), r0, saved));
            }
            DisplayItem::PopOpacity => {
                if let Some((alpha, r0, saved)) = self.groups.pop() {
                    let a = (alpha * 256.0).round() as i32;
                    let start = r0 * self.w * 4;
                    for (p, b) in self.px[start..start + saved.len()].iter_mut().zip(&saved) {
                        let (fg, bg) = (*p as i32, *b as i32);
                        *p = (bg + (((fg - bg) * a) >> 8)) as u8;
                    }
                }
            }
            DisplayItem::Text {
                x,
                y,
                text,
                size,
                bold,
                italic,
                mono,
                color,
                rtl,
                underline,
            } => {
                if *underline {
                    let thick = (size / 14.0).max(1.0);
                    let w = match fonts {
                        Some(f) => alnilam_text::FontMetrics::advance_styled(f, text, *size, *bold, *mono, *rtl),
                        None => text.chars().count() as f32 * size * 0.5,
                    };
                    let base = y + fonts.map(|f| f.ascent(*size)).unwrap_or(size * 0.8);
                    self.fill(
                        Rect {
                            x: *x,
                            y: base + size * 0.12,
                            w,
                            h: thick,
                        },
                        *color,
                    );
                }
                let Some(fs) = fonts else {
                    // no font: "greeked" text blocks so layout stays visible
                    let w = text.chars().count() as f32 * size * 0.5;
                    self.fill(
                        Rect {
                            x: *x,
                            y: y + size * 0.3,
                            w,
                            h: size * 0.5,
                        },
                        *color,
                    );
                    return;
                };
                let run = fs.shape_styled(text, *size, *bold, *mono, *rtl);
                let face = fs.face(run.face);
                let baseline = y + fs.ascent(*size);
                let mut cache = std::mem::take(&mut self.glyphs);
                for g in &run.glyphs {
                    let key = (run.face, g.id, size.to_bits());
                    let (m, bmp) = cache.entry(key).or_insert_with(|| face.raster.rasterize_indexed(g.id, *size));
                    let m = *m;
                    if m.width == 0 {
                        continue;
                    }
                    let gx = (x + g.x + m.xmin as f32).round() as i32;
                    let gy = (baseline + g.y - m.height as f32 - m.ymin as f32).round() as i32;
                    for row in 0..m.height {
                        let py = gy + row as i32;
                        if py < self.y0 as i32 || py >= self.y1 as i32 {
                            continue;
                        }
                        if *italic {
                            // synthetic oblique: shear rows by ~12° around the baseline, splitting
                            // coverage between two pixels for the fractional part
                            let shift = (baseline - py as f32 - 0.5) * OBLIQUE_SKEW;
                            let (si, sf) = (shift.floor() as i32, shift - shift.floor());
                            for col in 0..m.width {
                                let cov = bmp[row * m.width + col] as f32;
                                if cov > 0.0 {
                                    let px = gx + col as i32 + si;
                                    self.blend(px, py, *color, (cov * (1.0 - sf)).round() as u8);
                                    self.blend(px + 1, py, *color, (cov * sf).round() as u8);
                                }
                            }
                            continue;
                        }
                        for col in 0..m.width {
                            let cov = bmp[row * m.width + col];
                            if cov > 0 {
                                self.blend(gx + col as i32, py, *color, cov);
                            }
                        }
                    }
                }
                self.glyphs = cache;
            }
            DisplayItem::Image { rect, image } => self.image(*rect, image),
        }
    }

    /// Draw an image scaled into `r` with bilinear filtering and alpha blending.
    fn image(&mut self, r: Rect, img: &Image) {
        if img.width == 0 || img.height == 0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let (bx0, by0, bx1, by1) = self.bounds();
        let x0 = (r.x.round() as i32).max(bx0);
        let x1 = ((r.x + r.w).round() as i32).min(bx1);
        let y0 = (r.y.round() as i32).max(by0);
        let y1 = ((r.y + r.h).round() as i32).min(by1);
        let sx = img.width as f32 / r.w;
        let sy = img.height as f32 / r.h;
        let (iw, ih) = (img.width as i32 - 1, img.height as i32 - 1);
        for y in y0..y1 {
            let fy = ((y as f32 + 0.5 - r.y) * sy - 0.5).clamp(0.0, ih as f32);
            let (yi, ty) = (fy.floor() as i32, fy.fract());
            let yj = (yi + 1).min(ih);
            for x in x0..x1 {
                let fx = ((x as f32 + 0.5 - r.x) * sx - 0.5).clamp(0.0, iw as f32);
                let (xi, tx) = (fx.floor() as i32, fx.fract());
                let xj = (xi + 1).min(iw);
                let p00 = img.pixel(xi as u32, yi as u32);
                let p10 = img.pixel(xj as u32, yi as u32);
                let p01 = img.pixel(xi as u32, yj as u32);
                let p11 = img.pixel(xj as u32, yj as u32);
                let mut c = [0u8; 4];
                for k in 0..4 {
                    let top = p00[k] as f32 * (1.0 - tx) + p10[k] as f32 * tx;
                    let bot = p01[k] as f32 * (1.0 - tx) + p11[k] as f32 * tx;
                    c[k] = (top * (1.0 - ty) + bot * ty).round() as u8;
                }
                if c[3] == 255 {
                    let i = ((y as usize - self.y0) * self.w + x as usize) * 4;
                    self.px[i..i + 4].copy_from_slice(&c);
                } else {
                    self.blend(
                        x,
                        y,
                        Color {
                            r: c[0],
                            g: c[1],
                            b: c[2],
                            a: 255,
                        },
                        c[3],
                    );
                }
            }
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, e) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, &b| t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8))
}

pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for row in rgba.chunks_exact(w as usize * 4) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |ty: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = ty.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_known() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn opacity_group_composites_once() {
        // two overlapping opaque boxes in one 50% group: the overlap shows only the top box at 50%,
        // not the bottom one bleeding through (that would be per-item alpha)
        let rect = |x: f32, w: f32| Rect { x, y: 0.0, w, h: 40.0 };
        let mut dl = vec![
            DisplayItem::PushOpacity { alpha: 0.5, y0: 0.0, y1: 0.0 },
            DisplayItem::Solid {
                rect: rect(0.0, 20.0),
                color: Color::rgb(255, 0, 0),
            },
            DisplayItem::Solid {
                rect: rect(10.0, 20.0),
                color: Color::rgb(0, 0, 255),
            },
            DisplayItem::PopOpacity,
            DisplayItem::Solid {
                rect: rect(35.0, 5.0),
                color: Color::rgb(0, 0, 0),
            },
        ];
        bound_opacity_groups(&mut dl);
        assert!(matches!(dl[0], DisplayItem::PushOpacity { y0, y1, .. } if y0 == 0.0 && y1 == 40.0));
        let mut c = Canvas::new(40, 200, Color::WHITE);
        c.paint(&dl, None);
        let px = |x: usize, y: usize| {
            let i = (y * 40 + x) * 4;
            [c.pixels[i], c.pixels[i + 1], c.pixels[i + 2]]
        };
        for y in [0, 20, 39] {
            assert_eq!(px(5, y), [255, 127, 127], "red at 50%");
            assert_eq!(px(15, y), [127, 127, 255], "overlap: blue at 50% only");
            assert_eq!(px(32, y), [255, 255, 255], "outside the group");
            assert_eq!(px(37, y), [0, 0, 0], "after the group: opaque");
        }
        assert_eq!(px(5, 100), [255, 255, 255], "rows below the group untouched");
        // a translated list (viewport render) moves the group bounds too
        let moved: Vec<DisplayItem> = dl.iter().map(|d| d.translated(0.0, -10.0)).collect();
        assert!(matches!(moved[0], DisplayItem::PushOpacity { y0, .. } if y0 == -10.0));
    }

    #[test]
    fn parallel_fill_is_exact() {
        let mut c = Canvas::new(64, 300, Color::WHITE);
        c.paint(
            &[DisplayItem::Solid {
                rect: Rect {
                    x: 10.0,
                    y: 10.0,
                    w: 20.0,
                    h: 250.0,
                },
                color: Color::rgb(255, 0, 0),
            }],
            None,
        );
        let px = |x: usize, y: usize| &c.pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3];
        assert_eq!(px(15, 200), &[255, 0, 0]);
        assert_eq!(px(5, 200), &[255, 255, 255]);
        assert_eq!(px(15, 265), &[255, 255, 255]);
        assert_eq!(&c.encode_png()[1..4], b"PNG");
    }

    #[test]
    fn image_scaled_and_blended() {
        // 2x1 image: opaque red | half-transparent blue, drawn 2x scaled
        let img = Arc::new(Image {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 128],
        });
        let mut c = Canvas::new(8, 4, Color::WHITE);
        c.paint(
            &[DisplayItem::Image {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 4.0,
                    h: 2.0,
                },
                image: img,
            }],
            None,
        );
        let px = |x: usize, y: usize| c.pixels[(y * 8 + x) * 4..(y * 8 + x) * 4 + 3].to_vec();
        assert_eq!(px(0, 0), vec![255, 0, 0]);
        let blue = px(3, 1);
        assert!(blue[2] == 255 && blue[0] > 100 && blue[0] < 150, "50% blue over white: {blue:?}");
        assert_eq!(px(5, 0), vec![255, 255, 255]);
    }

    #[test]
    fn persian_text_paints_pixels() {
        let fonts = FontSet::embedded().expect("font");
        let mut c = Canvas::new(120, 40, Color::WHITE);
        c.paint(
            &[DisplayItem::Text {
                x: 4.0,
                y: 4.0,
                text: "سلام".into(),
                size: 24.0,
                bold: false,
                italic: false,
                mono: false,
                color: Color::BLACK,
                rtl: true,
                underline: false,
            }],
            Some(&fonts),
        );
        let dark = c.pixels.as_chunks::<4>().0.iter().filter(|p| p[0] < 128).count();
        assert!(dark > 40, "glyphs rasterized: {dark} dark pixels");
    }

    #[test]
    fn synthetic_oblique_leans_right() {
        let fonts = FontSet::embedded().expect("font");
        let ink_x = |italic: bool| {
            let mut c = Canvas::new(80, 80, Color::WHITE);
            c.paint(
                &[DisplayItem::Text {
                    x: 20.0,
                    y: 4.0,
                    text: "l".into(),
                    size: 60.0,
                    bold: false,
                    italic,
                    mono: false,
                    color: Color::BLACK,
                    rtl: false,
                    underline: false,
                }],
                Some(&fonts),
            );
            let px = |x: u32, y: u32| c.pixels[(y as usize * 80 + x as usize) * 4];
            let mean = |rows: std::ops::Range<u32>| {
                let (mut sx, mut n) = (0u64, 0u64);
                for y in rows {
                    for x in 0..80 {
                        if px(x, y) < 128 {
                            sx += x as u64;
                            n += 1;
                        }
                    }
                }
                sx as f32 / n.max(1) as f32
            };
            (mean(10..30), mean(45..60))
        };
        let (top, bottom) = ink_x(false);
        assert!((top - bottom).abs() < 1.5, "upright stem: {top} vs {bottom}");
        let (top, bottom) = ink_x(true);
        assert!(top > bottom + 3.0, "oblique stem leans right: {top} vs {bottom}");
    }
}
