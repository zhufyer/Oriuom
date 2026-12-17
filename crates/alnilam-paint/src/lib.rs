//! Alnilam Paint — display list, parallel band rasterizer, glyph rendering, PNG encoding.
//!
//! The CPU rasterizer splits the surface into horizontal bands rendered on all cores
//! (`std::thread::scope`, no unsafe). The same display list will feed the wgpu backend in phase 3.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::Arc;

use alnilam_css::{BgImage, BgLayer, BgSize, Color, GradientDir, RadialShape, RadialSize};
use alnilam_dom::NodeId;
pub use alnilam_image::Image;
pub use alnilam_layout::SharedStr;
use alnilam_layout::{Fragment, Rect};
pub use alnilam_text::FontSet;

/// Horizontal shear of synthesized oblique text (tan 12°).
const OBLIQUE_SKEW: f32 = 0.2126;

/// Decoded images by `<img>` node.
pub type ImageMap = HashMap<NodeId, Arc<Image>>;

/// What the painter needs for one background layer of an element.
#[derive(Debug, Clone)]
pub struct BgPaint {
    pub spec: BgLayer,
    /// Decoded `url()` image with its intrinsic (CSS px) size; `None` for gradients.
    pub image: Option<(Arc<Image>, f32, f32)>,
}

/// Background layers by element, top layer first.
pub type BgMap = HashMap<NodeId, Vec<BgPaint>>;

/// Geometry of a gradient display item, in tile-local coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientShape {
    /// `dir` is the unit gradient vector, `len` the gradient line length; stop positions are
    /// fractions of it (0 at the tile centre minus `len / 2`).
    Linear { dir: [f32; 2], len: f32 },
    /// Ellipse centred at `center` with radii `radii`; stop positions are fractions of the ray.
    Radial { center: [f32; 2], radii: [f32; 2] },
    /// Sweep around `center` starting at `from` radians (0 = up, clockwise); stops are fractions of a turn.
    Conic { center: [f32; 2], from: f32 },
}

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
    /// Following items up to the matching `PopTransform` are drawn through the affine matrix `m`
    /// (`[a, b, c, d, e, f]`, CSS `matrix()` order, page coordinates): rasterized untransformed
    /// over `src`, then resampled. `y0..y1` bounds the transformed group.
    PushTransform {
        m: [f32; 6],
        src: Rect,
        y0: f32,
        y1: f32,
    },
    PopTransform,
    /// `image` scaled to `tile`, repeated along the flagged axes, painted inside `area`.
    Pattern {
        area: Rect,
        tile: Rect,
        repeat_x: bool,
        repeat_y: bool,
        image: Arc<Image>,
    },
    /// A gradient filling `tile` (repeated along the flagged axes), painted inside `area`.
    Gradient {
        area: Rect,
        tile: Rect,
        repeat_x: bool,
        repeat_y: bool,
        shape: GradientShape,
        stops: Arc<[(Color, f32)]>,
        repeating: bool,
    },
}

/// Vertical extent of `src` mapped through `m`.
fn transformed_rows(m: &[f32; 6], src: &Rect) -> (f32, f32) {
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for (x, y) in [(src.x, src.y), (src.x + src.w, src.y), (src.x, src.y + src.h), (src.x + src.w, src.y + src.h)] {
        let ty = m[1] * x + m[3] * y + m[5];
        lo = lo.min(ty);
        hi = hi.max(ty);
    }
    (lo, hi)
}

/// Index of the `PopTransform` matching the `PushTransform` at `start` (or the list end).
fn transform_end(dl: &[DisplayItem], start: usize) -> usize {
    let mut depth = 0;
    for (j, d) in dl.iter().enumerate().skip(start) {
        match d {
            DisplayItem::PushTransform { .. } => depth += 1,
            DisplayItem::PopTransform => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    dl.len()
}

impl DisplayItem {
    fn bounds(&self) -> (f32, f32) {
        match self {
            DisplayItem::Solid { rect, .. }
            | DisplayItem::Border { rect, .. }
            | DisplayItem::Image { rect, .. }
            | DisplayItem::Pattern { area: rect, .. }
            | DisplayItem::Gradient { area: rect, .. } => (rect.y, rect.y + rect.h),
            DisplayItem::Text { y, size, .. } => (*y - size * 0.3, *y + size * 1.4),
            DisplayItem::PushTransform { y0, y1, .. } => (*y0, *y1),
            DisplayItem::PushClip(_) | DisplayItem::PopClip | DisplayItem::PushOpacity { .. } | DisplayItem::PopOpacity | DisplayItem::PopTransform => {
                (f32::NEG_INFINITY, f32::INFINITY)
            }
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
            DisplayItem::PushTransform { m, src, y0, y1 } => {
                // T(d) · M · T(-d): the group's content moves with it
                m[4] += dx - (m[0] * dx + m[2] * dy);
                m[5] += dy - (m[1] * dx + m[3] * dy);
                src.x += dx;
                src.y += dy;
                *y0 += dy;
                *y1 += dy;
            }
            DisplayItem::Pattern { area, tile, .. } | DisplayItem::Gradient { area, tile, .. } => {
                *area = mv(area);
                *tile = mv(tile);
            }
            DisplayItem::PopClip | DisplayItem::PopOpacity | DisplayItem::PopTransform => {}
        }
        d
    }
}

/// Fill in the vertical extent of every opacity group from the items inside it.
fn bound_opacity_groups(dl: &mut [DisplayItem]) {
    let mut stack: Vec<(usize, f32, f32)> = Vec::new();
    let mut in_transform = 0usize;
    for i in 0..dl.len() {
        match &dl[i] {
            DisplayItem::PushTransform { .. } if in_transform > 0 => in_transform += 1,
            DisplayItem::PopTransform => in_transform = in_transform.saturating_sub(1),
            _ if in_transform > 0 => {}
            DisplayItem::PushTransform { y0, y1, .. } => {
                in_transform = 1;
                if let Some(g) = stack.last_mut() {
                    g.1 = g.1.min(*y0);
                    g.2 = g.2.max(*y1);
                }
            }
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
    build_display_list_full(frags, images, &BgMap::new())
}

/// Size of one background tile in a `w × h` positioning area (CSS Backgrounds 3 §3.9).
fn tile_size(size: &BgSize, w: f32, h: f32, intrinsic: Option<(f32, f32)>) -> (f32, f32) {
    let ratio = intrinsic.filter(|&(iw, ih)| iw > 0.0 && ih > 0.0);
    match (size, ratio) {
        (BgSize::Cover | BgSize::Contain, Some((iw, ih))) => {
            let (sx, sy) = (w / iw, h / ih);
            let k = if matches!(size, BgSize::Cover) { sx.max(sy) } else { sx.min(sy) };
            (iw * k, ih * k)
        }
        (BgSize::Explicit(Some(a), Some(b)), _) => (a.resolve(w), b.resolve(h)),
        (BgSize::Explicit(Some(a), None), Some((iw, ih))) => {
            let tw = a.resolve(w);
            (tw, tw * ih / iw)
        }
        (BgSize::Explicit(None, Some(b)), Some((iw, ih))) => {
            let th = b.resolve(h);
            (th * iw / ih, th)
        }
        (BgSize::Explicit(Some(a), None), None) => (a.resolve(w), intrinsic.map_or(h, |i| i.1)),
        (BgSize::Explicit(None, Some(b)), None) => (intrinsic.map_or(w, |i| i.0), b.resolve(h)),
        _ => intrinsic.unwrap_or((w, h)),
    }
}

/// Display items for an element's background layers (top first) over the border box `bb`,
/// painted back to front.
fn push_background(dl: &mut Vec<DisplayItem>, bb: &Rect, border: &[f32; 4], layers: &[BgPaint]) {
    // positioned against the padding box, painted over the border box (the initial
    // `background-origin` / `background-clip`)
    let area = padding_box(bb, border);
    for bp in layers.iter().rev() {
        push_layer(dl, bb, &area, bp);
    }
}

fn padding_box(bb: &Rect, border: &[f32; 4]) -> Rect {
    Rect {
        x: bb.x + border[3],
        y: bb.y + border[0],
        w: (bb.w - border[1] - border[3]).max(0.0),
        h: (bb.h - border[0] - border[2]).max(0.0),
    }
}

/// Display items for the root element's background layers propagated to the canvas
/// (CSS Backgrounds 3 §2.11.2): painted over all of `canvas`, positioned against the root
/// element's padding box (`root_bb` with `border`). Put them before the page's own items.
pub fn canvas_background_items(canvas: &Rect, root_bb: &Rect, border: &[f32; 4], layers: &[BgPaint]) -> Vec<DisplayItem> {
    let mut dl = Vec::new();
    let area = padding_box(root_bb, border);
    for bp in layers.iter().rev() {
        push_layer(&mut dl, canvas, &area, bp);
    }
    dl
}

/// One background layer: tiles positioned in `area`, painted inside `paint`.
fn push_layer(dl: &mut Vec<DisplayItem>, paint: &Rect, area: &Rect, bp: &BgPaint) {
    let spec = &bp.spec;
    let Some(img) = &spec.image else { return };
    if paint.w <= 0.0 || paint.h <= 0.0 {
        return;
    }
    let intrinsic = bp.image.as_ref().map(|(_, w, h)| (*w, *h));
    if matches!(img, BgImage::Url(_)) && intrinsic.is_none() {
        return; // not loaded
    }
    let (tw, th) = tile_size(&spec.size, area.w, area.h, intrinsic);
    if !(tw >= 0.5 && th >= 0.5 && tw.is_finite() && th.is_finite()) {
        return;
    }
    let tile = Rect {
        x: area.x + spec.pos_x.pct / 100.0 * (area.w - tw) + spec.pos_x.px,
        y: area.y + spec.pos_y.pct / 100.0 * (area.h - th) + spec.pos_y.px,
        w: tw,
        h: th,
    };
    let gradient = |shape: GradientShape, stops: Vec<(Color, f32)>, repeating: bool| DisplayItem::Gradient {
        area: *paint,
        tile,
        repeat_x: spec.repeat_x,
        repeat_y: spec.repeat_y,
        shape,
        stops: stops.into(),
        repeating,
    };
    match (img, &bp.image) {
        (BgImage::Url(_), Some((image, _, _))) => dl.push(DisplayItem::Pattern {
            area: *paint,
            tile,
            repeat_x: spec.repeat_x,
            repeat_y: spec.repeat_y,
            image: Arc::clone(image),
        }),
        (BgImage::Linear(g), _) => {
            let (dx, dy) = match g.dir {
                GradientDir::Angle(a) => (a.sin(), -a.cos()),
                GradientDir::Corner(sx, sy) => {
                    // perpendicular to the diagonal joining the other two corners
                    let (vx, vy) = (sx as f32 * th, sy as f32 * tw);
                    let n = (vx * vx + vy * vy).sqrt().max(1e-6);
                    (vx / n, vy / n)
                }
            };
            let len = (tw * dx).abs() + (th * dy).abs();
            if len < 1e-3 {
                return;
            }
            dl.push(gradient(
                GradientShape::Linear { dir: [dx, dy], len },
                resolve_stops(&g.stops, len),
                g.repeating,
            ));
        }
        (BgImage::Radial(g), _) => {
            let (cx, cy) = (g.pos_x.resolve(tw), g.pos_y.resolve(th));
            let [rx, ry] = radial_radii(g.shape, &g.size, cx, cy, tw, th);
            if !(rx.is_finite() && ry.is_finite()) {
                return;
            }
            // a degenerate ending shape: CSS Images 3 §3.2.4 paints it as a vanishingly thin one
            let (rx, ry) = (rx.max(1e-3), ry.max(1e-3));
            dl.push(gradient(
                GradientShape::Radial {
                    center: [cx, cy],
                    radii: [rx, ry],
                },
                resolve_stops(&g.stops, rx),
                g.repeating,
            ));
        }
        (BgImage::Conic(g), _) => {
            let center = [g.pos_x.resolve(tw), g.pos_y.resolve(th)];
            dl.push(gradient(
                GradientShape::Conic { center, from: g.from },
                resolve_stops(&g.stops, 1.0),
                g.repeating,
            ));
        }
        _ => {}
    }
}

/// Radii of a radial gradient's ending shape centred at (`cx`, `cy`) in a `w × h` box (CSS Images 3 §3.2.2).
fn radial_radii(shape: RadialShape, size: &RadialSize, cx: f32, cy: f32, w: f32, h: f32) -> [f32; 2] {
    let (l, r, t, b) = (cx.abs(), (w - cx).abs(), cy.abs(), (h - cy).abs());
    let circle = shape == RadialShape::Circle;
    let corner = |far: bool| {
        let (dx, dy) = if far { (l.max(r), t.max(b)) } else { (l.min(r), t.min(b)) };
        if circle {
            let d = (dx * dx + dy * dy).sqrt();
            [d, d]
        } else {
            // the ellipse with the side ratio that passes through the corner
            [dx * std::f32::consts::SQRT_2, dy * std::f32::consts::SQRT_2]
        }
    };
    match size {
        RadialSize::ClosestSide if circle => [l.min(r).min(t).min(b); 2],
        RadialSize::FarthestSide if circle => [l.max(r).max(t).max(b); 2],
        RadialSize::ClosestSide => [l.min(r), t.min(b)],
        RadialSize::FarthestSide => [l.max(r), t.max(b)],
        RadialSize::ClosestCorner => corner(false),
        RadialSize::FarthestCorner => corner(true),
        RadialSize::Explicit(a, _) if circle => [a.resolve(w); 2],
        RadialSize::Explicit(a, b) => [a.resolve(w), b.resolve(h)],
    }
}

/// Gradient stop positions as fractions of the gradient line (CSS Images 3 §3.5.3).
fn resolve_stops(stops: &[(Color, Option<alnilam_css::LenPct>)], len: f32) -> Vec<(Color, f32)> {
    let n = stops.len();
    let mut pos: Vec<Option<f32>> = stops.iter().map(|(_, p)| p.map(|p| p.pct / 100.0 + p.px / len)).collect();
    if let Some(f) = pos.first_mut() {
        f.get_or_insert(0.0);
    }
    if let Some(l) = pos.last_mut() {
        l.get_or_insert(1.0);
    }
    // a stop before an earlier one moves up to it
    let mut max = f32::NEG_INFINITY;
    for p in pos.iter_mut().flatten() {
        max = max.max(*p);
        *p = max;
    }
    // runs of unpositioned stops are spread evenly between their neighbours
    let mut i = 0;
    while i < n {
        if pos[i].is_some() {
            i += 1;
            continue;
        }
        let start = i - 1; // the first stop is always positioned
        let mut end = i;
        while pos[end].is_none() {
            end += 1;
        }
        let (a, b) = (pos[start].unwrap_or(0.0), pos[end].unwrap_or(1.0));
        for (k, p) in pos.iter_mut().enumerate().take(end).skip(i) {
            *p = Some(a + (b - a) * (k - start) as f32 / (end - start) as f32);
        }
        i = end;
    }
    stops.iter().zip(pos).map(|((c, _), p)| (*c, p.unwrap_or(0.0))).collect()
}

/// Color of a gradient at position `t` (fractions), interpolated with premultiplied alpha.
fn gradient_color(stops: &[(Color, f32)], t: f32) -> [u8; 4] {
    let px = |c: &Color| [c.r, c.g, c.b, c.a];
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return [0; 4];
    };
    if t <= first.1 {
        return px(&first.0);
    }
    if t >= last.1 {
        return px(&last.0);
    }
    for w in stops.windows(2) {
        let ((c0, p0), (c1, p1)) = (w[0], w[1]);
        if t <= p1 {
            if p1 - p0 <= 1e-6 {
                return px(&c1);
            }
            let k = (t - p0) / (p1 - p0);
            let a0 = c0.a as f32 / 255.0;
            let a1 = c1.a as f32 / 255.0;
            let a = a0 + (a1 - a0) * k;
            if a <= 0.0 {
                return [0; 4];
            }
            let ch = |x0: u8, x1: u8| ((x0 as f32 * a0 + (x1 as f32 * a1 - x0 as f32 * a0) * k) / a).round().clamp(0.0, 255.0) as u8;
            return [ch(c0.r, c1.r), ch(c0.g, c1.g), ch(c0.b, c1.b), (a * 255.0).round() as u8];
        }
    }
    px(&last.0)
}

/// Display list with `<img>` images and element background layers.
pub fn build_display_list_full(frags: &[Fragment], images: &ImageMap, backgrounds: &BgMap) -> Vec<DisplayItem> {
    let mut dl = Vec::with_capacity(frags.len());
    for f in frags {
        match f {
            Fragment::Box {
                node,
                border_box,
                background,
                border,
                border_colors,
            } => {
                if background.a > 0 && border_box.w > 0.0 && border_box.h > 0.0 {
                    dl.push(DisplayItem::Solid {
                        rect: *border_box,
                        color: *background,
                    });
                }
                if let Some(layers) = backgrounds.get(node) {
                    push_background(&mut dl, border_box, border, layers);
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
            Fragment::TransformStart { m, src } => {
                let (y0, y1) = transformed_rows(m, src);
                dl.push(DisplayItem::PushTransform { m: *m, src: *src, y0, y1 });
            }
            Fragment::TransformEnd => dl.push(DisplayItem::PopTransform),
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
        // opacity groups inside a transform group are bounded in its local space, which is
        // where they are rasterized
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
                    b.draw_list(dl, fonts);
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

/// Largest offscreen surface a transform group is rasterized into (pixels).
const MAX_TRANSFORM_AREA: f32 = 16_000_000.0;

impl Band<'_> {
    /// Draw a display list, culling items outside the band; transform groups are drawn as a unit.
    fn draw_list(&mut self, dl: &[DisplayItem], fonts: Option<&FontSet>) {
        let mut i = 0;
        while i < dl.len() {
            let item = &dl[i];
            let (top, bot) = item.bounds();
            let visible = bot >= self.y0 as f32 && top <= self.y1 as f32;
            if let DisplayItem::PushTransform { m, src, .. } = item {
                let end = transform_end(dl, i);
                if visible {
                    self.draw_transformed(m, *src, &dl[i + 1..end.min(dl.len())], fonts);
                }
                i = end + 1;
                continue;
            }
            if visible {
                self.draw(item, fonts);
            }
            i += 1;
        }
    }

    /// Rasterize `items` untransformed over `src` (onto black and onto white, which recovers
    /// coverage exactly), then resample them through `m` with bilinear filtering.
    fn draw_transformed(&mut self, m: &[f32; 6], src: Rect, items: &[DisplayItem], fonts: Option<&FontSet>) {
        let det = m[0] * m[3] - m[1] * m[2];
        let (sw, sh) = (src.w.ceil().max(0.0), src.h.ceil().max(0.0));
        if det.abs() < 1e-6 || sw < 1.0 || sh < 1.0 || !det.is_finite() {
            return; // degenerate: nothing visible
        }
        if sw * sh > MAX_TRANSFORM_AREA {
            self.draw_list(items, fonts); // too large to buffer: draw untransformed
            return;
        }
        // device-space bounds of the transformed group ∩ band ∩ clip
        let (mut dx0, mut dy0, mut dx1, mut dy1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for (x, y) in [(src.x, src.y), (src.x + sw, src.y), (src.x, src.y + sh), (src.x + sw, src.y + sh)] {
            let (tx, ty) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
            dx0 = dx0.min(tx);
            dy0 = dy0.min(ty);
            dx1 = dx1.max(tx);
            dy1 = dy1.max(ty);
        }
        let (bx0, by0, bx1, by1) = self.bounds();
        let x0 = (dx0.floor() as i32).max(bx0);
        let x1 = (dx1.ceil() as i32).min(bx1);
        let y0 = (dy0.floor() as i32).max(by0);
        let y1 = (dy1.ceil() as i32).min(by1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (w, h) = (sw as usize, sh as usize);
        let local: Vec<DisplayItem> = items.iter().map(|d| d.translated(-src.x, -src.y)).collect();
        let mut layers: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
        for (k, bg) in [0u8, 255].into_iter().enumerate() {
            let mut buf = vec![bg; w * h * 4];
            let mut sub = Band {
                px: &mut buf,
                w,
                y0: 0,
                y1: h,
                clip: Vec::new(),
                groups: Vec::new(),
                glyphs: std::mem::take(&mut self.glyphs),
            };
            sub.draw_list(&local, fonts);
            self.glyphs = std::mem::take(&mut sub.glyphs);
            layers[k] = buf;
        }
        // premultiplied RGBA: colour over black is the premultiplied colour; the difference
        // between the white and black renders is the uncovered part
        let [black, white] = layers;
        let mut pm = black;
        for (p, wh) in pm.as_chunks_mut::<4>().0.iter_mut().zip(white.as_chunks::<4>().0) {
            let gap = (wh[0] as u32 + wh[1] as u32 + wh[2] as u32).saturating_sub(p[0] as u32 + p[1] as u32 + p[2] as u32) / 3;
            let a = 255u32.saturating_sub(gap) as u8;
            p[0] = p[0].min(a);
            p[1] = p[1].min(a);
            p[2] = p[2].min(a);
            p[3] = a;
        }
        // inverse matrix
        let inv = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
        let sample = |xi: i64, yi: i64| -> [f32; 4] {
            if xi < 0 || yi < 0 || xi >= w as i64 || yi >= h as i64 {
                return [0.0; 4];
            }
            let i = (yi as usize * w + xi as usize) * 4;
            [pm[i] as f32, pm[i + 1] as f32, pm[i + 2] as f32, pm[i + 3] as f32]
        };
        for y in y0..y1 {
            let row = (y as usize - self.y0) * self.w * 4;
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5 - m[4], y as f32 + 0.5 - m[5]);
                let u = inv[0] * px + inv[2] * py - src.x - 0.5;
                let v = inv[1] * px + inv[3] * py - src.y - 0.5;
                if u < -1.0 || v < -1.0 || u > w as f32 || v > h as f32 {
                    continue;
                }
                let (ui, vi) = (u.floor() as i64, v.floor() as i64);
                let (fu, fv) = (u - ui as f32, v - vi as f32);
                let (s00, s10, s01, s11) = (sample(ui, vi), sample(ui + 1, vi), sample(ui, vi + 1), sample(ui + 1, vi + 1));
                let mut c = [0f32; 4];
                for k in 0..4 {
                    let top = s00[k] + (s10[k] - s00[k]) * fu;
                    let bot = s01[k] + (s11[k] - s01[k]) * fu;
                    c[k] = top + (bot - top) * fv;
                }
                if c[3] < 0.5 {
                    continue;
                }
                let ia = 1.0 - c[3] / 255.0;
                let i = row + x as usize * 4;
                for k in 0..3 {
                    self.px[i + k] = (c[k] + self.px[i + k] as f32 * ia).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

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
            DisplayItem::Pattern {
                area,
                tile,
                repeat_x,
                repeat_y,
                image,
            } => {
                let (iw, ih) = (image.width as f32, image.height as f32);
                if image.width == 0 || image.height == 0 {
                    return;
                }
                let (kx, ky) = (iw / tile.w, ih / tile.h);
                let (rx, ry) = (*repeat_x, *repeat_y);
                self.pattern(*area, *tile, rx, ry, |lx, ly| {
                    // bilinear, wrapping across tile edges along repeated axes
                    let fx = lx * kx - 0.5;
                    let fy = ly * ky - 0.5;
                    let idx = |f: f32, n: u32, wrap: bool| -> (u32, u32, f32) {
                        let fl = f.floor();
                        let t = f - fl;
                        let i = fl as i64;
                        let n = n as i64;
                        if wrap {
                            (i.rem_euclid(n) as u32, (i + 1).rem_euclid(n) as u32, t)
                        } else {
                            let a = i.clamp(0, n - 1);
                            let b = (i + 1).clamp(0, n - 1);
                            (a as u32, b as u32, if i < 0 || i + 1 >= n { 0.0 } else { t })
                        }
                    };
                    let (x0, x1, tx) = idx(fx, image.width, rx);
                    let (y0, y1, ty) = idx(fy, image.height, ry);
                    let (p00, p10, p01, p11) = (image.pixel(x0, y0), image.pixel(x1, y0), image.pixel(x0, y1), image.pixel(x1, y1));
                    let mut c = [0u8; 4];
                    for k in 0..4 {
                        let top = p00[k] as f32 * (1.0 - tx) + p10[k] as f32 * tx;
                        let bot = p01[k] as f32 * (1.0 - tx) + p11[k] as f32 * tx;
                        c[k] = (top * (1.0 - ty) + bot * ty).round() as u8;
                    }
                    c
                });
            }
            DisplayItem::Gradient {
                area,
                tile,
                repeat_x,
                repeat_y,
                shape,
                stops,
                repeating,
            } => {
                let (first, last) = (stops.first().map_or(0.0, |s| s.1), stops.last().map_or(1.0, |s| s.1));
                let period = last - first;
                let wrap = |t: f32| {
                    if *repeating && period > 1e-4 {
                        first + (t - first).rem_euclid(period)
                    } else {
                        t
                    }
                };
                match *shape {
                    GradientShape::Linear { dir, len } => {
                        let (cx, cy) = (tile.w / 2.0, tile.h / 2.0);
                        self.pattern(*area, *tile, *repeat_x, *repeat_y, |lx, ly| {
                            gradient_color(stops, wrap(((lx - cx) * dir[0] + (ly - cy) * dir[1]) / len + 0.5))
                        });
                    }
                    GradientShape::Radial { center, radii } => {
                        self.pattern(*area, *tile, *repeat_x, *repeat_y, |lx, ly| {
                            let (dx, dy) = ((lx - center[0]) / radii[0], (ly - center[1]) / radii[1]);
                            gradient_color(stops, wrap((dx * dx + dy * dy).sqrt()))
                        });
                    }
                    GradientShape::Conic { center, from } => {
                        self.pattern(*area, *tile, *repeat_x, *repeat_y, |lx, ly| {
                            let a = (lx - center[0]).atan2(center[1] - ly) - from;
                            gradient_color(stops, wrap(a.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU))
                        });
                    }
                }
            }
            // drawn as a unit by `draw_list`
            DisplayItem::PushTransform { .. } | DisplayItem::PopTransform => {}
        }
    }

    /// Fill `area` with a tile pattern: `sample(lx, ly)` gives the color at tile-local coordinates;
    /// pixels outside the tile along an axis that does not repeat stay untouched.
    fn pattern(&mut self, area: Rect, tile: Rect, repeat_x: bool, repeat_y: bool, sample: impl Fn(f32, f32) -> [u8; 4]) {
        if tile.w <= 0.0 || tile.h <= 0.0 {
            return;
        }
        let (bx0, by0, bx1, by1) = self.bounds();
        let mut x0 = (area.x.round() as i32).max(bx0);
        let mut x1 = ((area.x + area.w).round() as i32).min(bx1);
        let mut y0 = (area.y.round() as i32).max(by0);
        let mut y1 = ((area.y + area.h).round() as i32).min(by1);
        if !repeat_x {
            x0 = x0.max(tile.x.round() as i32);
            x1 = x1.min((tile.x + tile.w).round() as i32);
        }
        if !repeat_y {
            y0 = y0.max(tile.y.round() as i32);
            y1 = y1.min((tile.y + tile.h).round() as i32);
        }
        for y in y0..y1 {
            let mut ly = y as f32 + 0.5 - tile.y;
            if repeat_y {
                ly = ly.rem_euclid(tile.h);
            }
            for x in x0..x1 {
                let mut lx = x as f32 + 0.5 - tile.x;
                if repeat_x {
                    lx = lx.rem_euclid(tile.w);
                }
                let c = sample(lx, ly);
                if c[3] == 255 {
                    let i = ((y as usize - self.y0) * self.w + x as usize) * 4;
                    self.px[i..i + 4].copy_from_slice(&c);
                } else if c[3] > 0 {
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
    fn rotated_and_skewed_groups() {
        // a 40×40 red square at (40, 40) rotated 45° about its centre (60, 60)
        let (sn, cs) = std::f32::consts::FRAC_PI_4.sin_cos();
        let (ox, oy) = (60.0, 60.0);
        let m = [cs, sn, -sn, cs, ox - (cs * ox - sn * oy), oy - (sn * ox + cs * oy)];
        let sq = Rect {
            x: 40.0,
            y: 40.0,
            w: 40.0,
            h: 40.0,
        };
        let (y0, y1) = transformed_rows(&m, &sq);
        let dl = vec![
            DisplayItem::PushTransform { m, src: sq, y0, y1 },
            DisplayItem::Solid {
                rect: sq,
                color: Color::rgb(255, 0, 0),
            },
            DisplayItem::PopTransform,
        ];
        let mut c = Canvas::new(120, 300, Color::WHITE);
        c.paint(&dl, None);
        let px = |c: &Canvas, x: usize, y: usize| {
            let i = (y * c.width + x) * 4;
            [c.pixels[i], c.pixels[i + 1], c.pixels[i + 2]]
        };
        assert_eq!(px(&c, 60, 60), [255, 0, 0], "centre stays");
        assert_eq!(px(&c, 42, 42), [255, 255, 255], "old corner is uncovered");
        // the diamond reaches 60 ± 28.28 along the axes
        assert_eq!(px(&c, 60, 34), [255, 0, 0], "tip above the old top edge");
        assert_eq!(px(&c, 85, 60), [255, 0, 0], "tip right of the old right edge");
        assert_eq!(px(&c, 60, 30), [255, 255, 255], "beyond the tip");
        let edge = px(&c, 60, 32)[1];
        assert!(edge > 0, "antialiased tip edge");
        // a translated list moves the whole group
        let moved: Vec<DisplayItem> = dl.iter().map(|d| d.translated(0.0, 100.0)).collect();
        let mut c2 = Canvas::new(120, 300, Color::WHITE);
        c2.paint(&moved, None);
        assert_eq!(px(&c2, 60, 134), [255, 0, 0]);
        assert_eq!(px(&c2, 42, 142), [255, 255, 255]);

        // skewX(45deg) about (60, 60): rows shift right by (y - 60)
        let m = [1.0, 0.0, 1.0, 1.0, -60.0, 0.0];
        let (y0, y1) = transformed_rows(&m, &sq);
        let dl = vec![
            DisplayItem::PushTransform { m, src: sq, y0, y1 },
            DisplayItem::Solid {
                rect: sq,
                color: Color::rgb(0, 0, 255),
            },
            DisplayItem::PopTransform,
        ];
        let mut c = Canvas::new(120, 300, Color::WHITE);
        c.paint(&dl, None);
        assert_eq!(px(&c, 25, 42), [0, 0, 255], "top row shifted left");
        assert_eq!(px(&c, 75, 42), [255, 255, 255]);
        assert_eq!(px(&c, 95, 77), [0, 0, 255], "bottom row shifted right");
        assert_eq!(px(&c, 45, 77), [255, 255, 255]);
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
    fn radial_conic_and_layered_backgrounds() {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect { x, y, w, h };
        let px = |c: &Canvas, x: usize, y: usize| c.pixels[(y * c.width + x) * 4..(y * c.width + x) * 4 + 3].to_vec();
        let layer = |css: &str| BgPaint {
            spec: BgLayer {
                image: alnilam_css::parse_bg_image(&alnilam_css::Value::Func(css.into()), &|v| match v {
                    alnilam_css::Value::Length(n, alnilam_css::Unit::Px) => Some(*n),
                    alnilam_css::Value::Number(n) if *n == 0.0 => Some(0.0),
                    _ => None,
                }),
                ..BgLayer::default()
            },
            image: None,
        };
        // circle of radius 20 at the centre of a 40x40 box: red at the centre, blue beyond the radius
        let mut dl = Vec::new();
        push_background(
            &mut dl,
            &r(0.0, 0.0, 40.0, 40.0),
            &[0.0; 4],
            &[layer("radial-gradient(circle closest-side, red, blue)")],
        );
        let mut c = Canvas::new(40, 40, Color::WHITE);
        c.paint(&dl, None);
        let m = px(&c, 20, 20);
        assert!(m[0] > 240 && m[2] < 20, "{m:?}");
        assert_eq!(px(&c, 0, 0), vec![0, 0, 255], "corner is past the ending shape");
        let e = px(&c, 30, 20);
        assert!(e[0] > 100 && e[2] > 100, "halfway: {e:?}");
        // ellipse farthest-corner reaches the corners exactly
        assert_eq!(
            radial_radii(RadialShape::Ellipse, &RadialSize::FarthestCorner, 10.0, 5.0, 40.0, 10.0),
            [30.0 * std::f32::consts::SQRT_2, 5.0 * std::f32::consts::SQRT_2]
        );
        assert_eq!(
            radial_radii(RadialShape::Circle, &RadialSize::FarthestSide, 10.0, 5.0, 40.0, 10.0),
            [30.0, 30.0]
        );
        // repeating: 10px rings
        let mut dl = Vec::new();
        push_background(
            &mut dl,
            &r(0.0, 0.0, 60.0, 4.0),
            &[0.0; 4],
            &[layer("repeating-radial-gradient(circle at 0 0, red 0, red 5px, blue 5px, blue 10px)")],
        );
        let mut c = Canvas::new(60, 4, Color::WHITE);
        c.paint(&dl, None);
        assert_eq!(px(&c, 22, 0), vec![255, 0, 0]);
        assert_eq!(px(&c, 27, 0), vec![0, 0, 255]);
        // conic: red quarter on the top-right, blue elsewhere
        let mut dl = Vec::new();
        push_background(
            &mut dl,
            &r(0.0, 0.0, 20.0, 20.0),
            &[0.0; 4],
            &[layer("conic-gradient(red 0 25%, blue 25% 100%)")],
        );
        let mut c = Canvas::new(20, 20, Color::WHITE);
        c.paint(&dl, None);
        assert_eq!(px(&c, 15, 4), vec![255, 0, 0]);
        assert_eq!(px(&c, 4, 15), vec![0, 0, 255]);
        // two layers: the first is on top (a 10x10 lime square over a red fill)
        let mut top = layer("linear-gradient(lime, lime)");
        top.spec.repeat_x = false;
        top.spec.repeat_y = false;
        top.spec.size = BgSize::Explicit(Some(alnilam_css::LenPct::px(10.0)), Some(alnilam_css::LenPct::px(10.0)));
        let mut dl = Vec::new();
        push_background(&mut dl, &r(0.0, 0.0, 20.0, 20.0), &[0.0; 4], &[top, layer("linear-gradient(red, red)")]);
        let mut c = Canvas::new(20, 20, Color::WHITE);
        c.paint(&dl, None);
        assert_eq!(px(&c, 5, 5), vec![0, 255, 0]);
        assert_eq!(px(&c, 15, 15), vec![255, 0, 0]);
    }

    #[test]
    fn background_pattern_and_gradient() {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect { x, y, w, h };
        // 2x2 checker (red, green / blue, white) tiled at 2x2 px from (1, 1), repeat-x only
        let img = Arc::new(Image {
            width: 2,
            height: 2,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255],
        });
        let bp = BgPaint {
            spec: BgLayer {
                image: Some(BgImage::Url("x".into())),
                repeat_x: true,
                repeat_y: false,
                pos_x: alnilam_css::LenPct::px(1.0),
                pos_y: alnilam_css::LenPct::px(1.0),
                size: BgSize::Auto,
            },
            image: Some((img, 2.0, 2.0)),
        };
        let mut dl = Vec::new();
        push_background(&mut dl, &r(0.0, 0.0, 8.0, 6.0), &[0.0; 4], &[bp]);
        let mut c = Canvas::new(8, 6, Color::BLACK);
        c.paint(&dl, None);
        let px = |c: &Canvas, x: usize, y: usize| c.pixels[(y * c.width + x) * 4..(y * c.width + x) * 4 + 3].to_vec();
        assert_eq!(px(&c, 1, 1), vec![255, 0, 0]);
        assert_eq!(px(&c, 2, 1), vec![0, 255, 0]);
        assert_eq!(px(&c, 3, 1), vec![255, 0, 0], "repeats along x");
        assert_eq!(px(&c, 0, 1), vec![0, 255, 0], "repeats leftwards too");
        assert_eq!(px(&c, 2, 2), vec![255, 255, 255]);
        assert_eq!(px(&c, 1, 4), vec![0, 0, 0], "no repeat along y");
        // gradient: to right, red → blue over a 100px box, with a 50% stop in between
        let g = BgPaint {
            spec: BgLayer {
                image: alnilam_css::parse_bg_image(&alnilam_css::Value::Func("linear-gradient(to right, red, lime 50%, blue)".into()), &|_| None),
                ..BgLayer::default()
            },
            image: None,
        };
        let mut dl = Vec::new();
        push_background(&mut dl, &r(0.0, 0.0, 100.0, 4.0), &[0.0; 4], &[g]);
        let mut c = Canvas::new(100, 4, Color::WHITE);
        c.paint(&dl, None);
        let a = px(&c, 0, 2);
        assert!(a[0] > 245 && a[2] < 10, "{a:?}");
        let m = px(&c, 50, 2);
        assert!(m[1] > 245 && m[0] < 10, "{m:?}");
        let z = px(&c, 99, 2);
        assert!(z[2] > 245 && z[0] < 10, "{z:?}");
        assert_eq!(
            resolve_stops(
                &[(Color::BLACK, None), (Color::BLACK, None), (Color::BLACK, Some(alnilam_css::LenPct::px(20.0)))],
                40.0
            )[1]
            .1,
            0.25
        );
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
