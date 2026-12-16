//! Alnilam Layout — block, inline, flex and table formatting contexts.
//!
//! Produces an immutable fragment list (boxes, text runs, images, clips) in absolute page coordinates.
//!
//! * Block flow with sibling **and parent–child** margin collapsing (positive/negative sets), BFC roots
//! * `width` / `min-*` / `max-*` / `height`, percentages, `calc()`, `box-sizing`
//! * Inline formatting: greedy line breaking, bidi (UAX #9 levels + L2 reordering per line),
//!   RTL base direction, `text-align`, `white-space` (normal / nowrap / pre / pre-wrap / pre-line),
//!   `vertical-align` (baseline, middle, top, bottom, sub, super, lengths)
//! * Inline boxes with padding / border / background, split across lines
//! * Atomic inlines: `inline-block` / `inline-flex` (shrink-to-fit) and replaced `<img>`
//! * List markers (`disc`, `circle`, `square`, `decimal`, roman, alpha, Persian / Arabic-Indic digits), RTL aware
//! * Flexbox: row / column (+ reverse), wrap, `justify-content`, `align-items` / `align-self`,
//!   `flex-grow` / `flex-shrink` / `flex-basis`, `gap`, `order`, auto margins, RTL
//! * Tables: column widths from max-content, `colspan`, `border-spacing`, row backgrounds, cell vertical alignment
//! * `position: relative` offsets; `absolute` / `fixed` laid out out-of-flow near their static position
//!   (`fixed` against the viewport at the current scroll offset)
//! * `position: sticky`: offset against the nearest scroll container (or the viewport at
//!   [`Viewport::scroll_y`]), constrained to its containing block
//! * stacking contexts (positioned `z-index`, `fixed`/`sticky`, `opacity < 1`, `transform`) with
//!   CSS 2.1 Appendix E paint order; group opacity; `transform` translate/scale
//! * `overflow: hidden` clipping, `visibility: hidden`
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::Arc;

use alnilam_css::Color;
use alnilam_dom::{Document, NodeData, NodeId};
use alnilam_style::{Align, ComputedStyle, Dim, Direction, Display, FlexDirection, Float, Justify, ListStyle, Position, StyleMap, TextAlign, VerticalAlign};
mod grid;

pub use alnilam_text::{bidi_levels, visual_order, ApproxMetrics, FontMetrics};

/// An immutable string slice into a shared buffer: every word of one inline formatting context
/// points into a single allocation, and cloning (display list, compositor) is a reference-count bump.
#[derive(Clone)]
pub struct SharedStr {
    buf: Arc<str>,
    start: u32,
    end: u32,
}

impl SharedStr {
    pub fn new(buf: &Arc<str>, start: usize, end: usize) -> Self {
        let end = end.min(buf.len());
        SharedStr {
            buf: Arc::clone(buf),
            start: start.min(end) as u32,
            end: end as u32,
        }
    }
    pub fn as_str(&self) -> &str {
        self.buf.get(self.start as usize..self.end as usize).unwrap_or("")
    }
}

impl std::ops::Deref for SharedStr {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for SharedStr {
    fn from(s: &str) -> Self {
        let buf: Arc<str> = Arc::from(s);
        SharedStr::new(&buf, 0, s.len())
    }
}

impl From<String> for SharedStr {
    fn from(s: String) -> Self {
        SharedStr::from(s.as_str())
    }
}

impl std::fmt::Debug for SharedStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

impl std::fmt::Display for SharedStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq for SharedStr {
    fn eq(&self, o: &Self) -> bool {
        self.as_str() == o.as_str()
    }
}

impl PartialEq<str> for SharedStr {
    fn eq(&self, o: &str) -> bool {
        self.as_str() == o
    }
}

impl PartialEq<&str> for SharedStr {
    fn eq(&self, o: &&str) -> bool {
        self.as_str() == *o
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fragment {
    Box {
        node: NodeId,
        border_box: Rect,
        background: Color,
        /// top, right, bottom, left
        border: [f32; 4],
        border_colors: [Color; 4],
    },
    Text {
        node: NodeId,
        x: f32,
        y: f32,
        text: SharedStr,
        font_size: f32,
        bold: bool,
        /// synthesized oblique when no italic face is available
        italic: bool,
        mono: bool,
        color: Color,
        width: f32,
        rtl: bool,
        underline: bool,
    },
    Image {
        node: NodeId,
        rect: Rect,
    },
    /// Following fragments are clipped to `rect` until the matching `ClipEnd`.
    ClipStart {
        rect: Rect,
    },
    ClipEnd,
    /// Internal stacking marker: the `Box` just before it and everything up to the matching
    /// `LayerEnd` form a positioned layer painted in `z` order. A `context` layer is a stacking
    /// context: its descendant layers are ordered inside it; the descendants of a non-context layer
    /// (positioned, `z-index: auto`) join the enclosing context. Never present in a [`LayoutResult`].
    LayerStart {
        z: i32,
        context: bool,
        opacity: f32,
        /// A rotate/skew `transform`: `[a, b, c, d, e, f]` relative to the centre of the box
        /// before the marker (the transform origin), applied when the layer is stacked.
        transform: Option<[f32; 6]>,
    },
    LayerEnd,
    /// Everything up to the matching `OpacityEnd` is composited as one group with `alpha`.
    OpacityStart {
        alpha: f32,
    },
    OpacityEnd,
    /// Everything up to the matching `TransformEnd` is drawn through the affine matrix `m`
    /// (`[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f, page coordinates).
    /// `src` bounds the group's untransformed content.
    TransformStart {
        m: [f32; 6],
        src: Rect,
    },
    TransformEnd,
    /// Internal marker: the `Box` just before it (a `position: sticky` element) and everything up
    /// to the matching `StickyEnd` are shifted once layout is complete. Never present in a [`LayoutResult`].
    StickyStart {
        node: NodeId,
        /// top, right, bottom, left
        inset: [Option<Dim>; 4],
    },
    StickyEnd,
    /// Internal marker: an absolutely positioned box laid out at its containing block that belongs
    /// to the stacking context of `ctx` (an `opacity`/`transform` element between the box and its
    /// containing block); moved into that context's layer once layout is complete.
    ReparentStart {
        ctx: NodeId,
    },
    ReparentEnd,
}

impl Fragment {
    fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Fragment::Box { border_box: r, .. } | Fragment::Image { rect: r, .. } | Fragment::ClipStart { rect: r } => {
                r.x += dx;
                r.y += dy;
            }
            Fragment::Text { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Fragment::TransformStart { m, src } => {
                // T(d) · M · T(-d), so the group keeps its place relative to the moved content
                m[4] += dx - (m[0] * dx + m[2] * dy);
                m[5] += dy - (m[1] * dx + m[3] * dy);
                src.x += dx;
                src.y += dy;
            }
            Fragment::ClipEnd
            | Fragment::TransformEnd
            | Fragment::LayerStart { .. }
            | Fragment::LayerEnd
            | Fragment::OpacityStart { .. }
            | Fragment::OpacityEnd
            | Fragment::StickyStart { .. }
            | Fragment::StickyEnd
            | Fragment::ReparentStart { .. }
            | Fragment::ReparentEnd => {}
        }
    }

    /// Scale about `(ox, oy)` (a `transform: scale()`); negative factors mirror the geometry only.
    fn scale(&mut self, ox: f32, oy: f32, sx: f32, sy: f32) {
        let sr = |r: &mut Rect| {
            let (x0, x1) = (ox + (r.x - ox) * sx, ox + (r.x + r.w - ox) * sx);
            let (y0, y1) = (oy + (r.y - oy) * sy, oy + (r.y + r.h - oy) * sy);
            *r = Rect {
                x: x0.min(x1),
                y: y0.min(y1),
                w: (x1 - x0).abs(),
                h: (y1 - y0).abs(),
            };
        };
        match self {
            Fragment::Box { border_box, border, .. } => {
                sr(border_box);
                border[0] *= sy.abs();
                border[2] *= sy.abs();
                border[1] *= sx.abs();
                border[3] *= sx.abs();
            }
            Fragment::Image { rect, .. } | Fragment::ClipStart { rect } => sr(rect),
            Fragment::LayerStart { transform: Some(t), .. } if sx != 0.0 && sy != 0.0 => {
                // a rotated/skewed descendant of a scaled box: its geometry is scaled already, so
                // its local matrix becomes S·L·S⁻¹ and its translation S·t (= S·(T·L) on the content)
                let [a, b, c, d, e, f] = *t;
                *t = [a, b * sy / sx, c * sx / sy, d, e * sx, f * sy];
            }
            Fragment::Text { x, y, font_size, width, .. } => {
                *x = ox + (*x - ox) * sx;
                *y = oy + (*y - oy) * sy;
                if sx < 0.0 {
                    *x -= *width * sx.abs();
                }
                *font_size *= sy.abs();
                *width *= sx.abs();
            }
            _ => {}
        }
    }
}

/// The viewport a page is laid out for: its size and the vertical scroll offset at which it is
/// rendered (`position: fixed` and `position: sticky` depend on it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: f32,
    /// `f32::INFINITY` when unknown (no bottom-anchored fixed/sticky constraints).
    pub height: f32,
    pub scroll_y: f32,
}

impl Viewport {
    pub fn new(width: f32, height: f32) -> Self {
        Viewport { width, height, scroll_y: 0.0 }
    }
}

/// Move absolutely positioned boxes into the stacking context they belong to (see
/// [`Fragment::ReparentStart`]) and strip the markers.
fn reparent_into_contexts(frags: &mut Vec<Fragment>) {
    let mut guard = 0;
    while let Some(a) = frags.iter().position(|f| matches!(f, Fragment::ReparentStart { .. })) {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let Fragment::ReparentStart { ctx } = frags[a] else { break };
        let mut depth = 0;
        let mut b = frags.len() - 1;
        for (j, f) in frags.iter().enumerate().skip(a) {
            match f {
                Fragment::ReparentStart { .. } => depth += 1,
                Fragment::ReparentEnd => {
                    depth -= 1;
                    if depth == 0 {
                        b = j;
                        break;
                    }
                }
                _ => {}
            }
        }
        let mut range: Vec<Fragment> = frags.drain(a..=b).collect();
        if matches!(range.last(), Some(Fragment::ReparentEnd)) {
            range.pop();
        }
        range.remove(0);
        // the context's layer: a LayerStart right after the context's own box
        let start =
            (1..frags.len()).find(|&k| matches!(frags[k], Fragment::LayerStart { .. }) && matches!(frags[k - 1], Fragment::Box { node, .. } if node == ctx));
        let end = start.and_then(|k| {
            let mut d = 0;
            for (j, f) in frags.iter().enumerate().skip(k) {
                match f {
                    Fragment::LayerStart { .. } => d += 1,
                    Fragment::LayerEnd => {
                        d -= 1;
                        if d == 0 {
                            return Some(j);
                        }
                    }
                    _ => {}
                }
            }
            None
        });
        let at = end.unwrap_or(a.min(frags.len()));
        frags.splice(at..at, range);
    }
    frags.retain(|f| !matches!(f, Fragment::ReparentStart { .. } | Fragment::ReparentEnd));
}

/// Resolve `position: sticky` offsets (CSS Positioned Layout 3 §3.4) and strip the sticky markers.
///
/// The sticky view rectangle is the padding box of the nearest scroll container (`overflow` other
/// than `visible`, at scroll offset 0) or else the viewport at `vp.scroll_y`, inset by `top`/`right`/
/// `bottom`/`left`; the box is shifted to stay inside it, but never out of its containing block.
fn apply_sticky(frags: &mut Vec<Fragment>, doc: &Document, styles: &StyleMap, vp: &Viewport) {
    if !frags.iter().any(|f| matches!(f, Fragment::StickyStart { .. })) {
        return;
    }
    let border_box = |frags: &[Fragment], i: usize| match frags.get(i) {
        Some(Fragment::Box { node, border_box, border, .. }) => Some((*node, *border_box, *border)),
        _ => None,
    };
    let mut i = 0;
    while i < frags.len() {
        let Fragment::StickyStart { node, inset } = frags[i] else {
            i += 1;
            continue;
        };
        // matching end
        let mut depth = 0;
        let mut end = frags.len();
        for (j, f) in frags.iter().enumerate().skip(i) {
            match f {
                Fragment::StickyStart { .. } => depth += 1,
                Fragment::StickyEnd => {
                    depth -= 1;
                    if depth == 0 {
                        end = j;
                        break;
                    }
                }
                _ => {}
            }
        }
        let own = i.checked_sub(1).and_then(|k| border_box(frags, k)).filter(|b| b.0 == node);
        if let Some((_, r, _)) = own {
            let mut ancestors = Vec::new();
            let mut cur = doc.get(node).parent;
            while let Some(a) = cur {
                ancestors.push(a);
                cur = doc.get(a).parent;
            }
            // nearest ancestor boxes: emitted before the sticky box, nearest last
            let find = |want: &dyn Fn(NodeId) -> bool| -> Option<(NodeId, Rect, [f32; 4])> {
                (0..i - 1)
                    .rev()
                    .filter_map(|k| border_box(frags, k))
                    .find(|b| ancestors.contains(&b.0) && want(b.0))
            };
            let st = |n: NodeId| styles.get(n);
            let cb = find(&|n| st(n).is_some_and(|s| !s.display_contents)).map(|(n, b, bw)| {
                let p = st(n).map(|s| s.padding).unwrap_or([0.0; 4]);
                Rect {
                    x: b.x + bw[3] + p[3],
                    y: b.y + bw[0] + p[0],
                    w: (b.w - bw[1] - bw[3] - p[1] - p[3]).max(0.0),
                    h: (b.h - bw[0] - bw[2] - p[0] - p[2]).max(0.0),
                }
            });
            // the nearest scroll container among the ancestors (the root scrolls with the viewport)
            let scroller = ancestors
                .iter()
                .take(ancestors.len().saturating_sub(2))
                .find(|&&a| st(a).is_some_and(|s| s.overflow_hidden))
                .copied();
            let view = match scroller.and_then(|sc| find(&|n| n == sc)) {
                Some((_, b, bw)) => Rect {
                    x: b.x + bw[3],
                    y: b.y + bw[0],
                    w: (b.w - bw[1] - bw[3]).max(0.0),
                    h: (b.h - bw[0] - bw[2]).max(0.0),
                },
                None => Rect {
                    x: 0.0,
                    y: vp.scroll_y,
                    w: vp.width,
                    h: vp.height,
                },
            };
            let m = st(node).map(|s| s.margin.map(nz)).unwrap_or([0.0; 4]);
            let ins = |k: usize, base: f32| inset[k].map(|d| d.resolve(if base.is_finite() { base } else { 0.0 }));
            // one axis: (box start, box size, view start, view size, inset start, inset end,
            //            containing block start, containing block size, margin start, margin end)
            #[allow(clippy::too_many_arguments)]
            fn shift(b0: f32, bs: f32, v0: f32, vs: f32, i0: Option<f32>, i1: Option<f32>, c0: f32, cs: f32, m0: f32, m1: f32) -> f32 {
                let mut d = 0.0f32;
                if let Some(i1) = i1.filter(|_| vs.is_finite()) {
                    let limit = v0 + vs - i1;
                    if b0 + bs > limit {
                        // move up, but not above the containing block
                        d = (limit - (b0 + bs)).max((c0 + m0 - b0).min(0.0));
                    }
                }
                if let Some(i0) = i0 {
                    let limit = v0 + i0;
                    if b0 + d < limit {
                        // move down, but not past the end of the containing block (start wins)
                        d = (limit - b0).min((c0 + cs - m1 - (b0 + bs)).max(0.0));
                    }
                }
                d
            }
            let (dx, dy) = match cb {
                Some(c) => (
                    shift(r.x, r.w, view.x, view.w, ins(3, view.w), ins(1, view.w), c.x, c.w, m[3], m[1]),
                    shift(r.y, r.h, view.y, view.h, ins(0, view.h), ins(2, view.h), c.y, c.h, m[0], m[2]),
                ),
                None => (0.0, 0.0),
            };
            if dx != 0.0 || dy != 0.0 {
                let stop = end.min(frags.len());
                for f in &mut frags[i - 1..stop] {
                    f.translate(dx, dy);
                }
            }
        }
        i += 1;
    }
    frags.retain(|f| !matches!(f, Fragment::StickyStart { .. } | Fragment::StickyEnd));
}

/// `p ↦ outer(inner(p))` for affine matrices `[a, b, c, d, e, f]`.
fn compose(o: [f32; 6], i: [f32; 6]) -> [f32; 6] {
    [
        o[0] * i[0] + o[2] * i[1],
        o[1] * i[0] + o[3] * i[1],
        o[0] * i[2] + o[2] * i[3],
        o[1] * i[2] + o[3] * i[3],
        o[0] * i[4] + o[2] * i[5] + o[4],
        o[1] * i[4] + o[3] * i[5] + o[5],
    ]
}

/// Compose a transform group nested directly in another (a rotated box inside a rotated,
/// skewed or otherwise matrix-transformed ancestor) into one matrix: the outer group is split
/// around the inner one, which is drawn with `outer · inner` in paint order. The content is then
/// resampled once instead of once per level. A group behind an open clip or opacity group inside
/// the outer one stays nested (still correct, just resampled twice).
fn compose_nested_transforms(frags: Vec<Fragment>) -> Vec<Fragment> {
    if frags.iter().filter(|f| matches!(f, Fragment::TransformStart { .. })).nth(1).is_none() {
        return frags;
    }
    enum Open {
        /// effective matrix, source rect, and the group to reopen when this one ends
        Transform([f32; 6], Rect, Option<([f32; 6], Rect)>),
        Other,
    }
    fn end(out: &mut Vec<Fragment>) {
        // an empty segment of a split group is dropped
        if matches!(out.last(), Some(Fragment::TransformStart { .. })) {
            out.pop();
        } else {
            out.push(Fragment::TransformEnd);
        }
    }
    let mut out = Vec::with_capacity(frags.len() + 8);
    let mut stack: Vec<Open> = Vec::new();
    for f in frags {
        match f {
            Fragment::TransformStart { m, src } => {
                if let Some(&Open::Transform(om, osrc, _)) = stack.last() {
                    end(&mut out);
                    let cm = compose(om, m);
                    out.push(Fragment::TransformStart { m: cm, src });
                    stack.push(Open::Transform(cm, src, Some((om, osrc))));
                } else {
                    out.push(Fragment::TransformStart { m, src });
                    stack.push(Open::Transform(m, src, None));
                }
            }
            Fragment::TransformEnd => {
                end(&mut out);
                if let Some(Open::Transform(_, _, Some((om, osrc)))) = stack.pop() {
                    out.push(Fragment::TransformStart { m: om, src: osrc });
                }
            }
            Fragment::ClipStart { .. } | Fragment::OpacityStart { .. } => {
                stack.push(Open::Other);
                out.push(f);
            }
            Fragment::ClipEnd | Fragment::OpacityEnd => {
                if matches!(stack.last(), Some(Open::Other)) {
                    stack.pop();
                }
                out.push(f);
            }
            f => out.push(f),
        }
    }
    out
}

/// Wrap a stacked layer (its own box first) in a transform group: the local matrix `t`, relative
/// to the centre of that box, becomes an absolute page-space matrix.
fn wrap_transform(inner: &mut Vec<Fragment>, t: [f32; 6]) {
    let Some(Fragment::Box { border_box: r, .. }) = inner.first() else { return };
    let (ox, oy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let [a, b, c, d, e, f] = t;
    // T(o + t) · L · T(-o)
    let m = [a, b, c, d, ox + e - (a * ox + c * oy), oy + f - (b * ox + d * oy)];
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut grow = |r: Rect| {
        if r.w > 0.0 && r.h > 0.0 {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
    };
    for f in inner.iter() {
        match f {
            Fragment::Box { border_box: r, .. } | Fragment::Image { rect: r, .. } => grow(*r),
            Fragment::Text { x, y, font_size, width, .. } => grow(Rect {
                x: x - font_size * 0.3,
                y: y - font_size * 0.3,
                w: width + font_size * 0.6,
                h: font_size * 1.7,
            }),
            _ => {}
        }
    }
    if x0 > x1 {
        return;
    }
    inner.insert(
        0,
        Fragment::TransformStart {
            m,
            src: Rect {
                x: x0.floor(),
                y: y0.floor(),
                w: (x1.ceil() - x0.floor()),
                h: (y1.ceil() - y0.floor()),
            },
        },
    );
    inner.push(Fragment::TransformEnd);
}

/// Reorder fragments into paint order (CSS 2.1 Appendix E, simplified): inside each stacking
/// context (or clip), descendant layers with negative `z-index` paint right after its background,
/// the rest after its in-flow content, ordered by `z-index` then tree order. Layers of positioned
/// `z-index: auto` boxes are not contexts: their own descendant layers are ordered in the enclosing
/// context. A context with `opacity < 1` is wrapped in an opacity group. Strips the layer markers.
fn stack_layers(frags: Vec<Fragment>) -> Vec<Fragment> {
    if !frags.iter().any(|f| matches!(f, Fragment::LayerStart { .. })) {
        return frags;
    }
    /// (z, tree order, fragments)
    type Layer = (i32, usize, Vec<Fragment>);
    fn finish(mut own: Vec<Fragment>, mut layers: Vec<Layer>) -> Vec<Fragment> {
        if layers.is_empty() {
            return own;
        }
        layers.sort_by_key(|l| (l.0, l.1));
        let split = layers.partition_point(|l| l.0 < 0);
        let pos = layers.split_off(split);
        let at = own.len().min(1);
        let neg: Vec<Fragment> = layers.into_iter().flat_map(|l| l.2).collect();
        own.splice(at..at, neg);
        own.extend(pos.into_iter().flat_map(|l| l.2));
        own
    }
    /// Returns the group's fragments and, for a non-context layer, the descendant layers that
    /// escape to the enclosing stacking context.
    fn group(it: &mut std::vec::IntoIter<Fragment>, own: Vec<Fragment>, seq: &mut usize, context: bool) -> (Vec<Fragment>, Vec<Layer>) {
        let mut own = own;
        let mut layers: Vec<Layer> = Vec::new();
        while let Some(f) = it.next() {
            match f {
                Fragment::LayerStart {
                    z,
                    context: ctx,
                    opacity,
                    transform,
                } => {
                    // tree order is the order layers *start* in (a parent before its descendants)
                    *seq += 1;
                    let order = *seq;
                    let head: Vec<Fragment> = own.pop().into_iter().collect();
                    let (mut inner, escaped) = group(it, head, seq, ctx);
                    if let Some(t) = transform {
                        wrap_transform(&mut inner, t);
                    }
                    if opacity < 1.0 {
                        inner.insert(0, Fragment::OpacityStart { alpha: opacity });
                        inner.push(Fragment::OpacityEnd);
                    }
                    layers.push((z, order, inner));
                    layers.extend(escaped);
                }
                Fragment::LayerEnd => {
                    return if context { (finish(own, layers), Vec::new()) } else { (own, layers) };
                }
                Fragment::ClipStart { .. } => {
                    let (inner, _) = group(it, vec![f], seq, true);
                    own.extend(inner);
                }
                Fragment::ClipEnd => {
                    let mut v = finish(own, layers);
                    v.push(Fragment::ClipEnd);
                    return (v, Vec::new());
                }
                f => own.push(f),
            }
        }
        (finish(own, layers), Vec::new())
    }
    let mut seq = 0;
    let mut it = frags.into_iter();
    let mut out = Vec::new();
    // top level: unbalanced ends (should not happen) simply continue
    loop {
        out.extend(group(&mut it, Vec::new(), &mut seq, true).0);
        if it.len() == 0 {
            break;
        }
    }
    out
}

/// An absolutely positioned box waiting for its containing block to be laid out.
struct AbsEntry {
    node: NodeId,
    static_x: f32,
    static_y: f32,
    static_w: f32,
    /// isolation depth (see `Ctx::iso`) it was queued at
    level: u32,
}

/// Intrinsic (natural) sizes of decoded images, by `<img>` node.
pub type IntrinsicSizes = HashMap<NodeId, (f32, f32)>;

pub struct LayoutResult {
    pub fragments: Vec<Fragment>,
    pub content_height: f32,
}

pub fn layout(doc: &Document, styles: &StyleMap, viewport_w: f32, fm: &dyn FontMetrics) -> LayoutResult {
    layout_with_images(doc, styles, viewport_w, fm, &IntrinsicSizes::new())
}

pub fn layout_with_images(doc: &Document, styles: &StyleMap, viewport_w: f32, fm: &dyn FontMetrics, images: &IntrinsicSizes) -> LayoutResult {
    layout_in_viewport(doc, styles, &Viewport::new(viewport_w, f32::INFINITY), fm, images)
}

/// Lay out for a viewport of known size, rendered at `vp.scroll_y` (fixed and sticky boxes are
/// placed for that scroll offset).
pub fn layout_in_viewport(doc: &Document, styles: &StyleMap, vp: &Viewport, fm: &dyn FontMetrics, images: &IntrinsicSizes) -> LayoutResult {
    let viewport_w = vp.width;
    let mut cx = Ctx {
        vp: *vp,
        doc,
        styles,
        fm,
        images,
        out: Vec::with_capacity(doc.nodes.len()),
        abs_queue: Vec::new(),
        pending_abs: Vec::new(),
        iso: 0,
        max_bottom: 0.0,
        item_pool: Vec::new(),
        scratch: Scratch::default(),
        floats: Vec::new(),
        float_frags: Vec::new(),
    };
    let html = doc.find("html").unwrap_or(Document::ROOT);
    let mt = styles.get(html).map(|s| nz(s.margin[0])).unwrap_or(0.0);
    let r = cx.block(html, 0.0, mt, viewport_w, None, true);
    let flow = mt + r.border_h + r.bottom.value();
    // anything left (e.g. no <html> element) uses the initial containing block
    let icb = Rect {
        x: 0.0,
        y: 0.0,
        w: viewport_w,
        h: flow,
    };
    cx.flush_abs_queue();
    let rest: Vec<AbsEntry> = std::mem::take(&mut cx.pending_abs);
    for e in rest {
        cx.abs_box(e.node, icb, e.static_x, e.static_y, e.static_w);
    }
    let mut out = cx.out;
    if out.iter().any(|f| matches!(f, Fragment::ReparentStart { .. })) {
        reparent_into_contexts(&mut out);
    }
    apply_sticky(&mut out, doc, styles, vp);
    LayoutResult {
        fragments: compose_nested_transforms(stack_layers(out)),
        content_height: flow.max(cx.max_bottom),
    }
}

/// Auto margins (NaN) count as 0 where a number is needed.
#[inline]
fn nz(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

/// A set of adjoining margins: the largest positive plus the most negative (CSS 2.1 §8.3.1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Collapse {
    pos: f32,
    neg: f32,
}

impl Collapse {
    fn of(m: f32) -> Self {
        let m = nz(m);
        Collapse {
            pos: m.max(0.0),
            neg: m.min(0.0),
        }
    }
    fn join(self, o: Collapse) -> Self {
        Collapse {
            pos: self.pos.max(o.pos),
            neg: self.neg.min(o.neg),
        }
    }
    fn value(self) -> f32 {
        self.pos + self.neg
    }
}

struct BlockOut {
    border_h: f32,
    /// Bottom margins that escape this box (own + collapsed-through children).
    bottom: Collapse,
}

struct Ctx<'a> {
    vp: Viewport,
    doc: &'a Document,
    styles: &'a StyleMap,
    fm: &'a dyn FontMetrics,
    images: &'a IntrinsicSizes,
    out: Vec<Fragment>,
    /// Out-of-flow boxes met inside inline content: (node, containing x, static y, containing width).
    abs_queue: Vec<(NodeId, f32, f32, f32)>,
    /// Absolute boxes whose static position is known, waiting for their containing block.
    pending_abs: Vec<AbsEntry>,
    /// Depth of nested "lay out into a scratch fragment list" sections (atomics, floats):
    /// coordinates inside one are relative until the caller moves them.
    iso: u32,
    /// Lowest edge of out-of-flow content (extends the page height).
    max_bottom: f32,
    /// Reused item buffer for inline formatting contexts (avoids one growing allocation per paragraph).
    item_pool: Vec<Item<'a>>,
    /// Reused per-paragraph scratch buffers.
    scratch: Scratch,
    /// Floats of the current block formatting context (absolute coordinates).
    floats: Vec<FloatBox>,
    /// Fragments of the current BFC's floats, emitted when the BFC root finishes so floats paint
    /// above in-flow block backgrounds and borders (CSS 2.1 Appendix E, step 5).
    float_frags: Vec<Fragment>,
}

/// A placed float's margin box.
#[derive(Debug, Clone, Copy)]
struct FloatBox {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    left: bool,
}

/// Scratch vectors reused across inline formatting contexts.
#[derive(Default)]
struct Scratch {
    can_break: Vec<bool>,
    seg_w: Vec<f32>,
    word_range: Vec<(usize, usize)>,
    lines: Vec<(usize, usize)>,
    shifts: Vec<f32>,
    order: Vec<usize>,
    vis: Vec<usize>,
    xs: Vec<f32>,
    buf: String,
}

enum ItemKind<'s> {
    Word(&'s str),
    Break,
    Atomic { frags: Vec<Fragment>, w: f32, h: f32 },
}

/// One unit of inline content: a word, a forced break or an atomic inline.
struct Item<'s> {
    node: NodeId,
    kind: ItemKind<'s>,
    style: &'s ComputedStyle,
    space_before: bool,
    /// The space before this item allows a line break (white-space of the text the space came from).
    space_wraps: bool,
    /// A break opportunity before this item that adds no space (preserved-space runs).
    soft_break: bool,
    /// Decorated inline boxes this item sits in (indices into `boxes`, outer → inner).
    boxes: Vec<u16>,
    /// Inline boxes opening at this item: (box, padding+border), outer → inner.
    lead: Vec<(u16, f32)>,
    /// Inline boxes closing at this item: (box, padding+border), inner → outer.
    trail: Vec<(u16, f32)>,
    width: f32,
    level: u8,
    /// Baseline shift from `vertical-align` of enclosing inline elements (px, positive = down).
    shift: f32,
}

impl Item<'_> {
    fn lead_w(&self) -> f32 {
        self.lead.iter().map(|l| l.1).sum()
    }
    fn trail_w(&self) -> f32 {
        self.trail.iter().map(|l| l.1).sum()
    }
    fn outer_w(&self) -> f32 {
        self.lead_w() + self.width + self.trail_w()
    }
}

/// An inline element with visible decoration (background, border or padding).
struct InlineBox<'s> {
    node: NodeId,
    style: &'s ComputedStyle,
}

struct Collector<'s> {
    items: Vec<Item<'s>>,
    boxes: Vec<InlineBox<'s>>,
    open: Vec<u16>,
    pending_lead: Vec<(u16, f32)>,
    pending_space: bool,
    /// `white-space` of the text that produced `pending_space` allows wrapping.
    pending_space_wraps: bool,
    has_rtl: bool,
    /// Static position of the run, for out-of-flow descendants.
    origin: (f32, f32),
    /// Current accumulated baseline shift (sub / super / length on inline ancestors).
    shift: f32,
}

/// Text of a list marker for ordinal `n`.
pub fn marker_text(style: ListStyle, n: i32) -> Option<String> {
    const PERSIAN: [char; 10] = ['۰', '۱', '۲', '۳', '۴', '۵', '۶', '۷', '۸', '۹'];
    const ARABIC: [char; 10] = ['٠', '١', '٢', '٣', '٤', '٥', '٦', '٧', '٨', '٩'];
    let digits = |table: &[char; 10]| -> String { n.to_string().chars().map(|c| c.to_digit(10).map(|d| table[d as usize]).unwrap_or(c)).collect() };
    let alpha = |upper: bool| -> String {
        let mut k = n.max(1) as u32;
        let mut s = Vec::new();
        while k > 0 {
            k -= 1;
            s.push(char::from(b'a' + (k % 26) as u8));
            k /= 26;
        }
        let s: String = s.into_iter().rev().collect();
        if upper {
            s.to_uppercase()
        } else {
            s
        }
    };
    let roman = |upper: bool| -> String {
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let mut k = n.clamp(1, 3999);
        let mut s = String::new();
        for (v, r) in table {
            while k >= v {
                s.push_str(r);
                k -= v;
            }
        }
        if upper {
            s.to_uppercase()
        } else {
            s
        }
    };
    Some(match style {
        ListStyle::None => return None,
        ListStyle::Disc => "•".into(),
        ListStyle::Circle => "◦".into(),
        ListStyle::Square => "▪".into(),
        ListStyle::Decimal => format!("{n}."),
        ListStyle::DecimalLeadingZero => format!("{n:02}."),
        ListStyle::LowerAlpha => format!("{}.", alpha(false)),
        ListStyle::UpperAlpha => format!("{}.", alpha(true)),
        ListStyle::LowerRoman => format!("{}.", roman(false)),
        ListStyle::UpperRoman => format!("{}.", roman(true)),
        ListStyle::Persian => format!("{}.", digits(&PERSIAN)),
        ListStyle::ArabicIndic => format!("{}.", digits(&ARABIC)),
    })
}

/// One flex item (an element or an anonymous run of inline content).
struct FlexItem {
    node: NodeId,
    /// Anonymous inline run (text directly inside the container).
    anon: Option<Vec<NodeId>>,
    order: i32,
    /// margins top, right, bottom, left (NaN = auto)
    margin: [f32; 4],
    hyp: f32,
    size: f32,
    grow: f32,
    shrink: f32,
    min: f32,
    max: f32,
}

impl<'a> Ctx<'a> {
    fn style(&self, n: NodeId) -> Option<&'a ComputedStyle> {
        self.styles.get(n)
    }

    /// The parent of `n` has `text-align: -webkit-center` (it centres its block children).
    fn parent_webkit_centers(&self, n: NodeId) -> bool {
        self.doc
            .get(n)
            .parent
            .and_then(|p| self.style(p))
            .is_some_and(|ps| ps.text_align == TextAlign::WebkitCenter)
    }

    /// Children of `n` with `display: contents` elements replaced by their own children (recursively).
    fn flat_children(&self, n: NodeId) -> std::borrow::Cow<'a, [NodeId]> {
        let doc = self.doc;
        let kids = &doc.get(n).children;
        if !kids.iter().any(|&c| self.style(c).is_some_and(|s| s.display_contents)) {
            return std::borrow::Cow::Borrowed(kids.as_slice());
        }
        let mut out = Vec::with_capacity(kids.len());
        for &c in kids {
            if self.style(c).is_some_and(|s| s.display_contents && s.display != Display::None) && doc.element(c).is_some() {
                out.extend(self.flat_children(c).iter().copied());
            } else {
                out.push(c);
            }
        }
        std::borrow::Cow::Owned(out)
    }

    /// In-flow block-level box?
    fn is_block(&self, n: NodeId) -> bool {
        self.style(n).is_some_and(|s| s.display.is_block_level() && !s.out_of_flow()) && !matches!(self.doc.get(n).data, NodeData::Text(_))
    }

    /// A block-level element laid out inside inline content (block-in-inline split).
    fn is_block_in_inline(&self, n: NodeId) -> bool {
        self.doc.element(n).is_some_and(|e| e.name != "br" && e.name != "img" && e.name != "svg")
            && self.style(n).is_some_and(|s| s.display.is_block_level() && !s.out_of_flow())
    }

    fn is_img(&self, n: NodeId) -> bool {
        matches!(self.doc.tag(n), Some("img" | "svg"))
    }

    /// Does this box establish a new block formatting context (margins do not collapse through it)?
    fn bfc(s: &ComputedStyle) -> bool {
        s.overflow_hidden
            || s.float != Float::None
            || s.out_of_flow()
            || matches!(
                s.display,
                Display::Flex
                    | Display::InlineFlex
                    | Display::Grid
                    | Display::InlineGrid
                    | Display::InlineBlock
                    | Display::Table
                    | Display::TableCell
                    | Display::TableCaption
            )
    }

    fn top_adjoins(s: &ComputedStyle) -> bool {
        s.padding[0] == 0.0 && s.border[0] == 0.0 && !Self::bfc(s)
    }

    fn bottom_adjoins(s: &ComputedStyle) -> bool {
        s.padding[2] == 0.0 && s.border[2] == 0.0 && s.height.is_none() && s.min_height.is_none() && !Self::bfc(s)
    }

    /// First in-flow block child whose top margin can adjoin the parent's, if no inline content precedes it.
    fn first_block_child(&self, n: NodeId) -> Option<NodeId> {
        for &c in &self.doc.get(n).children {
            let Some(cs) = self.style(c) else { continue };
            match &self.doc.get(c).data {
                NodeData::Text(t) if t.trim().is_empty() && !cs.white_space.preserves_spaces() => continue,
                NodeData::Text(_) => return None,
                NodeData::Comment(_) => continue,
                _ => {}
            }
            if cs.out_of_flow() || cs.display == Display::None {
                continue;
            }
            return (self.is_block(c) && !self.is_img(c)).then_some(c);
        }
        None
    }

    /// Top margin of `n` joined with the top margins of first children it collapses with.
    fn collapsed_top(&self, n: NodeId) -> Collapse {
        let Some(s) = self.style(n) else { return Collapse::default() };
        let own = Collapse::of(s.margin[0]);
        if Self::top_adjoins(s) && !self.is_img(n) {
            if let Some(c) = self.first_block_child(n) {
                return own.join(self.collapsed_top(c));
            }
        }
        own
    }

    /// Used size of a replaced element (`<img>`): CSS size > HTML attributes > intrinsic, keeping aspect ratio.
    fn replaced_size(&self, n: NodeId, s: &ComputedStyle, avail: f32) -> (f32, f32) {
        let e = self.doc.element(n);
        let attr = |k: &str| e.and_then(|e| e.attr(k)).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok());
        let intrinsic = self.images.get(&n).copied();
        let bs = if s.box_sizing_border { s.h_extra() } else { 0.0 };
        let vbs = if s.box_sizing_border { s.v_extra() } else { 0.0 };
        let w_spec = s.width.map(|d| d.resolve(avail) - bs).or_else(|| attr("width"));
        let h_spec = s.height.and_then(|d| d.px()).map(|h| h - vbs).or_else(|| attr("height"));
        let ratio = intrinsic
            .filter(|&(w, h)| w > 0.0 && h > 0.0)
            .map(|(w, h)| w / h)
            .or_else(|| match (attr("width"), attr("height")) {
                (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(w / h),
                _ => None,
            });
        let (mut w, mut h) = match (w_spec, h_spec) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ratio.map(|r| w / r).unwrap_or(intrinsic.map(|i| i.1).unwrap_or(0.0))),
            (None, Some(h)) => (ratio.map(|r| h * r).unwrap_or(intrinsic.map(|i| i.0).unwrap_or(0.0)), h),
            (None, None) => intrinsic.unwrap_or((0.0, 0.0)),
        };
        if let Some(maxw) = s.max_width.map(|d| d.resolve(avail) - bs) {
            if w > maxw && avail > 0.0 {
                if h_spec.is_none() || w_spec.is_none() {
                    h *= maxw / w.max(1e-3);
                }
                w = maxw;
            }
        }
        if let Some(minw) = s.min_width.map(|d| d.resolve(avail) - bs) {
            w = w.max(minw);
        }
        if let Some(maxh) = s.max_height.and_then(|d| d.px()) {
            if h > maxh {
                if w_spec.is_none() {
                    w *= maxh / h.max(1e-3);
                }
                h = maxh;
            }
        }
        (w.max(0.0), h.max(0.0))
    }

    /// Clamp a content width by min-width / max-width.
    fn clamp_w(s: &ComputedStyle, w: f32, avail: f32) -> f32 {
        let bs = if s.box_sizing_border { s.h_extra() } else { 0.0 };
        let mut w = w;
        if let Some(m) = s.max_width {
            w = w.min(m.resolve(avail) - bs);
        }
        if let Some(m) = s.min_width {
            w = w.max(m.resolve(avail) - bs);
        }
        w.max(0.0)
    }

    fn clamp_h(s: &ComputedStyle, h: f32) -> f32 {
        let bs = if s.box_sizing_border { s.v_extra() } else { 0.0 };
        let mut h = h;
        if let Some(m) = s.max_height.and_then(|d| d.px()) {
            h = h.min(m - bs);
        }
        if let Some(m) = s.min_height.and_then(|d| d.px()) {
            h = h.max(m - bs);
        }
        h.max(0.0)
    }

    /// Specified content width, honouring box-sizing.
    fn spec_content_w(s: &ComputedStyle, avail: f32) -> Option<f32> {
        let w = s.width?.resolve(avail);
        Some(if s.box_sizing_border { w - s.h_extra() } else { w })
    }

    fn spec_content_h(s: &ComputedStyle) -> Option<f32> {
        let h = s.height?.px()?;
        Some(if s.box_sizing_border { h - s.v_extra() } else { h })
    }

    fn box_fragment(&self, n: NodeId, s: &ComputedStyle) -> Fragment {
        let paints = s.paints();
        Fragment::Box {
            node: n,
            border_box: Rect::default(),
            background: if paints { s.background } else { Color::TRANSPARENT },
            border: if paints { s.border } else { [0.0; 4] },
            border_colors: [s.border_color_of(0), s.border_color_of(1), s.border_color_of(2), s.border_color_of(3)],
        }
    }

    fn translate_from(&mut self, start: usize, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        for f in &mut self.out[start..] {
            f.translate(dx, dy);
        }
    }

    /// Lay out a block-level box whose border edge starts at `y`.
    ///
    /// `forced_border_w` is used for atomic inlines, flex items and table cells (size already resolved);
    /// `bfc_root` stops parent–child margin collapsing (root, inline-block, flex items …).
    fn block(&mut self, n: NodeId, x: f32, y: f32, avail_w: f32, forced_border_w: Option<f32>, bfc_root: bool) -> BlockOut {
        let Some(s) = self.style(n) else {
            return BlockOut {
                border_h: 0.0,
                bottom: Collapse::default(),
            };
        };
        let bfc_root = bfc_root || Self::bfc(s);
        let m = s.margin;
        let (ml, mr) = (nz(m[3]), nz(m[1]));
        let bw = s.border;
        let p = s.padding;
        let extra_w = s.h_extra();
        let replaced = self.is_img(n).then(|| self.replaced_size(n, s, avail_w));
        let border_w = match (forced_border_w, replaced) {
            (Some(w), _) => w,
            (None, Some((rw, _))) => rw + extra_w,
            (None, None) => {
                let content = match Self::spec_content_w(s, avail_w) {
                    Some(w) => w,
                    None if s.display == Display::Table || s.float != Float::None => {
                        // shrink-to-fit
                        let mc = self.max_content(n) - ml - mr - extra_w;
                        mc.min(avail_w - ml - mr - extra_w)
                    }
                    None => avail_w - ml - mr - extra_w,
                };
                Self::clamp_w(s, content, avail_w) + extra_w
            }
        }
        .max(0.0);
        let rtl = s.direction == Direction::Rtl;
        let bx = if forced_border_w.is_some() {
            x
        } else if s.float == Float::Left {
            x + ml
        } else if s.float == Float::Right {
            x + avail_w - mr - border_w
        } else if m[1].is_nan() && m[3].is_nan() {
            x + (avail_w - border_w) / 2.0
        } else if !m[1].is_nan() && !m[3].is_nan() && !matches!(s.position, Position::Absolute | Position::Fixed) && self.parent_webkit_centers(n) {
            // `<center>` / `text-align: -webkit-center` centres block children (WebKit/Blink)
            x + ml + ((avail_w - ml - mr - border_w) / 2.0).max(0.0)
        } else if m[3].is_nan() || (rtl && !m[1].is_nan()) {
            x + avail_w - mr - border_w
        } else {
            x + ml
        };
        let content_x = bx + bw[3] + p[3];
        let content_w = (border_w - extra_w).max(0.0);
        let content_y = y + bw[0] + p[0];

        let frag_index = self.out.len();
        self.out.push(self.box_fragment(n, s));
        let positioned = s.position != Position::Static;
        let is_root = frag_index == 0 && self.iso == 0 || self.doc.tag(n) == Some("html");
        // a layer of its own: positioned boxes, and every stacking context (opacity, transform)
        let layered = (positioned || s.stacking_context()) && !is_root;
        let sticky = s.position == Position::Sticky && !is_root && s.inset.iter().any(Option::is_some);
        if sticky {
            self.out.push(Fragment::StickyStart { node: n, inset: s.inset });
        }
        if layered {
            self.out.push(Fragment::LayerStart {
                z: s.z_index.unwrap_or(0),
                context: s.stacking_context(),
                opacity: s.opacity,
                transform: None,
            });
        }
        // a BFC root contains its floats and is not affected by outside ones
        let saved_floats = if bfc_root {
            Some((std::mem::take(&mut self.floats), std::mem::take(&mut self.float_frags)))
        } else {
            None
        };
        let own_floats = saved_floats.is_none();
        let float_mark = self.float_frags.len();
        let clip_index = if s.overflow_hidden {
            self.out.push(Fragment::ClipStart { rect: Rect::default() });
            Some(self.out.len() - 1)
        } else {
            None
        };

        // list marker, outside the principal box on the inline-start side
        if s.display == Display::ListItem && s.paints() {
            if let Some(text) = marker_text(s.list_style, self.list_ordinal(n)) {
                let fs = s.font_size;
                let rtl_text = text.chars().any(alnilam_text::is_rtl_char) || matches!(s.list_style, ListStyle::Persian | ListStyle::ArabicIndic);
                let w = self.fm.advance(&text, fs, s.bold, rtl_text);
                let gap = fs * 0.5;
                let mx = if rtl { content_x + content_w + gap } else { content_x - gap - w };
                let (above, _) = Self::text_metrics(self.fm, s);
                self.out.push(Fragment::Text {
                    node: n,
                    x: mx,
                    y: content_y + above - self.fm.ascent(fs),
                    text: SharedStr::from(text),
                    font_size: fs,
                    bold: s.bold,
                    italic: false,
                    mono: false,
                    color: s.color,
                    width: w,
                    rtl: rtl_text,
                    underline: false,
                });
            }
        }

        let mut cursor = content_y;
        let mut pending = Collapse::default();
        let collapse_through_top = !bfc_root && Self::top_adjoins(s);
        let first_block = if collapse_through_top { self.first_block_child(n) } else { None };

        if let Some((_, rh)) = replaced {
            if s.paints() {
                self.out.push(Fragment::Image {
                    node: n,
                    rect: Rect {
                        x: content_x,
                        y: content_y,
                        w: content_w,
                        h: rh,
                    },
                });
            }
            cursor += rh;
        } else if s.display.is_flex() {
            let h = self.flex(n, s, content_x, content_y, content_w);
            cursor += h;
        } else if s.display.is_grid() {
            let h = self.grid(n, s, content_x, content_y, content_w);
            cursor += h;
        } else if s.display == Display::Table {
            let h = self.table(n, s, content_x, content_y, content_w);
            cursor += h;
        } else {
            let doc = self.doc;
            let children = &doc.get(n).children;
            let mut i = 0;
            while i < children.len() {
                let c = children[i];
                let Some(cs) = self.style(c) else {
                    i += 1;
                    continue;
                };
                if cs.out_of_flow() && !matches!(doc.get(c).data, NodeData::Text(_)) {
                    let static_y = cursor + pending.value();
                    self.abs_queue.push((c, content_x, static_y, content_w));
                    i += 1;
                    continue;
                }
                if cs.float != Float::None && !matches!(doc.get(c).data, NodeData::Text(_)) {
                    let fy = cursor + pending.value();
                    self.place_float(c, content_x, fy, content_w);
                    i += 1;
                    continue;
                }
                if self.is_block(c) {
                    let mut top = if Some(c) == first_block && cursor == content_y {
                        0.0 // already applied by an ancestor (collapsed through our top edge)
                    } else {
                        pending.join(self.collapsed_top(c)).value()
                    };
                    if cs.clear != 0 {
                        if let Some(b) = self.floats_bottom(cs.clear & 1 != 0, cs.clear & 2 != 0) {
                            // clearance: the border edge goes below the floats
                            let want = b - nz(cs.margin[0]);
                            if cursor + top < want {
                                top = want - cursor;
                            }
                        }
                    }
                    let (mut bx, mut bw) = (content_x, content_w);
                    if Self::bfc(cs) && !self.floats.is_empty() {
                        // BFC roots are placed beside floats instead of under them
                        let (l, r) = self.float_band(cursor + top, cursor + top + 1.0, content_x, content_w);
                        bx = l;
                        bw = r - l;
                    }
                    let r = self.block(c, bx, cursor + top, bw, None, false);
                    cursor += top + r.border_h;
                    pending = r.bottom;
                    i += 1;
                } else {
                    let start = i;
                    while i < children.len() && !self.is_block(children[i]) {
                        i += 1;
                    }
                    let probe = cursor + pending.value();
                    let h = self.inline_run(&children[start..i], content_x, probe, content_w, s);
                    if h > 0.0 {
                        cursor = probe + h;
                        pending = Collapse::default();
                    }
                }
            }
        }
        let bottom = if !bfc_root && Self::bottom_adjoins(s) && replaced.is_none() {
            pending.join(Collapse::of(m[2]))
        } else {
            cursor += pending.value();
            Collapse::of(m[2])
        };
        let mut auto_h = cursor - content_y;
        if let Some((outer, outer_frags)) = saved_floats {
            let inner = std::mem::replace(&mut self.floats, outer);
            if let Some(b) = inner.iter().map(|f| f.y1).reduce(f32::max) {
                auto_h = auto_h.max(b - content_y);
            }
            let frags = std::mem::replace(&mut self.float_frags, outer_frags);
            self.out.extend(frags);
        }
        let content_h = Self::clamp_h(s, Self::spec_content_h(s).unwrap_or(auto_h));
        let border_h = content_h + p[0] + p[2] + bw[0] + bw[2];
        let rect = Rect {
            x: bx,
            y,
            w: border_w,
            h: border_h,
        };
        if let Fragment::Box { border_box, .. } = &mut self.out[frag_index] {
            *border_box = rect;
        }
        if layered && own_floats && self.float_frags.len() > float_mark {
            // a positioned box paints as a unit: floats inside it stay in its layer
            let f = self.float_frags.split_off(float_mark);
            self.out.extend(f);
        }
        if positioned || is_root || s.transform.is_some() {
            // this box is the containing block of absolutely positioned descendants: its padding box
            let pad = Rect {
                x: bx + bw[3],
                y: y + bw[0],
                w: (border_w - bw[1] - bw[3]).max(0.0),
                h: (border_h - bw[0] - bw[2]).max(0.0),
            };
            self.layout_abs_for(n, is_root, pad);
        }
        if let Some(ci) = clip_index {
            self.out[ci] = Fragment::ClipStart {
                rect: Rect {
                    x: bx + bw[3],
                    y: y + bw[0],
                    w: (border_w - bw[1] - bw[3]).max(0.0),
                    h: (border_h - bw[0] - bw[2]).max(0.0),
                },
            };
            self.out.push(Fragment::ClipEnd);
        }
        if matches!(s.position, Position::Relative | Position::Sticky) {
            let dx = s.inset[3]
                .map(|d| d.resolve(avail_w))
                .or_else(|| s.inset[1].map(|d| -d.resolve(avail_w)))
                .unwrap_or(0.0);
            let dy = s.inset[0]
                .and_then(|d| d.px())
                .or_else(|| s.inset[2].and_then(|d| d.px()).map(|v| -v))
                .unwrap_or(0.0);
            if s.position == Position::Relative {
                self.translate_from(frag_index, dx, dy);
            }
        }
        if let Some(tf) = s.transform.filter(|t| !is_root && t.is_general()) {
            // rotate / skew: drawn through the matrix when the layer is stacked
            let m = tf.matrix(border_w, border_h);
            if let Some(Fragment::LayerStart { transform, .. }) = self.out[frag_index..].iter_mut().find(|f| matches!(f, Fragment::LayerStart { .. })) {
                *transform = Some(m);
            }
        } else if let Some(tf) = s.transform.filter(|_| !is_root) {
            if tf.sx != 1.0 || tf.sy != 1.0 {
                // transform-origin: 50% 50% of the border box
                if let Some(Fragment::Box { border_box: r, .. }) = self.out.get(frag_index) {
                    let (ox, oy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    for f in &mut self.out[frag_index..] {
                        f.scale(ox, oy, tf.sx, tf.sy);
                    }
                }
            }
            self.translate_from(frag_index, tf.tx.resolve(border_w), tf.ty.resolve(border_h));
        }
        if layered {
            self.out.push(Fragment::LayerEnd);
        }
        if sticky {
            self.out.push(Fragment::StickyEnd);
        }
        BlockOut { border_h, bottom }
    }

    /// Horizontal interval `[left, right)` inside `[cx, cx + cw)` not covered by floats between `y0` and `y1`.
    fn float_band(&self, y0: f32, y1: f32, cx: f32, cw: f32) -> (f32, f32) {
        let (mut l, mut r) = (cx, cx + cw);
        for f in &self.floats {
            if f.y1 > y0 && f.y0 < y1 {
                if f.left {
                    l = l.max(f.x1);
                } else {
                    r = r.min(f.x0);
                }
            }
        }
        (l, r.max(l))
    }

    /// The nearest float bottom edge below `y` among floats that overlap `y`.
    fn next_float_bottom(&self, y: f32) -> Option<f32> {
        self.floats
            .iter()
            .filter(|f| f.y0 <= y + 0.01 && f.y1 > y + 0.01)
            .map(|f| f.y1)
            .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b))))
    }

    /// Bottom of floats on the given sides (for `clear`).
    fn floats_bottom(&self, left: bool, right: bool) -> Option<f32> {
        self.floats
            .iter()
            .filter(|f| (f.left && left) || (!f.left && right))
            .map(|f| f.y1)
            .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.max(b))))
    }

    /// Lay out a float and place it at or below `y` on its side of `[cx, cx + cw)` (CSS 2.1 §9.5.1, simplified).
    fn place_float(&mut self, n: NodeId, cx: f32, y: f32, cw: f32) {
        let Some(s) = self.style(n) else { return };
        let (ml, mr, mt, mb) = (nz(s.margin[3]), nz(s.margin[1]), nz(s.margin[0]), nz(s.margin[2]));
        let left = s.float == Float::Left;
        let mut y = y;
        if s.clear != 0 {
            if let Some(b) = self.floats_bottom(s.clear & 1 != 0, s.clear & 2 != 0) {
                y = y.max(b);
            }
        }
        // lay out at the origin to learn the size
        let saved = std::mem::take(&mut self.out);
        // abs boxes queued by the enclosing inline content stay with it (not this isolated subtree)
        let outer_abs_queue = std::mem::take(&mut self.abs_queue);
        self.iso += 1;
        let r = self.block(n, 0.0, mt, cw, None, true);
        self.flush_abs_queue();
        self.flush_isolated();
        self.iso -= 1;
        self.abs_queue.extend(outer_abs_queue);
        let frags = std::mem::replace(&mut self.out, saved);
        let (bx0, bw) = match frags.first() {
            Some(Fragment::Box { border_box, .. }) => (border_box.x, border_box.w),
            _ => (0.0, 0.0),
        };
        let outer_w = ml + bw + mr;
        let outer_h = mt + r.border_h + mb;
        let mut tries = 0;
        let (mut l, mut rr) = self.float_band(y, y + outer_h.max(1.0), cx, cw);
        while rr - l + 0.5 < outer_w && tries < 64 {
            let Some(b) = self.next_float_bottom(y) else { break };
            y = b;
            (l, rr) = self.float_band(y, y + outer_h.max(1.0), cx, cw);
            tries += 1;
        }
        let x0 = if left { l } else { rr - outer_w };
        let dx = x0 + ml - bx0;
        for mut f in frags {
            f.translate(dx, y);
            self.float_frags.push(f);
        }
        self.floats.push(FloatBox {
            x0,
            x1: x0 + outer_w,
            y0: y,
            y1: y + outer_h,
            left,
        });
        self.max_bottom = self.max_bottom.max(y + outer_h);
    }

    /// 1-based ordinal of a list item among its list-item siblings (honours `<ol start>` and `<li value>`).
    fn list_ordinal(&self, n: NodeId) -> i32 {
        let Some(p) = self.doc.get(n).parent else { return 1 };
        let mut k = self
            .doc
            .element(p)
            .filter(|e| e.name == "ol")
            .and_then(|e| e.attr("start"))
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(1)
            - 1;
        for &c in &self.doc.get(p).children {
            if self.style(c).is_some_and(|s| s.display == Display::ListItem) {
                k += 1;
                if let Some(v) = self.doc.element(c).and_then(|e| e.attr("value")).and_then(|v| v.trim().parse::<i32>().ok()) {
                    k = v;
                }
            }
            if c == n {
                break;
            }
        }
        k
    }

    /// Nearest transformed ancestor of `n` (which contains even `fixed` descendants).
    fn containing_block_any(&self, n: NodeId) -> Option<NodeId> {
        let mut cur = self.doc.get(n).parent;
        while let Some(p) = cur {
            if self.style(p).is_some_and(|s| s.transform.is_some()) {
                return Some(p);
            }
            cur = self.doc.get(p).parent;
        }
        None
    }

    /// Nearest ancestor that is the containing block of absolutely positioned `n`
    /// (`None` = the initial containing block).
    fn containing_block(&self, n: NodeId) -> Option<NodeId> {
        if self.style(n).is_some_and(|s| s.position == Position::Fixed) {
            return self.containing_block_any(n);
        }
        let mut cur = self.doc.get(n).parent;
        while let Some(p) = cur {
            if self.style(p).is_some_and(|s| s.position != Position::Static || s.transform.is_some()) {
                return Some(p);
            }
            cur = self.doc.get(p).parent;
        }
        None
    }

    /// Lay out queued absolute boxes whose containing block is `n` (all remaining ones at the root).
    fn layout_abs_for(&mut self, n: NodeId, is_root: bool, cb: Rect) {
        self.flush_abs_queue();
        if self.pending_abs.is_empty() {
            return;
        }
        let level = self.iso;
        let (mine, rest): (Vec<AbsEntry>, Vec<AbsEntry>) = std::mem::take(&mut self.pending_abs)
            .into_iter()
            .partition(|e| e.level == level && (is_root || self.containing_block(e.node) == Some(n)));
        self.pending_abs = rest;
        for e in mine {
            self.abs_box(e.node, cb, e.static_x, e.static_y, e.static_w);
        }
    }

    /// Lay out an absolutely positioned box against its containing block `cb` (padding box),
    /// falling back to its static position for auto insets.
    fn abs_box(&mut self, n: NodeId, cb: Rect, static_x: f32, static_y: f32, static_w: f32) {
        let Some(s) = self.style(n) else { return };
        if s.display == Display::None {
            return;
        }
        // `fixed` boxes without a transformed ancestor are placed against the viewport, at the
        // scroll offset the page is rendered at
        let cb = if s.position == Position::Fixed && self.vp.height.is_finite() && self.containing_block_any(n).is_none() {
            Rect {
                x: 0.0,
                y: self.vp.scroll_y,
                w: self.vp.width,
                h: self.vp.height,
            }
        } else {
            cb
        };
        let extra = s.h_extra();
        let (ml, mr, mt, mb) = (nz(s.margin[3]), nz(s.margin[1]), nz(s.margin[0]), nz(s.margin[2]));
        let cb_w = cb.w;
        let w = match (s.inset[3], s.inset[1], Self::spec_content_w(s, cb_w)) {
            (_, _, Some(w)) => w + extra,
            (Some(l), Some(r), None) => (cb_w - l.resolve(cb_w) - r.resolve(cb_w) - ml - mr).max(0.0),
            _ => {
                if self.is_img(n) {
                    self.replaced_size(n, s, cb_w).0 + extra
                } else {
                    (self.max_content(n) - ml - mr).min(cb_w - ml - mr).max(0.0)
                }
            }
        };
        let w = Self::clamp_w(s, w - extra, cb_w) + extra;
        let x = match (s.inset[3], s.inset[1]) {
            (Some(l), _) => cb.x + l.resolve(cb_w) + ml,
            (None, Some(r)) => cb.x + cb_w - r.resolve(cb_w) - mr - w,
            _ if s.direction == Direction::Rtl => static_x + static_w - mr - w,
            _ => static_x + ml,
        };
        let y = match s.inset[0] {
            Some(t) => cb.y + t.resolve(cb.h) + mt,
            None => static_y + mt,
        };
        let ctx = self.context_between(n);
        if let Some(ctx) = ctx {
            self.out.push(Fragment::ReparentStart { ctx });
        }
        let start = self.out.len();
        let r = self.block(n, x, y, w, Some(w), true);
        let mut bottom = y + r.border_h;
        if let (None, Some(b)) = (s.inset[0], s.inset[2]) {
            let target = cb.y + cb.h - b.resolve(cb.h) - mb - r.border_h;
            self.translate_from(start, 0.0, target - y);
            bottom = target + r.border_h;
        }
        self.max_bottom = self.max_bottom.max(bottom);
        if ctx.is_some() {
            self.out.push(Fragment::ReparentEnd);
        }
    }

    /// Nearest stacking-context ancestor of absolutely positioned `n` that lies below its
    /// containing block (an `opacity` element, say): `n` paints inside that context.
    fn context_between(&self, n: NodeId) -> Option<NodeId> {
        let cb = self.containing_block(n);
        let mut cur = self.doc.get(n).parent;
        while let Some(p) = cur {
            if Some(p) == cb || self.doc.tag(p) == Some("html") {
                return None;
            }
            if self.style(p).is_some_and(|s| s.stacking_context()) {
                return Some(p);
            }
            cur = self.doc.get(p).parent;
        }
        None
    }

    /// Static positions are now known: hand queued absolute boxes to their containing blocks.
    fn flush_abs_queue(&mut self) {
        let level = self.iso;
        while let Some((node, x, y, w)) = self.abs_queue.pop() {
            self.pending_abs.push(AbsEntry {
                node,
                static_x: x,
                static_y: y,
                static_w: w,
                level,
            });
        }
    }

    /// Leaving a scratch layout section: its leftover absolute boxes cannot wait for an outer
    /// containing block (their coordinates are relative), so place them against their static box.
    fn flush_isolated(&mut self) {
        let level = self.iso;
        let (mine, rest): (Vec<AbsEntry>, Vec<AbsEntry>) = std::mem::take(&mut self.pending_abs).into_iter().partition(|e| e.level >= level);
        self.pending_abs = rest;
        for e in mine {
            let cb = Rect {
                x: e.static_x,
                y: e.static_y,
                w: e.static_w,
                h: 0.0,
            };
            self.abs_box(e.node, cb, e.static_x, e.static_y, e.static_w);
        }
    }

    /// Max-content inline size of a subtree (no wrapping), used for shrink-to-fit. Includes margins.
    fn max_content(&self, n: NodeId) -> f32 {
        let Some(s) = self.style(n) else { return 0.0 };
        if s.display == Display::None {
            return 0.0;
        }
        match &self.doc.get(n).data {
            NodeData::Text(t) => {
                let space = self.fm.advance_styled(" ", s.font_size, false, s.monospace, false);
                if s.white_space.preserves_newlines() {
                    return t
                        .split('\n')
                        .map(|l| {
                            self.fm
                                .advance_styled(l, s.font_size, s.bold, s.monospace, l.chars().any(alnilam_text::is_rtl_char))
                        })
                        .fold(0.0, f32::max);
                }
                let mut w = 0.0;
                for (k, word) in t.split_whitespace().enumerate() {
                    if k > 0 {
                        w += space;
                    }
                    w += self
                        .fm
                        .advance_styled(word, s.font_size, s.bold, s.monospace, word.chars().any(alnilam_text::is_rtl_char));
                }
                if t.starts_with(char::is_whitespace) && !t.trim().is_empty() {
                    w += space;
                }
                w
            }
            NodeData::Element(_) => {
                let extra = s.h_extra();
                let margins = if s.display == Display::Inline {
                    0.0
                } else {
                    nz(s.margin[1]) + nz(s.margin[3])
                };
                if self.is_img(n) {
                    return self.replaced_size(n, s, 0.0).0 + extra + margins;
                }
                if s.display != Display::Inline {
                    if let Some(w) = s.width.and_then(|d| d.px()) {
                        let w = if s.box_sizing_border { w } else { w + extra };
                        return w + margins;
                    }
                }
                if s.display.is_grid() {
                    let inner = Self::clamp_w(s, self.grid_max_content(n, s), 0.0);
                    return inner + extra + margins;
                }
                if s.display == Display::Table {
                    let inner = Self::clamp_w(s, self.table_max_content(n, s), 0.0);
                    return inner + extra + margins;
                }
                let kids = &self.doc.get(n).children;
                let flex_row = s.display.is_flex() && matches!(s.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
                let inner = if flex_row || s.display == Display::TableRow {
                    let mut sum = 0.0;
                    let mut count = 0;
                    for &c in kids {
                        // text nodes carry their parent's style (including its `position`)
                        let oof = self.doc.element(c).is_some() && self.style(c).is_some_and(|cs| cs.out_of_flow());
                        if self.style(c).is_some_and(|cs| cs.display != Display::None) && !oof {
                            let w = self.max_content(c);
                            if w > 0.0 {
                                count += 1;
                            }
                            sum += w;
                        }
                    }
                    let gap = if flex_row { s.column_gap } else { s.border_spacing };
                    sum + gap * (count.max(1) - 1) as f32 + if s.display == Display::TableRow { 2.0 * s.border_spacing } else { 0.0 }
                } else {
                    let (mut line, mut best) = (0.0f32, 0.0f32);
                    let is_table = s.display == Display::Table;
                    for &c in kids {
                        // text nodes carry their parent's style (including its `position`): only elements are out of flow
                        if self.doc.element(c).is_some()
                            && self
                                .style(c)
                                .is_some_and(|cs| cs.out_of_flow() || (is_table && cs.display == Display::TableCaption))
                        {
                            continue;
                        }
                        if self.is_block(c) {
                            best = best.max(line);
                            line = 0.0;
                            best = best.max(self.max_content(c));
                        } else if self.doc.tag(c) == Some("br") {
                            best = best.max(line);
                            line = 0.0;
                        } else {
                            line += self.max_content(c);
                        }
                    }
                    best.max(line)
                };
                let mut inner = inner;
                if s.display != Display::Inline {
                    inner = Self::clamp_w(s, inner, inner);
                }
                inner + extra + margins
            }
            _ => 0.0,
        }
    }

    /// Lay out an atomic inline (inline-block, inline-flex or img) at the origin; returns its fragments and margin-box size.
    fn atomic(&mut self, n: NodeId, avail_w: f32) -> (Vec<Fragment>, f32, f32) {
        let Some(s) = self.style(n) else { return (Vec::new(), 0.0, 0.0) };
        let (ml, mr, mt, mb) = (nz(s.margin[3]), nz(s.margin[1]), nz(s.margin[0]), nz(s.margin[2]));
        let extra = s.h_extra();
        let border_w = if self.is_img(n) {
            self.replaced_size(n, s, avail_w).0 + extra
        } else {
            let content = match Self::spec_content_w(s, avail_w) {
                Some(w) => w,
                None => {
                    // shrink-to-fit: min(max-content, available)
                    let mc = self.max_content(n) - extra - ml - mr;
                    mc.min(avail_w - ml - mr - extra)
                }
            };
            Self::clamp_w(s, content, avail_w) + extra
        };
        let saved = std::mem::take(&mut self.out);
        // abs boxes queued by the enclosing inline content stay with it (not this isolated subtree)
        let outer_abs_queue = std::mem::take(&mut self.abs_queue);
        self.iso += 1;
        let r = self.block(n, ml, mt, avail_w, Some(border_w), true);
        self.flush_abs_queue();
        self.flush_isolated();
        self.iso -= 1;
        self.abs_queue.extend(outer_abs_queue);
        let frags = std::mem::replace(&mut self.out, saved);
        (frags, ml + border_w + mr, mt + r.border_h + mb)
    }

    fn collect(&mut self, n: NodeId, col: &mut Collector<'a>, avail_w: f32) {
        let Some(st) = self.style(n) else { return };
        if st.display == Display::None {
            return;
        }
        let doc = self.doc;
        match &doc.get(n).data {
            NodeData::Text(t) => {
                let ws = st.white_space;
                if ws.preserves_newlines() {
                    col.pending_space_wraps = ws.wraps();
                    // a newline right after <pre> is dropped (HTML parsing rule)
                    let mut t = t.as_str();
                    if let Some(p) = doc.get(n).parent {
                        if doc.tag(p) == Some("pre") && doc.get(p).children.first() == Some(&n) {
                            t = t.strip_prefix('\n').unwrap_or(t);
                        }
                    }
                    for (li, line) in t.split('\n').enumerate() {
                        if li > 0 {
                            self.push_item(col, n, ItemKind::Break, st, false);
                            col.pending_space = false;
                        }
                        if ws.preserves_spaces() {
                            // words and space runs as separate items; break opportunities after spaces
                            let mut rest = line;
                            let mut after_space = false;
                            while !rest.is_empty() {
                                let is_sp = rest.starts_with([' ', '\t']);
                                let end = rest.find(|c: char| (c == ' ' || c == '\t') != is_sp).unwrap_or(rest.len());
                                let piece = &rest[..end];
                                if !col.has_rtl && piece.chars().any(alnilam_text::is_rtl_char) {
                                    col.has_rtl = true;
                                }
                                self.push_item(col, n, ItemKind::Word(piece), st, false);
                                if let Some(last) = col.items.last_mut() {
                                    last.soft_break = after_space && ws.wraps();
                                }
                                after_space = is_sp;
                                rest = &rest[end..];
                            }
                        } else {
                            for (k, w) in line.split_whitespace().enumerate() {
                                let sb = if k > 0 {
                                    true
                                } else {
                                    col.pending_space || line.starts_with(char::is_whitespace)
                                };
                                if !col.has_rtl && w.chars().any(alnilam_text::is_rtl_char) {
                                    col.has_rtl = true;
                                }
                                self.push_item(col, n, ItemKind::Word(w), st, sb);
                            }
                            col.pending_space = line.ends_with(char::is_whitespace);
                        }
                    }
                    return;
                }
                let wraps = ws.wraps();
                if t.starts_with(char::is_whitespace) {
                    if !col.pending_space {
                        col.pending_space_wraps = wraps;
                    } else {
                        col.pending_space_wraps |= wraps;
                    }
                    col.pending_space = true;
                }
                for (k, w) in t.split_whitespace().enumerate() {
                    let sb = if k > 0 { true } else { col.pending_space };
                    if !col.has_rtl && w.chars().any(alnilam_text::is_rtl_char) {
                        col.has_rtl = true;
                    }
                    self.push_item(col, n, ItemKind::Word(w), st, sb);
                    if k > 0 {
                        if let Some(last) = col.items.last_mut() {
                            last.space_wraps = wraps;
                        }
                    }
                }
                if !t.trim().is_empty() {
                    col.pending_space = t.ends_with(char::is_whitespace);
                    col.pending_space_wraps = wraps;
                }
            }
            NodeData::Element(_) if st.out_of_flow() => {
                self.abs_queue.push((n, col.origin.0, col.origin.1, avail_w));
            }
            NodeData::Element(e) if e.name == "br" => {
                self.push_item(col, n, ItemKind::Break, st, false);
                col.pending_space = false;
            }
            NodeData::Element(e) if st.display.is_block_level() && e.name != "img" && e.name != "svg" => {
                // block inside inline content: its own line, full available width
                self.push_item(col, n, ItemKind::Break, st, false);
                let saved = std::mem::take(&mut self.out);
                let mt = nz(st.margin[0]);
                // abs boxes queued by the enclosing inline content stay with it (not this isolated subtree)
                let outer_abs_queue = std::mem::take(&mut self.abs_queue);
                self.iso += 1;
                let r = self.block(n, 0.0, mt, avail_w, None, true);
                self.flush_abs_queue();
                self.flush_isolated();
                self.iso -= 1;
                self.abs_queue.extend(outer_abs_queue);
                let frags = std::mem::replace(&mut self.out, saved);
                let h = mt + r.border_h + nz(st.margin[2]);
                self.push_item(col, n, ItemKind::Atomic { frags, w: avail_w, h }, st, false);
                self.push_item(col, n, ItemKind::Break, st, false);
                col.pending_space = false;
            }
            NodeData::Element(e) if st.display.is_atomic_inline() || e.name == "img" || e.name == "svg" => {
                let (frags, w, h) = self.atomic(n, avail_w);
                let sb = col.pending_space;
                self.push_item(col, n, ItemKind::Atomic { frags, w, h }, st, sb);
                col.pending_space = false;
            }
            NodeData::Element(_) => {
                let rtl = st.direction == Direction::Rtl;
                let (start_side, end_side) = if rtl { (1, 3) } else { (3, 1) };
                let margin_start = nz(st.margin[start_side]);
                let margin_end = nz(st.margin[end_side]);
                let decorated = st.paints() && (st.background.a > 0 || st.has_bg_image() || st.border.iter().any(|&b| b > 0.0))
                    || st.padding.iter().any(|&p| p > 0.0)
                    || margin_start != 0.0
                    || margin_end != 0.0;
                let bi = if decorated && col.boxes.len() < u16::MAX as usize {
                    let bi = col.boxes.len() as u16;
                    col.boxes.push(InlineBox { node: n, style: st });
                    col.open.push(bi);
                    col.pending_lead.push((bi, margin_start + st.padding[start_side] + st.border[start_side]));
                    Some(bi)
                } else {
                    None
                };
                let first_item = col.items.len();
                let saved_shift = col.shift;
                col.shift += match st.vertical_align {
                    VerticalAlign::Sub => st.font_size * 0.3,
                    VerticalAlign::Super => -st.font_size * 0.5,
                    VerticalAlign::Length(px) => -px,
                    _ => 0.0,
                };
                for &c in &doc.get(n).children {
                    self.collect(c, col, avail_w);
                }
                col.shift = saved_shift;
                if let Some(bi) = bi {
                    col.open.pop();
                    let amount = st.padding[end_side] + st.border[end_side] + margin_end;
                    if col.items.len() > first_item {
                        if let Some(last) = col.items.last_mut() {
                            last.trail.push((bi, amount));
                        }
                    } else {
                        // empty decorated inline: drop its pending lead
                        col.pending_lead.retain(|l| l.0 != bi);
                    }
                }
            }
            _ => {}
        }
    }

    fn push_item(&self, col: &mut Collector<'a>, node: NodeId, kind: ItemKind<'a>, style: &'a ComputedStyle, space_before: bool) {
        let width = match &kind {
            ItemKind::Word(_) | ItemKind::Break => 0.0, // measured after bidi levels are known
            ItemKind::Atomic { w, .. } => *w,
        };
        col.items.push(Item {
            node,
            kind,
            style,
            space_before,
            space_wraps: col.pending_space_wraps,
            soft_break: false,
            boxes: col.open.clone(),
            lead: std::mem::take(&mut col.pending_lead),
            trail: Vec::new(),
            width,
            level: 0,
            shift: col.shift,
        });
    }

    /// Inline formatting context for a run of inline-level siblings. Returns the height used.
    fn inline_run(&mut self, nodes: &[NodeId], x: f32, y: f32, w: f32, block: &'a ComputedStyle) -> f32 {
        let base_rtl = block.direction == Direction::Rtl;
        let mut pooled = std::mem::take(&mut self.item_pool);
        pooled.clear();
        let mut col = Collector {
            items: pooled,
            boxes: Vec::new(),
            open: Vec::new(),
            pending_lead: Vec::new(),
            pending_space: false,
            pending_space_wraps: true,
            has_rtl: false,
            origin: (x, y),
            shift: 0.0,
        };
        for &n in nodes {
            self.collect(n, &mut col, w);
        }
        let Collector { mut items, boxes, has_rtl, .. } = col;
        // a preserved newline at the very end of the content does not open an empty line
        if items
            .last()
            .is_some_and(|it| matches!(it.kind, ItemKind::Break) && matches!(self.doc.get(it.node).data, NodeData::Text(_)))
        {
            items.pop();
        }
        if items.is_empty() {
            self.item_pool = items;
            self.flush_abs_queue();
            return 0.0;
        }
        // --- bidi: resolve one level per item over the paragraph text
        if base_rtl || has_rtl {
            let mut para = String::new();
            let mut offs = Vec::with_capacity(items.len());
            for it in &items {
                if !para.is_empty() {
                    para.push(' ');
                }
                offs.push(para.len());
                match &it.kind {
                    ItemKind::Word(t) => para.push_str(t),
                    ItemKind::Break => para.push('\u{2029}'),
                    ItemKind::Atomic { .. } => para.push('\u{FFFC}'),
                }
            }
            let levels = bidi_levels(&para, base_rtl);
            // assign levels; words spanning a level change (e.g. "Rust،") split into bidi runs
            let mut split: Vec<Item<'a>> = Vec::with_capacity(items.len());
            for (it, &o) in items.into_iter().zip(&offs) {
                let lvl_at = |i: usize| levels.get(o + i).copied().unwrap_or(base_rtl as u8);
                let ItemKind::Word(t) = it.kind else {
                    split.push(Item { level: lvl_at(0), ..it });
                    continue;
                };
                let mut cuts: Vec<(usize, u8)> = vec![(0, lvl_at(0))];
                for (i, _) in t.char_indices().skip(1) {
                    let l = lvl_at(i);
                    if cuts.last().is_some_and(|c| c.1 != l) {
                        cuts.push((i, l));
                    }
                }
                if cuts.len() == 1 {
                    split.push(Item { level: cuts[0].1, ..it });
                    continue;
                }
                let n = cuts.len();
                let Item {
                    node,
                    style,
                    space_before,
                    space_wraps,
                    soft_break,
                    boxes,
                    lead,
                    trail,
                    shift,
                    ..
                } = it;
                let (mut lead, mut trail) = (Some(lead), Some(trail));
                for k in 0..n {
                    let end = if k + 1 < n { cuts[k + 1].0 } else { t.len() };
                    split.push(Item {
                        node,
                        kind: ItemKind::Word(&t[cuts[k].0..end]),
                        style,
                        space_before: k == 0 && space_before,
                        space_wraps,
                        soft_break: k == 0 && soft_break,
                        boxes: boxes.clone(),
                        lead: if k == 0 { lead.take().unwrap_or_default() } else { Vec::new() },
                        trail: if k + 1 == n { trail.take().unwrap_or_default() } else { Vec::new() },
                        width: 0.0,
                        level: cuts[k].1,
                        shift,
                    });
                }
            }
            items = split;
        }
        for it in items.iter_mut() {
            if let ItemKind::Word(t) = it.kind {
                it.width = self
                    .fm
                    .advance_styled(t, it.style.font_size, it.style.bold, it.style.monospace, it.level % 2 == 1);
            }
        }
        // --- greedy line breaking in logical order
        let space_w = |it: &Item| self.fm.advance_styled(" ", it.style.font_size, false, it.style.monospace, false);
        // break opportunities: at spaces / preserved-space runs and around atomic inlines
        // (never inside a word split into bidi runs, never where white-space forbids wrapping)
        let atomic = |k: usize| matches!(items[k].kind, ItemKind::Atomic { .. });
        let mut sc = std::mem::take(&mut self.scratch);
        let mut can_break = std::mem::take(&mut sc.can_break);
        can_break.clear();
        can_break.extend((0..items.len()).map(|i| {
            let it = &items[i];
            // a collapsible space breaks according to the white-space of the text it came from
            (it.space_before && it.space_wraps)
                || (it.soft_break && it.style.white_space.wraps())
                || ((atomic(i) || (i > 0 && atomic(i - 1))) && it.style.white_space.wraps() && (i == 0 || items[i - 1].style.white_space.wraps()))
        }));
        // width of the unbreakable segment starting at each item (e.g. "باشد.[۱۴]" across a <sup>)
        let mut seg_w = std::mem::take(&mut sc.seg_w);
        seg_w.clear();
        seg_w.resize(items.len(), 0.0);
        let mut acc = 0.0f32;
        for i in (0..items.len()).rev() {
            if matches!(items[i].kind, ItemKind::Break) {
                acc = 0.0;
                continue;
            }
            acc += items[i].outer_w();
            seg_w[i] = acc;
            if can_break[i] {
                acc = 0.0;
            }
        }
        let lines = std::mem::take(&mut sc.lines);
        let align = match (block.text_align, base_rtl) {
            (TextAlign::Start, false) | (TextAlign::End, true) | (TextAlign::Left, _) => TextAlign::Left,
            (TextAlign::Start, true) | (TextAlign::End, false) | (TextAlign::Right, _) => TextAlign::Right,
            (TextAlign::Center | TextAlign::WebkitCenter, _) => TextAlign::Center,
        };
        let strut = Self::text_metrics(self.fm, block);
        // one shared buffer for every word of this run (fragments slice into it)
        let mut word_range = std::mem::take(&mut sc.word_range);
        word_range.clear();
        let mut buf = std::mem::take(&mut sc.buf);
        buf.clear();
        for it in &items {
            if let ItemKind::Word(t) = it.kind {
                let a = buf.len();
                buf.push_str(t);
                word_range.push((a, buf.len()));
            } else {
                word_range.push((0, 0));
            }
        }
        let run_text: Arc<str> = Arc::from(buf.as_str());
        let all_ltr = !base_rtl && items.iter().all(|it| it.level == 0);
        let mut cy = y;
        let mut shifts = std::mem::take(&mut sc.shifts);
        let mut order = std::mem::take(&mut sc.order);
        let mut vis = std::mem::take(&mut sc.vis);
        let mut xs = std::mem::take(&mut sc.xs);
        let n_items = items.len();
        let strut_h = strut.0 + strut.1;
        let mut next_ls = 0usize;
        let mut guard = 0;
        while next_ls <= n_items {
            // --- break the next line (greedy, logical order) against the space left by floats at `cy`
            let ls = next_ls;
            let (lx, lr) = self.float_band(cy, cy + strut_h, x, w);
            let lw = lr - lx;
            let mut line_x = 0.0f32;
            let mut le = n_items;
            next_ls = n_items + 1;
            for i in ls..n_items {
                let it = &items[i];
                if matches!(it.kind, ItemKind::Break) {
                    le = i;
                    next_ls = i + 1;
                    break;
                }
                let space = if it.space_before && line_x > 0.0 { space_w(it) } else { 0.0 };
                let ww = it.outer_w();
                if ls < i && can_break[i] && line_x + space + seg_w[i] > lw + 0.5 {
                    le = i;
                    next_ls = i;
                    break;
                }
                line_x += space + ww;
            }
            // nothing fits beside a float: move below it and retry
            if lw < w - 0.5 && le > ls && line_x > lw + 0.5 && guard < 64 {
                if let Some(b) = self.next_float_bottom(cy) {
                    guard += 1;
                    cy = b;
                    next_ls = ls;
                    continue;
                }
            }
            let (x, w) = (lx, lw);
            // a block inside inline content sits in an anonymous block box of its own: the empty
            // line boxes on either side of it take no height, and its line has no strut
            let block_break = |i: usize| {
                items
                    .get(i)
                    .is_some_and(|it| matches!(it.kind, ItemKind::Break) && self.is_block_in_inline(it.node))
            };
            if le == ls && (block_break(le) || (ls == n_items && ls > 0 && block_break(ls - 1))) {
                continue;
            }
            let lone_block = le == ls + 1 && matches!(items[ls].kind, ItemKind::Atomic { .. }) && self.is_block_in_inline(items[ls].node);
            // vertical metrics: max ascent above baseline / descent below, with vertical-align shifts
            let (mut above, mut below) = if lone_block { (0.0, 0.0) } else { strut };
            shifts.clear();
            for it in &items[ls..le] {
                let (a, b, dy) = match &it.kind {
                    ItemKind::Atomic { h, .. } if lone_block => (*h, 0.0, 0.0),
                    ItemKind::Atomic { h, .. } => {
                        let h = *h;
                        match it.style.vertical_align {
                            VerticalAlign::Middle => {
                                let xh = block.font_size * 0.25;
                                (h / 2.0 + xh, h / 2.0 - xh, 0.0)
                            }
                            VerticalAlign::Top | VerticalAlign::TextTop => (strut.0, h - strut.0, 0.0),
                            VerticalAlign::Bottom | VerticalAlign::TextBottom => (h - strut.1, strut.1, 0.0),
                            VerticalAlign::Length(px) => (h + px, -px, 0.0),
                            VerticalAlign::Sub => (h - block.font_size * 0.2, block.font_size * 0.2, 0.0),
                            VerticalAlign::Super => (h + block.font_size * 0.35, -block.font_size * 0.35, 0.0),
                            VerticalAlign::Baseline => (h, 0.0, 0.0),
                        }
                    }
                    _ => {
                        let (a, b) = Self::text_metrics(self.fm, it.style);
                        let dy = it.shift;
                        (a - dy, b + dy, dy)
                    }
                };
                above = above.max(a);
                below = below.max(b);
                shifts.push(dy);
            }
            let baseline = cy + above;
            // visual order (rule L2) and horizontal positions
            let identity = all_ltr;
            order.clear();
            vis.clear();
            if identity {
                order.extend(ls..le);
            } else {
                let levels: Vec<u8> = (ls..le).map(|i| items[i].level).collect();
                vis.extend(visual_order(&levels));
                order.extend(vis.iter().map(|&k| ls + k));
            }
            xs.clear();
            let mut pen = 0.0f32;
            for (k, &i) in order.iter().enumerate() {
                if k > 0 {
                    let prev = order[k - 1];
                    let later = prev.max(i);
                    if items[later].space_before {
                        pen += space_w(&items[later]);
                    }
                }
                xs.push(pen);
                pen += items[i].outer_w();
            }
            let line_w = pen;
            let shift = match align {
                TextAlign::Center => (w - line_w) / 2.0,
                TextAlign::Right => w - line_w,
                _ => 0.0,
            }
            .max(if align == TextAlign::Right && line_w > w { w - line_w } else { 0.0 });
            let ox = x + shift;
            // inline box rectangles on this line, emitted before the text they decorate
            let mut rects: HashMap<u16, (f32, f32)> = HashMap::new();
            for (k, &i) in order.iter().enumerate() {
                let it = &items[i];
                if it.boxes.is_empty() {
                    continue;
                }
                let left = ox + xs[k];
                let right = left + it.outer_w();
                let rtl = it.level % 2 == 1;
                for &b in &it.boxes {
                    let mut l = left;
                    let mut r = right;
                    // boxes opening here start inside the lead of their enclosing boxes
                    if let Some(pos) = it.lead.iter().position(|e| e.0 == b) {
                        let ib = &boxes[b as usize].style;
                        let ms = nz(if ib.direction == Direction::Rtl { ib.margin[1] } else { ib.margin[3] });
                        let before: f32 = it.lead[..pos].iter().map(|e| e.1).sum::<f32>() + ms;
                        if rtl {
                            r -= before;
                        } else {
                            l += before;
                        }
                    }
                    if let Some(pos) = it.trail.iter().position(|e| e.0 == b) {
                        let ib = &boxes[b as usize].style;
                        let me = nz(if ib.direction == Direction::Rtl { ib.margin[3] } else { ib.margin[1] });
                        let after: f32 = it.trail[pos + 1..].iter().map(|e| e.1).sum::<f32>() + me;
                        if rtl {
                            l += after;
                        } else {
                            r -= after;
                        }
                    }
                    let e = rects.entry(b).or_insert((l, r));
                    e.0 = e.0.min(l);
                    e.1 = e.1.max(r);
                }
            }
            let mut ordered: Vec<(u16, (f32, f32))> = rects.into_iter().collect();
            ordered.sort_by_key(|e| e.0); // outer boxes were created first
            for (b, (l, r)) in ordered {
                let ib = &boxes[b as usize];
                let st = ib.style;
                if !st.paints() || (st.background.a == 0 && !st.has_bg_image() && st.border.iter().all(|&b| b == 0.0)) {
                    continue;
                }
                let asc = self.fm.ascent(st.font_size);
                let top = baseline - asc - st.padding[0] - st.border[0];
                let h = asc + st.font_size * 0.25 + st.padding[0] + st.padding[2] + st.border[0] + st.border[2];
                self.out.push(Fragment::Box {
                    node: ib.node,
                    border_box: Rect { x: l, y: top, w: r - l, h },
                    background: st.background,
                    border: st.border,
                    border_colors: [st.border_color_of(0), st.border_color_of(1), st.border_color_of(2), st.border_color_of(3)],
                });
            }
            for (k, &i) in order.iter().enumerate() {
                let line_pos = if identity { k } else { vis[k] };
                let dy = shifts[line_pos];
                let it = &mut items[i];
                let rtl = it.level % 2 == 1;
                let start_pad = if rtl { it.trail_w() } else { it.lead_w() };
                let ix = ox + xs[k] + start_pad;
                match &mut it.kind {
                    ItemKind::Word(_) => {
                        if !it.style.paints() {
                            continue;
                        }
                        let fs = it.style.font_size;
                        let (a, b) = word_range[i];
                        self.out.push(Fragment::Text {
                            node: it.node,
                            x: ix,
                            y: baseline + dy - self.fm.ascent(fs),
                            text: SharedStr::new(&run_text, a, b),
                            font_size: fs,
                            bold: it.style.bold,
                            italic: it.style.italic,
                            mono: it.style.monospace,
                            color: it.style.color,
                            width: it.width,
                            rtl,
                            underline: it.style.underline,
                        });
                    }
                    ItemKind::Atomic { frags, h, .. } => {
                        let hh = *h;
                        let top = match it.style.vertical_align {
                            VerticalAlign::Middle => baseline - block.font_size * 0.25 - hh / 2.0,
                            VerticalAlign::Top | VerticalAlign::TextTop => baseline - strut.0,
                            VerticalAlign::Bottom | VerticalAlign::TextBottom => baseline + strut.1 - hh,
                            VerticalAlign::Length(px) => baseline - px - hh,
                            VerticalAlign::Sub => baseline + block.font_size * 0.2 - hh,
                            VerticalAlign::Super => baseline - block.font_size * 0.35 - hh,
                            VerticalAlign::Baseline => baseline - hh,
                        };
                        for mut f in std::mem::take(frags) {
                            f.translate(ix, top);
                            self.out.push(f);
                        }
                    }
                    ItemKind::Break => {}
                }
            }
            cy += above + below;
        }
        items.clear();
        self.item_pool = items;
        self.scratch = Scratch {
            can_break,
            seg_w,
            word_range,
            lines,
            shifts,
            order,
            vis,
            xs,
            buf,
        };
        let _ = sc;
        self.flush_abs_queue();
        cy - y
    }

    /// (above, below) baseline for a line box strut of this style: half-leading model.
    fn text_metrics(fm: &dyn FontMetrics, s: &ComputedStyle) -> (f32, f32) {
        let fs = s.font_size;
        let lh = fs * s.line_height;
        let asc = fm.ascent(fs);
        let desc = fs * 0.25;
        let above = asc + (lh - asc - desc) / 2.0;
        (above, (lh - above).max(0.0))
    }

    // ---------------------------------------------------------------- flexbox

    /// Flex formatting context. Returns the content height used.
    fn flex(&mut self, n: NodeId, s: &'a ComputedStyle, cx: f32, cy: f32, cw: f32) -> f32 {
        let doc = self.doc;
        let column = matches!(s.flex_direction, FlexDirection::Column | FlexDirection::ColumnReverse);
        let reverse = matches!(s.flex_direction, FlexDirection::RowReverse | FlexDirection::ColumnReverse);
        let mut items: Vec<FlexItem> = Vec::new();
        let kids = self.flat_children(n);
        let mut i = 0;
        while i < kids.len() {
            let c = kids[i];
            let Some(cs) = self.style(c) else {
                i += 1;
                continue;
            };
            if cs.display == Display::None {
                i += 1;
                continue;
            }
            if cs.out_of_flow() && !matches!(doc.get(c).data, NodeData::Text(_)) {
                self.abs_queue.push((c, cx, cy, cw));
                i += 1;
                continue;
            }
            if let NodeData::Text(t) = &doc.get(c).data {
                // contiguous text → one anonymous item (whitespace-only text is dropped)
                let start = i;
                let mut has_text = !t.trim().is_empty();
                i += 1;
                while i < kids.len() {
                    if let NodeData::Text(t2) = &doc.get(kids[i]).data {
                        has_text |= !t2.trim().is_empty();
                        i += 1;
                    } else if matches!(doc.get(kids[i]).data, NodeData::Comment(_)) {
                        i += 1;
                    } else {
                        break;
                    }
                }
                if has_text {
                    let run: Vec<NodeId> = kids[start..i].to_vec();
                    let w: f32 = run.iter().map(|&k| self.max_content(k)).sum();
                    items.push(FlexItem {
                        node: c,
                        anon: Some(run),
                        order: 0,
                        margin: [0.0; 4],
                        hyp: w,
                        size: w,
                        grow: 0.0,
                        shrink: 1.0,
                        min: 0.0,
                        max: f32::INFINITY,
                    });
                }
                continue;
            }
            if matches!(doc.get(c).data, NodeData::Comment(_)) {
                i += 1;
                continue;
            }
            let extra = cs.h_extra();
            let m = cs.margin;
            let main_avail = cw;
            let basis = if column {
                0.0 // computed from layout below
            } else {
                match cs.flex_basis.map(|d| d.resolve(main_avail)) {
                    Some(b) => {
                        if cs.box_sizing_border {
                            b
                        } else {
                            b + extra
                        }
                    }
                    None => match Self::spec_content_w(cs, main_avail) {
                        Some(w) => w + extra,
                        None => {
                            if self.is_img(c) {
                                self.replaced_size(c, cs, main_avail).0 + extra
                            } else {
                                self.max_content(c) - nz(m[1]) - nz(m[3])
                            }
                        }
                    },
                }
            };
            let bs = if cs.box_sizing_border { 0.0 } else { extra };
            let (min, max) = if column {
                (0.0, f32::INFINITY)
            } else {
                (
                    cs.min_width.map(|d| d.resolve(cw) + bs).unwrap_or(0.0),
                    cs.max_width.map(|d| d.resolve(cw) + bs).unwrap_or(f32::INFINITY),
                )
            };
            let hyp = basis.clamp(min, max.max(min));
            items.push(FlexItem {
                node: c,
                anon: None,
                order: cs.order,
                margin: m,
                hyp,
                size: hyp,
                grow: cs.flex_grow,
                shrink: cs.flex_shrink,
                min,
                max,
            });
            i += 1;
        }
        items.sort_by_key(|it| it.order);
        if reverse {
            items.reverse();
        }
        let h = if column {
            self.flex_column(s, &mut items, cx, cy, cw)
        } else {
            self.flex_row(s, &mut items, cx, cy, cw)
        };
        self.flush_abs_queue();
        h
    }

    fn flex_row(&mut self, s: &'a ComputedStyle, items: &mut [FlexItem], cx: f32, cy: f32, cw: f32) -> f32 {
        let gap = s.column_gap;
        let rtl = s.direction == Direction::Rtl;
        let outer = |it: &FlexItem, size: f32| size + nz(it.margin[1]) + nz(it.margin[3]);
        // line breaking
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        let mut start = 0;
        let mut acc = 0.0;
        for (k, it) in items.iter().enumerate() {
            let o = outer(it, it.hyp);
            if s.flex_wrap && k > start && acc + gap + o > cw + 0.5 {
                lines.push(start..k);
                start = k;
                acc = o;
            } else {
                acc += if k > start { gap + o } else { o };
            }
        }
        lines.push(start..items.len());
        let definite_h = Self::spec_content_h(s);
        let mut y = cy;
        let nlines = lines.len();
        for (li, range) in lines.into_iter().enumerate() {
            let line = &mut items[range];
            if line.is_empty() {
                continue;
            }
            let used: f32 = line.iter().map(|it| outer(it, it.hyp)).sum::<f32>() + gap * (line.len() - 1) as f32;
            let free = cw - used;
            if free > 0.0 {
                let total_grow: f32 = line.iter().map(|it| it.grow).sum();
                if total_grow > 0.0 {
                    for it in line.iter_mut() {
                        it.size = (it.hyp + free * it.grow / total_grow).clamp(it.min, it.max.max(it.min));
                    }
                }
            } else if free < 0.0 {
                let total: f32 = line.iter().map(|it| it.shrink * it.hyp).sum();
                if total > 0.0 {
                    for it in line.iter_mut() {
                        it.size = (it.hyp + free * it.shrink * it.hyp / total).clamp(it.min, it.max.max(it.min)).max(0.0);
                    }
                }
            }
            let used: f32 = line.iter().map(|it| outer(it, it.size)).sum::<f32>() + gap * (line.len() - 1) as f32;
            let mut free = (cw - used).max(0.0);
            // auto margins absorb free space first
            let autos: usize = line.iter().map(|it| it.margin[1].is_nan() as usize + it.margin[3].is_nan() as usize).sum();
            let auto_share = if autos > 0 && free > 0.0 {
                let a = free / autos as f32;
                free = 0.0;
                a
            } else {
                0.0
            };
            let k = line.len() as f32;
            let (mut pos, between) = match s.justify_content {
                Justify::Start | Justify::Stretch => (0.0, 0.0),
                Justify::End => (free, 0.0),
                Justify::Center => (free / 2.0, 0.0),
                Justify::SpaceBetween if k > 1.0 => (0.0, free / (k - 1.0)),
                Justify::SpaceBetween => (0.0, 0.0),
                Justify::SpaceAround => (free / k / 2.0, free / k),
                Justify::SpaceEvenly => (free / (k + 1.0), free / (k + 1.0)),
            };
            // lay out each item at the line top
            let mut placed: Vec<(usize, f32, f32, f32)> = Vec::with_capacity(line.len()); // (frag start, outer h, top margin, bottom margin)
            for it in line.iter() {
                let (ms, me) = if rtl { (it.margin[1], it.margin[3]) } else { (it.margin[3], it.margin[1]) };
                let lead = if ms.is_nan() { auto_share } else { ms };
                let trail = if me.is_nan() { auto_share } else { me };
                let off = pos + lead;
                let x = if rtl { cx + cw - off - it.size } else { cx + off };
                let mt = nz(it.margin[0]);
                let mb = nz(it.margin[2]);
                let start = self.out.len();
                let h = match &it.anon {
                    Some(run) => {
                        let run = run.clone();
                        self.inline_run(&run, x, y, it.size, s)
                    }
                    None => self.block(it.node, x, y + mt, it.size, Some(it.size), true).border_h,
                };
                placed.push((start, h + mt + mb, mt, mb));
                pos = off + it.size + trail + gap + between;
            }
            let mut cross = placed.iter().map(|p| p.1).fold(0.0, f32::max);
            if nlines == 1 {
                if let Some(h) = definite_h {
                    cross = cross.max(h);
                }
            }
            // cross-axis alignment (each item owns the fragments up to the next item's start)
            let line_end = self.out.len();
            for (k, (it, &(start, oh, mt, mb))) in line.iter().zip(&placed).enumerate() {
                let end = placed.get(k + 1).map(|p| p.0).unwrap_or(line_end);
                let st = self.style(it.node);
                let align = st.and_then(|s| s.align_self).unwrap_or(s.align_items);
                let auto_h = it.anon.is_none() && st.is_some_and(|s| s.height.is_none());
                match align {
                    Align::Stretch if auto_h => {
                        if let Some(Fragment::Box { border_box, .. }) = self.out.get_mut(start) {
                            border_box.h = (cross - mt - mb).max(border_box.h);
                        }
                    }
                    Align::Center => {
                        let dy = (cross - oh) / 2.0;
                        for f in &mut self.out[start..end] {
                            f.translate(0.0, dy);
                        }
                    }
                    Align::End => {
                        for f in &mut self.out[start..end] {
                            f.translate(0.0, cross - oh);
                        }
                    }
                    _ => {}
                }
            }
            // later items' fragments were appended after earlier ones, so ranges are disjoint except the last
            y += cross;
            if li + 1 < nlines {
                y += s.row_gap;
            }
        }
        y - cy
    }

    fn flex_column(&mut self, s: &'a ComputedStyle, items: &mut [FlexItem], cx: f32, cy: f32, cw: f32) -> f32 {
        let gap = s.row_gap;
        let mut y = cy;
        let rtl = s.direction == Direction::Rtl;
        let mut ranges: Vec<(usize, f32)> = Vec::new();
        for (k, it) in items.iter().enumerate() {
            if k > 0 {
                y += gap;
            }
            let st = self.style(it.node);
            let align = st.and_then(|x| x.align_self).unwrap_or(s.align_items);
            let (ml, mr) = (nz(it.margin[3]), nz(it.margin[1]));
            let mt = nz(it.margin[0]);
            let mb = nz(it.margin[2]);
            let avail = (cw - ml - mr).max(0.0);
            let start = self.out.len();
            let (w, h) = match &it.anon {
                Some(run) => {
                    let run = run.clone();
                    let h = self.inline_run(&run, cx, y, cw, s);
                    (cw, h)
                }
                None => {
                    let cs = st;
                    let w = match cs.and_then(|cs| Self::spec_content_w(cs, cw).map(|w| w + cs.h_extra())) {
                        Some(w) => w,
                        None if align == Align::Stretch => avail,
                        None => (self.max_content(it.node) - ml - mr).min(avail),
                    };
                    let w = cs.map(|cs| Self::clamp_w(cs, w - cs.h_extra(), cw) + cs.h_extra()).unwrap_or(w);
                    let x = match (align, rtl) {
                        (Align::Center, _) => cx + ml + (avail - w) / 2.0,
                        (Align::End, false) | (Align::Start | Align::Stretch | Align::Baseline, true) => cx + cw - mr - w,
                        _ => cx + ml,
                    };
                    let r = self.block(it.node, x, y + mt, w, Some(w), true);
                    (w, r.border_h)
                }
            };
            let _ = w;
            ranges.push((start, mt + h + mb));
            y += mt + h + mb;
        }
        let used = y - cy;
        // justify-content only matters with a definite height
        if let Some(hh) = Self::spec_content_h(s) {
            let free = hh - used;
            if free > 0.0 {
                let k = items.len().max(1) as f32;
                let (first, between) = match s.justify_content {
                    Justify::Start | Justify::Stretch => (0.0, 0.0),
                    Justify::End => (free, 0.0),
                    Justify::Center => (free / 2.0, 0.0),
                    Justify::SpaceBetween if k > 1.0 => (0.0, free / (k - 1.0)),
                    Justify::SpaceBetween => (0.0, 0.0),
                    Justify::SpaceAround => (free / k / 2.0, free / k),
                    Justify::SpaceEvenly => (free / (k + 1.0), free / (k + 1.0)),
                };
                for (k, &(start, _)) in ranges.iter().enumerate() {
                    let end = ranges.get(k + 1).map(|r| r.0).unwrap_or(self.out.len());
                    let dy = first + between * k as f32;
                    for f in &mut self.out[start..end] {
                        f.translate(0.0, dy);
                    }
                }
            }
            return hh.max(used);
        }
        used
    }

    // ---------------------------------------------------------------- tables

    /// Table rows (`tr` nodes, through row groups), captions, and other in-flow content
    /// (laid out as an anonymous cell spanning the table).
    fn table_rows(&self, n: NodeId) -> (Vec<NodeId>, Vec<NodeId>, Vec<NodeId>) {
        let mut rows = Vec::new();
        let mut captions = Vec::new();
        let mut anon = Vec::new();
        for &c in &self.doc.get(n).children {
            let Some(cs) = self.style(c) else { continue };
            match &self.doc.get(c).data {
                NodeData::Text(t) => {
                    if !t.trim().is_empty() {
                        anon.push(c);
                    }
                    continue;
                }
                NodeData::Element(_) => {}
                _ => continue,
            }
            match cs.display {
                Display::TableRow => rows.push(c),
                Display::TableCaption => captions.push(c),
                Display::TableRowGroup => {
                    for &r in &self.doc.get(c).children {
                        if self.style(r).is_some_and(|rs| rs.display == Display::TableRow) && self.doc.element(r).is_some() {
                            rows.push(r);
                        }
                    }
                }
                Display::None => {}
                _ if cs.out_of_flow() => {}
                _ => anon.push(c),
            }
        }
        (rows, captions, anon)
    }

    fn row_cells(&self, r: NodeId) -> Vec<(NodeId, usize)> {
        self.doc
            .get(r)
            .children
            .iter()
            .copied()
            .filter(|&c| self.doc.element(c).is_some() && self.style(c).is_some_and(|s| s.display != Display::None && !s.out_of_flow()))
            .map(|c| {
                let span = self
                    .doc
                    .element(c)
                    .and_then(|e| e.attr("colspan"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 64);
                (c, span)
            })
            .collect()
    }

    /// Column max-content widths of a table (single-span cells first, then spanning cells spread).
    fn table_col_widths(&self, grid: &[Vec<(NodeId, usize)>], ncols: usize, sp: f32) -> Vec<f32> {
        let mut colw = vec![0.0f32; ncols];
        let mut spanning = Vec::new();
        for row in grid {
            let mut col = 0;
            for &(cell, span) in row {
                let w = self.max_content(cell);
                if span == 1 {
                    if let Some(c) = colw.get_mut(col) {
                        *c = c.max(w);
                    }
                } else {
                    spanning.push((col, span, w));
                }
                col += span;
            }
        }
        for (col, span, w) in spanning {
            let end = (col + span).min(ncols);
            if col >= end {
                continue;
            }
            let have: f32 = colw[col..end].iter().sum::<f32>() + sp * (end - col).saturating_sub(1) as f32;
            if w > have {
                let add = (w - have) / (end - col) as f32;
                for c in &mut colw[col..end] {
                    *c += add;
                }
            }
        }
        colw
    }

    /// Max-content width of a table's content box: its columns side by side (not row by row).
    fn table_max_content(&self, n: NodeId, s: &ComputedStyle) -> f32 {
        let (rows, captions, anon) = self.table_rows(n);
        let grid: Vec<Vec<(NodeId, usize)>> = rows.iter().map(|&r| self.row_cells(r)).collect();
        let ncols = grid.iter().map(|r| r.iter().map(|c| c.1).sum::<usize>()).max().unwrap_or(0);
        let sp = s.border_spacing;
        let cols = if ncols == 0 {
            0.0
        } else {
            self.table_col_widths(&grid, ncols, sp).iter().sum::<f32>() + sp * (ncols + 1) as f32
        };
        captions.iter().chain(anon.iter()).map(|&c| self.max_content(c)).fold(cols, f32::max)
    }

    /// Table formatting context (auto layout approximation). Returns the content height used.
    fn table(&mut self, n: NodeId, s: &'a ComputedStyle, cx: f32, cy: f32, cw: f32) -> f32 {
        let (rows, captions, anon) = self.table_rows(n);
        let sp = s.border_spacing;
        let mut y = cy;
        let (bottom_caps, top_caps): (Vec<NodeId>, Vec<NodeId>) = captions.into_iter().partition(|&c| self.style(c).is_some_and(|cs| cs.caption_bottom));
        for c in top_caps {
            let r = self.block(c, cx, y, cw, None, true);
            y += r.border_h;
        }
        // content that is neither row nor caption: one anonymous full-width cell
        if !anon.is_empty() {
            let mut i = 0;
            while i < anon.len() {
                if self.is_block(anon[i]) {
                    let r = self.block(anon[i], cx, y, cw, None, true);
                    y += r.border_h;
                    i += 1;
                } else {
                    let start = i;
                    while i < anon.len() && !self.is_block(anon[i]) {
                        i += 1;
                    }
                    let run: Vec<NodeId> = anon[start..i].to_vec();
                    y += self.inline_run(&run, cx, y, cw, s);
                }
            }
        }
        let grid: Vec<Vec<(NodeId, usize)>> = rows.iter().map(|&r| self.row_cells(r)).collect();
        let ncols = grid.iter().map(|r| r.iter().map(|c| c.1).sum::<usize>()).max().unwrap_or(0);
        if ncols == 0 {
            for c in bottom_caps {
                let r = self.block(c, cx, y, cw, None, true);
                y += r.border_h;
            }
            return y - cy;
        }
        let mut colw = self.table_col_widths(&grid, ncols, sp);
        let avail = (cw - sp * (ncols + 1) as f32).max(0.0);
        let total: f32 = colw.iter().sum();
        if total > avail && total > 0.0 {
            // squeeze: keep narrow columns, shrink wide ones proportionally to their excess
            let fair = avail / ncols as f32;
            let narrow: f32 = colw.iter().filter(|&&w| w <= fair).sum();
            let wide: f32 = colw.iter().filter(|&&w| w > fair).sum();
            let room = (avail - narrow).max(0.0);
            for w in &mut colw {
                if *w > fair && wide > 0.0 {
                    *w = *w / wide * room;
                }
            }
        } else if total < avail && total > 0.0 && (s.width.is_some() || s.min_width.is_some()) {
            let f = avail / total;
            for w in &mut colw {
                *w *= f;
            }
        }
        let rtl = s.direction == Direction::Rtl;
        y += sp;
        for (ri, row) in grid.iter().enumerate() {
            let row_node = rows[ri];
            let row_style = self.style(row_node);
            let row_frag = self.out.len();
            if let Some(rs) = row_style {
                self.out.push(self.box_fragment(row_node, rs));
            }
            let mut col = 0;
            let mut x_off = sp;
            let mut cells: Vec<(usize, f32, NodeId)> = Vec::new(); // (frag start, border height, node)
            for &(cell, span) in row {
                let end = (col + span).min(ncols);
                let w = colw[col..end].iter().sum::<f32>() + sp * (end - col).saturating_sub(1) as f32;
                let x = if rtl { cx + cw - x_off - w } else { cx + x_off };
                let start = self.out.len();
                let r = self.block(cell, x, y, w, Some(w), true);
                cells.push((start, r.border_h, cell));
                x_off += w + sp;
                col = end;
            }
            // a row's own `height` is a minimum (e.g. HN's `<tr class=spacer style="height:5px">`)
            let min_row_h = row_style.and_then(Self::spec_content_h).unwrap_or(0.0);
            let row_h = cells.iter().map(|c| c.1).fold(min_row_h, f32::max);
            // stretch cell boxes to the row height; vertical-align content (middle by default)
            for (k, &(start, h, cell)) in cells.iter().enumerate() {
                let end = cells.get(k + 1).map(|c| c.0).unwrap_or(self.out.len());
                if let Some(Fragment::Box { border_box, .. }) = self.out.get_mut(start) {
                    border_box.h = row_h;
                }
                let va = self.style(cell).map(|s| s.vertical_align).unwrap_or(VerticalAlign::Middle);
                let dy = match va {
                    VerticalAlign::Top | VerticalAlign::TextTop => 0.0,
                    VerticalAlign::Bottom | VerticalAlign::TextBottom => row_h - h,
                    _ => (row_h - h) / 2.0,
                };
                if dy > 0.0 && start + 1 < end {
                    for f in &mut self.out[start + 1..end] {
                        f.translate(0.0, dy);
                    }
                }
            }
            if row_style.is_some() {
                if let Some(Fragment::Box { border_box, .. }) = self.out.get_mut(row_frag) {
                    *border_box = Rect { x: cx, y, w: cw, h: row_h };
                }
            }
            y += row_h + sp;
        }
        for c in bottom_caps {
            let r = self.block(c, cx, y, cw, None, true);
            y += r.border_h;
        }
        y - cy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alnilam_style::{author_sheets, StyleEngine};

    fn run_with(html: &str, vw: f32, imgs: &IntrinsicSizes) -> (Document, LayoutResult) {
        let d = Document::parse(html);
        let mut e = StyleEngine::default();
        for s in author_sheets(&d) {
            e.add_sheet(s);
        }
        let m = e.compute(&d);
        let r = layout_with_images(&d, &m, vw, &ApproxMetrics, imgs);
        (d, r)
    }

    fn run(html: &str, vw: f32) -> LayoutResult {
        run_with(html, vw, &IntrinsicSizes::new()).1
    }

    fn boxes(r: &LayoutResult) -> Vec<Rect> {
        r.fragments
            .iter()
            .filter_map(|f| if let Fragment::Box { border_box, .. } = f { Some(*border_box) } else { None })
            .collect()
    }

    fn texts(r: &LayoutResult) -> Vec<(String, f32, f32)> {
        r.fragments
            .iter()
            .filter_map(|f| {
                if let Fragment::Text { text, x, y, .. } = f {
                    Some((text.to_string(), *x, *y))
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn wraps_lines() {
        let r = run("<body style='margin:0'><p style='margin:0'>aaaa bbbb cccc dddd</p>", 100.0);
        let ys: Vec<f32> = texts(&r).iter().map(|t| t.2).collect();
        assert_eq!(ys.len(), 4);
        assert!(ys[3] > ys[0], "should wrap onto multiple lines");
    }

    #[test]
    fn block_stacking_and_centering() {
        let r = run(
            "<body style='margin:0'><div style='width:100px;height:50px;margin:0 auto'></div><div style='height:20px'></div>",
            300.0,
        );
        let b = boxes(&r);
        // html, body, div1, div2
        assert_eq!(
            b[2],
            Rect {
                x: 100.0,
                y: 0.0,
                w: 100.0,
                h: 50.0
            }
        );
        assert_eq!(b[3].y, 50.0);
        assert_eq!(r.content_height, 70.0);
    }

    #[test]
    fn parent_child_margin_collapse() {
        // body margin 8 collapses with div 20 and p 30 → first content at 30; bottom escapes too
        let r = run(
            "<body style='margin:8px'><div style='margin-top:20px'><p style='margin:30px 0;height:10px'></p></div></body>",
            300.0,
        );
        let b = boxes(&r);
        // html, body, div, p
        assert_eq!(b[1].y, 30.0, "body border-top moves down by the collapsed margin");
        assert_eq!(b[2].y, 30.0);
        assert_eq!(b[3].y, 30.0);
        assert_eq!(b[2].h, 10.0);
        assert_eq!(r.content_height, 70.0, "30 + 10 + collapsed bottom 30");
        // padding on the parent prevents collapse
        let r = run(
            "<body style='margin:0'><div style='padding-top:1px'><p style='margin-top:30px;height:10px'></p></div></body>",
            300.0,
        );
        let b = boxes(&r);
        assert_eq!(b[2].y, 0.0);
        assert_eq!(b[3].y, 31.0);
        // negative margins: 20 + (-5) = 15 between siblings
        let r = run(
            "<body style='margin:0'><div style='height:10px;margin-bottom:20px'></div><div style='height:10px;margin-top:-5px'></div>",
            300.0,
        );
        assert_eq!(boxes(&r)[3].y, 25.0);
    }

    #[test]
    fn min_max_width_height() {
        let r = run("<body style='margin:0'><div style='max-width:50%;margin:0 auto;min-height:40px'></div><div style='width:10px;min-width:30px;max-height:5px;height:100px'></div>", 400.0);
        let b = boxes(&r);
        assert_eq!(
            b[2],
            Rect {
                x: 100.0,
                y: 0.0,
                w: 200.0,
                h: 40.0
            }
        );
        assert_eq!((b[3].w, b[3].h), (30.0, 5.0));
    }

    #[test]
    fn inline_block_shrink_to_fit_and_baseline() {
        let r = run(
            "<body style='margin:0'><p style='margin:0'>ab <span style='display:inline-block;padding:4px;border:2px solid red'>xyz</span> cd</p>",
            400.0,
        );
        let b = boxes(&r);
        // html, body, p, inline-block
        let ib = b[3];
        let xyz = 3.0 * 16.0 * 0.52;
        assert!((ib.w - (xyz + 12.0)).abs() < 0.01, "shrink-to-fit width {}", ib.w);
        let t = texts(&r);
        assert_eq!(t[0].0, "ab");
        let cd = t.iter().find(|t| t.0 == "cd").expect("cd");
        assert!(cd.1 > ib.x + ib.w, "text after inline-block continues on the same line");
        assert!(ib.h > 16.0 * 1.2, "inline-block taller than a text line");
    }

    #[test]
    fn inline_box_decoration() {
        let r = run(
            "<body style='margin:0'><p style='margin:0'>a <b style='background:yellow;padding:0 10px'>bb</b> c</p>",
            400.0,
        );
        let b = boxes(&r);
        let deco = b[3];
        let t = texts(&r);
        let bb = t.iter().find(|t| t.0 == "bb").expect("bb");
        assert!((deco.x - (bb.1 - 10.0)).abs() < 0.01);
        assert!((deco.w - (2.0 * 16.0 * 0.56 + 20.0)).abs() < 0.01);
        let c = t.iter().find(|t| t.0 == "c").expect("c");
        assert!(c.1 >= deco.x + deco.w, "padding pushes following text");
    }

    #[test]
    fn rtl_alignment_and_bidi_order() {
        let r = run("<body style='margin:0'><p dir=rtl style='margin:0'>سلام Rust دنیا</p>", 400.0);
        let t = texts(&r);
        let x = |s: &str| t.iter().find(|t| t.0 == s).map(|t| t.1).expect("word");
        // visual order left→right: دنیا, Rust, سلام  (first logical word is rightmost)
        assert!(x("دنیا") < x("Rust") && x("Rust") < x("سلام"));
        let last = t.iter().map(|t| t.1).fold(0.0f32, f32::max);
        assert!(last > 300.0, "start-aligned RTL text hugs the right edge");
        // "Rust،" splits into an LTR run and an RTL comma placed to its left
        let r2 = run("<body style='margin:0'><p dir=rtl style='margin:0'>با Rust، سریع</p>", 400.0);
        let t2 = texts(&r2);
        let x2 = |s: &str| t2.iter().find(|t| t.0 == s).map(|t| t.1).expect("piece");
        assert!(x2("،") < x2("Rust"));
        let rtl_flag = r.fragments.iter().any(|f| matches!(f, Fragment::Text { text, rtl: true, .. } if text == "سلام"));
        assert!(rtl_flag);
    }

    #[test]
    fn images_intrinsic_attrs_and_aspect() {
        let html = "<body style='margin:0'><img id=a><img id=b width=50><img id=c style='display:block;max-width:100px'></body>";
        let d = Document::parse(html);
        let ids: Vec<NodeId> = (0..d.nodes.len() as u32).map(NodeId).filter(|&n| d.tag(n) == Some("img")).collect();
        let mut imgs = IntrinsicSizes::new();
        for &i in &ids {
            imgs.insert(i, (200.0, 100.0));
        }
        let (_, r) = run_with(html, 400.0, &imgs);
        let rects: Vec<Rect> = r
            .fragments
            .iter()
            .filter_map(|f| if let Fragment::Image { rect, .. } = f { Some(*rect) } else { None })
            .collect();
        assert_eq!(rects.len(), 3);
        assert_eq!((rects[0].w, rects[0].h), (200.0, 100.0));
        assert_eq!((rects[1].w, rects[1].h), (50.0, 25.0));
        assert_eq!(rects[1].x, 200.0, "second image follows the first on the line");
        assert_eq!((rects[2].w, rects[2].h), (100.0, 50.0));
        assert!(rects[2].y >= 100.0, "block image starts below the inline line");
    }

    fn texts_of(r: &LayoutResult) -> Vec<(String, f32, f32, bool)> {
        r.fragments
            .iter()
            .filter_map(|f| {
                if let Fragment::Text { text, x, y, rtl, .. } = f {
                    Some((text.to_string(), *x, *y, *rtl))
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn flex_row_grow_justify_gap_and_rtl() {
        let r = run(
            "<body style='margin:0'><div style='display:flex;gap:10px'><div style='width:50px;height:20px'></div><div style='flex:1;height:30px'></div><div style='width:40px;height:10px'></div></div>",
            300.0,
        );
        let b = boxes(&r);
        // html, body, flex container, 3 items
        assert_eq!((b[3].x, b[3].w), (0.0, 50.0));
        assert_eq!((b[4].x, b[4].w), (60.0, 190.0), "flex:1 takes the free space");
        assert_eq!((b[5].x, b[5].w), (260.0, 40.0));
        assert_eq!(b[2].h, 30.0);
        assert_eq!(b[3].h, 20.0, "explicit height is not stretched");
        let r = run(
            "<body style='margin:0'><div dir=rtl style='display:flex;justify-content:space-between;align-items:center;height:40px'><span style='width:20px;height:10px'></span><span style='width:30px;height:20px'></span></div>",
            200.0,
        );
        let b = boxes(&r);
        assert_eq!((b[3].x, b[3].w), (180.0, 20.0), "first item starts at the right in RTL");
        assert_eq!(b[4].x, 0.0);
        assert_eq!((b[3].y, b[4].y), (15.0, 10.0), "align-items: center");
        // wrap + column
        let r = run(
            "<body style='margin:0'><div style='display:flex;flex-wrap:wrap;row-gap:5px'><i style='width:60px;height:10px'></i><i style='width:60px;height:10px'></i></div><div style='display:flex;flex-direction:column;align-items:flex-end'><b style='width:30px;height:7px'></b><b style='width:20px;height:7px'></b></div>",
            100.0,
        );
        let b = boxes(&r);
        assert_eq!((b[3].y, b[4].y, b[4].x), (0.0, 15.0, 0.0), "second item wraps to a new line");
        assert_eq!(b[5].y, 25.0);
        assert_eq!((b[6].x, b[7].x, b[7].y), (70.0, 80.0, 32.0));
    }

    #[test]
    fn table_columns_and_colspan() {
        let r = run(
            "<body style='margin:0'><table style='border-spacing:0'><tr><td style='width:50px'>a</td><td>bbbb</td></tr><tr><td colspan=2>ccccccccc</td></tr></table>",
            400.0,
        );
        let b = boxes(&r);
        // html, body, table, tbody? (no implied tbody), row, cell, cell, row, cell
        let cells: Vec<Rect> = r
            .fragments
            .iter()
            .filter_map(|f| {
                if let Fragment::Box { node, border_box, .. } = f {
                    Some((*node, *border_box))
                } else {
                    None
                }
            })
            .filter(|(_, rect)| rect.h > 0.0)
            .map(|x| x.1)
            .collect();
        assert!(b.len() >= 7, "{b:?}");
        let t = texts(&r);
        let x = |s: &str| t.iter().find(|t| t.0 == s).map(|t| t.1).expect("cell text");
        assert!(x("bbbb") >= 52.0, "second column starts after the 50px first column + padding");
        let c = t.iter().find(|t| t.0 == "ccccccccc").expect("spanning cell");
        assert!(c.2 > t[0].2, "second row below the first");
        let _ = cells;
    }

    #[test]
    fn list_markers_decimal_persian_rtl() {
        let r = run(
            "<body style='margin:0'><ol start=3 style='margin:0'><li>a<li>b</ol><ul dir=rtl style='list-style:persian;margin:0'><li>الف<li>ب</ul>",
            400.0,
        );
        let t = texts_of(&r);
        assert!(t.iter().any(|t| t.0 == "3." && t.1 < 40.0));
        assert!(t.iter().any(|t| t.0 == "4."));
        let m = t.iter().find(|t| t.0 == "۲.").expect("persian marker");
        assert!(m.1 > 360.0 && m.3, "RTL marker sits right of the content: {m:?}");
        assert_eq!(marker_text(ListStyle::UpperRoman, 14).as_deref(), Some("XIV."));
        assert_eq!(marker_text(ListStyle::LowerAlpha, 28).as_deref(), Some("ab."));
    }

    #[test]
    fn white_space_pre_and_nowrap() {
        let r = run("<body style='margin:0'><pre style='margin:0'>\nfn a() {\n    b();\n}\n</pre>", 400.0);
        let t = texts_of(&r);
        let ys: Vec<f32> = t.iter().filter(|t| !t.0.trim().is_empty()).map(|t| t.2).collect();
        assert_eq!(ys.len(), 5, "{t:?}");
        assert!(ys[0] == ys[2] && ys[3] > ys[2] && ys[4] > ys[3], "one line per source line: {ys:?}");
        assert!(t.iter().any(|t| t.0 == "    "), "indentation preserved");
        assert!(r.content_height < 3.0 * 16.0 * 1.2 + 1.0, "leading/trailing newline dropped");
        // nowrap items with normal spaces between them: breaks only between items
        let r = run(
            "<body style='margin:0'><p style='margin:0'><span style='white-space:nowrap'>aa bb</span> <span style='white-space:nowrap'>cc dd</span></p>",
            60.0,
        );
        let t = texts_of(&r);
        let y = |s: &str| t.iter().find(|t| t.0 == s).map(|t| t.2).expect("word");
        assert_eq!(y("aa"), y("bb"));
        assert_eq!(y("cc"), y("dd"));
        assert!(y("cc") > y("bb"));
    }

    #[test]
    fn unbreakable_segment_moves_to_next_line() {
        // "xx" + <sup>[1]</sup> has no break opportunity inside: the whole segment wraps
        let r = run("<body style='margin:0'><p style='margin:0'>aaaa bbbb xx<sup>[1]</sup> c</p>", 100.0);
        let t = texts_of(&r);
        let y = |s: &str| t.iter().find(|t| t.0 == s).map(|t| t.2).expect("word");
        assert!(y("xx") > y("aaaa"), "segment wrapped");
        assert!(y("[1]") < y("xx"), "sup raised above the baseline: {t:?}");
    }

    #[test]
    fn bidi_brackets_in_rtl() {
        let r = run(
            "<body style='margin:0'><p dir=rtl style='margin:0'>دکمه (hover) و</p><p style='margin:0'>English (فارسی) text</p>",
            600.0,
        );
        let t = texts_of(&r);
        let f = |s: &str, k: usize| t.iter().filter(|t| t.0 == s).nth(k).cloned().expect("piece");
        // RTL paragraph: brackets resolve to the paragraph direction (N0) and are drawn mirrored (rtl run)
        let (open, close, hover, word) = (f("(", 0), f(")", 0), f("hover", 0), f("دکمه", 0));
        assert!(open.3 && close.3, "brackets are RTL runs → mirrored glyphs");
        assert!(close.1 < hover.1 && hover.1 < open.1 && open.1 < word.1, "visual order ) hover ( دکمه");
        // LTR paragraph: brackets around Persian stay LTR (not mirrored)
        let (o2, c2) = (f("(", 1), f(")", 1));
        assert!(!o2.3 && !c2.3);
        assert!(o2.1 < c2.1);
    }

    #[test]
    fn valign_middle_relative_abs_and_clip() {
        let mut imgs = IntrinsicSizes::new();
        let html = "<body style='margin:0'><div style='overflow:hidden;height:20px;position:relative;left:5px'><img style='vertical-align:middle' width=40 height=40>x<span style='position:absolute'>abs</span></div><p style='margin:0'>after</p>";
        let d = Document::parse(html);
        if let Some(i) = d.find("img") {
            imgs.insert(i, (40.0, 40.0));
        }
        let (_, r) = run_with(html, 300.0, &imgs);
        let clip = r
            .fragments
            .iter()
            .find_map(|f| if let Fragment::ClipStart { rect } = f { Some(*rect) } else { None })
            .expect("clip");
        assert_eq!((clip.x, clip.h), (5.0, 20.0), "clip rect follows the relative offset");
        assert!(r.fragments.iter().any(|f| matches!(f, Fragment::ClipEnd)));
        let t = texts_of(&r);
        let after = t.iter().find(|t| t.0 == "after").expect("after");
        assert_eq!(
            after.2,
            20.0 + (16.0 * 1.2 - 16.0 * 0.8 - 4.0) / 2.0,
            "absolute box takes no space; height:20px respected"
        );
        assert!(t.iter().any(|t| t.0 == "abs"));
    }

    #[test]
    fn floats_shorten_lines_and_clear() {
        let html = "<body style='margin:0'><div style='float:right;width:100px;height:50px'></div><p style='margin:0'>aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn</p><div style='clear:both;height:5px'></div><div dir=rtl><div style='float:left;width:50px;height:10px'></div></div>";
        let r = run(html, 200.0);
        let b = boxes(&r);
        let find = |w: f32, h: f32| b.iter().copied().find(|r| r.w == w && r.h == h).expect("box");
        let fr = find(100.0, 50.0);
        assert_eq!((fr.x, fr.y), (100.0, 0.0), "right float");
        let t = texts(&r);
        assert!(
            t.iter().filter(|t| t.2 < 50.0).all(|t| t.1 + 4.0 * 16.0 * 0.52 <= 100.5),
            "lines beside the float stay left of it"
        );
        assert!(t.iter().any(|t| t.2 >= 50.0 && t.1 > 100.0), "lines below the float use the full width");
        assert!(find(200.0, 5.0).y >= 50.0, "clear: both moves below the float");
        assert_eq!(find(50.0, 10.0).x, 0.0, "float:left in RTL still goes left");
        let last_box = r
            .fragments
            .iter()
            .rposition(|f| matches!(f, Fragment::Box { border_box, .. } if border_box.w == 100.0 && border_box.h == 50.0));
        let first_text = r.fragments.iter().position(|f| matches!(f, Fragment::Text { .. }));
        assert!(last_box > first_text, "floats paint after in-flow content of their BFC");
    }

    #[test]
    fn absolute_uses_nearest_positioned_ancestor() {
        let html = "<body style='margin:0'><div style='height:30px'></div>\
            <div style='position:relative;margin-left:40px;width:200px;height:100px;padding:5px'>\
              <div><div><div style='position:absolute;right:10px;bottom:0;width:20px;height:7px'></div></div></div>\
              <div style='position:absolute;top:50%;left:0;width:11px;height:3px'></div>\
            </div>\
            <div style='position:fixed;top:0;right:0;width:13px;height:13px'></div>";
        let r = run(html, 400.0);
        let b = boxes(&r);
        let find = |w: f32, h: f32| b.iter().copied().find(|r| r.w == w && r.h == h).expect("box");
        // containing block = padding box of the relative div: x 40..250, y 30..140
        let a = find(20.0, 7.0);
        assert_eq!((a.x, a.y), (40.0 + 210.0 - 10.0 - 20.0, 30.0 + 110.0 - 7.0), "right/bottom against the CB");
        let c = find(11.0, 3.0);
        assert_eq!((c.x, c.y), (40.0, 30.0 + 55.0), "top:50% of the CB height");
        let f = find(13.0, 13.0);
        assert_eq!((f.x, f.y), (387.0, 0.0), "fixed uses the viewport");
        assert!(
            !r.fragments.iter().any(|f| matches!(f, Fragment::LayerStart { .. } | Fragment::LayerEnd)),
            "markers stripped"
        );
    }

    #[test]
    fn z_index_orders_paint() {
        let html = "<body style='margin:0'><div style='position:relative'>\
            <div style='position:absolute;z-index:5;width:15px;height:15px'></div>\
            <div style='position:absolute;z-index:-1;width:16px;height:16px'></div>\
            <div style='position:relative;width:17px;height:17px'></div>\
            <div style='width:18px;height:18px'></div></div>";
        let r = run(html, 400.0);
        let pos = |w: f32| {
            r.fragments
                .iter()
                .position(|f| matches!(f, Fragment::Box { border_box, .. } if border_box.w == w && border_box.h == w))
                .expect("box")
        };
        assert!(pos(16.0) < pos(18.0), "negative z below in-flow content");
        assert!(pos(18.0) < pos(17.0), "positioned (z auto) above in-flow content");
        assert!(pos(17.0) < pos(15.0), "z-index 5 on top");
    }

    #[test]
    fn float_inside_positioned_paints_above_its_background() {
        let html = "<body style='margin:0'><div style='position:relative;background:white;width:300px'>\
            <div style='float:right;width:21px;height:21px;background:red'></div><p>text</p></div>";
        let r = run(html, 400.0);
        let pos = |w: f32| {
            r.fragments
                .iter()
                .position(|f| matches!(f, Fragment::Box { border_box, .. } if border_box.w == w))
                .expect("box")
        };
        assert!(pos(300.0) < pos(21.0), "float paints after the positioned container's background");
    }

    fn run_vp(html: &str, vp: Viewport) -> LayoutResult {
        let d = Document::parse(html);
        let mut e = StyleEngine::default();
        for s in author_sheets(&d) {
            e.add_sheet(s);
        }
        let m = e.compute(&d);
        layout_in_viewport(&d, &m, &vp, &ApproxMetrics, &IntrinsicSizes::new())
    }

    /// Border box of the first box with this width.
    fn box_w(r: &LayoutResult, w: f32) -> Rect {
        boxes(r).into_iter().find(|b| b.w == w).unwrap_or_else(|| panic!("no box {w} wide"))
    }

    #[test]
    fn sticky_follows_scroll_within_containing_block() {
        let page = |container_h: u32| {
            format!(
                "<body style='margin:0'><div style='height:{container_h}px;width:500px'>\
                 <div style='height:100px;width:401px'></div>\
                 <div style='position:sticky;top:10px;height:50px;width:402px'><p style='width:403px;margin:0'>t</p></div>\
                 </div><div style='height:3000px;width:404px'></div>"
            )
        };
        let vp = |scroll_y: f32| Viewport {
            width: 800.0,
            height: 400.0,
            scroll_y,
        };
        // not scrolled far enough: stays in flow
        let r = run_vp(&page(1000), vp(50.0));
        assert_eq!(box_w(&r, 402.0).y, 100.0);
        // scrolled past it: pinned 10px below the viewport top, children move with it
        let r = run_vp(&page(1000), vp(300.0));
        assert_eq!(box_w(&r, 402.0).y, 310.0);
        assert_eq!(box_w(&r, 403.0).y, 310.0);
        assert_eq!(box_w(&r, 404.0).y, 1000.0, "later content is not affected");
        // the containing block ends at 400: the box stops at its bottom edge
        let r = run_vp(&page(400), vp(600.0));
        assert_eq!(box_w(&r, 402.0).y, 350.0);
        // the full-page render (scroll 0) leaves it in flow
        let r = run(&page(1000), 800.0);
        assert_eq!(box_w(&r, 402.0).y, 100.0);
    }

    #[test]
    fn sticky_bottom_and_scroll_container() {
        // bottom: 0 pins a box below the fold to the viewport bottom (not above its containing block)
        let html = "<body style='margin:0'><div style='height:2000px'><div style='height:1500px;width:401px'></div>\
            <div style='position:sticky;bottom:0;height:40px;width:402px'></div></div>";
        let r = run_vp(
            html,
            Viewport {
                width: 800.0,
                height: 600.0,
                scroll_y: 0.0,
            },
        );
        assert_eq!(box_w(&r, 402.0).y, 560.0);
        // inside an overflow container the container's box is the reference (it is not scrolled)
        let html = "<body style='margin:0'><div style='height:500px;width:300px'></div>\
            <div style='overflow:auto;height:200px;width:301px'><div style='height:20px'></div>\
            <div style='position:sticky;top:0;height:30px;width:302px'></div></div>";
        let r = run_vp(
            html,
            Viewport {
                width: 800.0,
                height: 600.0,
                scroll_y: 1000.0,
            },
        );
        assert_eq!(box_w(&r, 302.0).y, 520.0, "unaffected by the window scroll");
        assert!(!r.fragments.iter().any(|f| matches!(f, Fragment::StickyStart { .. } | Fragment::StickyEnd)));
    }

    #[test]
    fn fixed_uses_viewport_at_scroll_offset() {
        let html = "<body style='margin:0'><div style='height:5000px'></div>\
            <div style='position:fixed;bottom:0;left:0;height:30px;width:321px'></div>\
            <div style='position:fixed;top:5px;right:0;height:10px;width:322px'></div>";
        let r = run_vp(
            html,
            Viewport {
                width: 1000.0,
                height: 700.0,
                scroll_y: 2000.0,
            },
        );
        assert_eq!(box_w(&r, 321.0).y, 2670.0);
        assert_eq!((box_w(&r, 322.0).x, box_w(&r, 322.0).y), (678.0, 2005.0));
    }

    #[test]
    fn opacity_and_transform_create_stacking_contexts() {
        let pos = |r: &LayoutResult, w: f32| {
            r.fragments
                .iter()
                .position(|f| matches!(f, Fragment::Box { border_box, .. } if border_box.w == w))
                .unwrap_or_else(|| panic!("box {w}"))
        };
        // the z-index:10 child is confined to its opacity:0.5 parent's context (z 0), so the
        // later z-index:1 sibling paints above it
        let html = "<body style='margin:0'><div style='opacity:0.5;width:300px;height:50px'>\
            <div style='position:relative;z-index:10;width:31px;height:10px'></div></div>\
            <div style='position:relative;z-index:1;width:32px;height:10px'></div>";
        let r = run(html, 400.0);
        assert!(pos(&r, 31.0) < pos(&r, 32.0), "child of the opacity context paints below z-index 1");
        // the group is wrapped in an opacity marker that encloses the child
        let start = r
            .fragments
            .iter()
            .position(|f| matches!(f, Fragment::OpacityStart { alpha } if (*alpha - 0.5).abs() < 1e-6));
        let end = r.fragments.iter().position(|f| matches!(f, Fragment::OpacityEnd));
        assert!(matches!((start, end), (Some(a), Some(b)) if a < pos(&r, 300.0) && pos(&r, 31.0) < b));
        // without the opacity the same child escapes and wins with z-index 10
        let r = run(&html.replace("opacity:0.5;", ""), 400.0);
        assert!(pos(&r, 31.0) > pos(&r, 32.0));
        assert!(!r.fragments.iter().any(|f| matches!(f, Fragment::OpacityStart { .. })));
        // transform makes a context too
        let r = run(&html.replace("opacity:0.5;", "transform:translateX(0px);"), 400.0);
        assert!(pos(&r, 31.0) < pos(&r, 32.0));
        // a positioned z-index:auto box is not a context: its z-index:-1 child paints beneath it
        let html = "<body style='margin:0'><div style='position:relative;width:300px;height:50px;background:red'>\
            <div style='position:absolute;z-index:-1;width:33px;height:10px'></div></div>";
        let r = run(html, 400.0);
        assert!(pos(&r, 33.0) < pos(&r, 300.0));
        // …but with z-index:0 it is, and the child stays above its background
        let r = run(&html.replace("position:relative;", "position:relative;z-index:0;"), 400.0);
        assert!(pos(&r, 33.0) > pos(&r, 300.0));
    }

    #[test]
    fn absolute_box_joins_opacity_context_below_its_containing_block() {
        // the z-index:30 card's containing block is .stage, but it paints inside the opacity group
        let html = "<body style='margin:0'><div style='position:relative;height:200px'>\
            <div style='opacity:0.5'><div style='position:absolute;z-index:30;width:41px;height:20px'></div></div>\
            <div style='position:absolute;z-index:2;width:42px;height:20px'></div></div>";
        let r = run(html, 400.0);
        let pos = |w: f32| {
            r.fragments
                .iter()
                .position(|f| matches!(f, Fragment::Box { border_box, .. } if border_box.w == w))
                .unwrap_or_else(|| panic!("box {w}"))
        };
        let start = r.fragments.iter().position(|f| matches!(f, Fragment::OpacityStart { .. }));
        let end = r.fragments.iter().position(|f| matches!(f, Fragment::OpacityEnd));
        assert!(matches!((start, end), (Some(a), Some(b)) if a < pos(41.0) && pos(41.0) < b), "inside the group");
        assert!(pos(41.0) < pos(42.0), "z-index 30 is confined to the group (z 0) below z-index 2");
        assert!(!r.fragments.iter().any(|f| matches!(f, Fragment::ReparentStart { .. } | Fragment::ReparentEnd)));
    }

    #[test]
    fn absolute_shrink_to_fit_counts_its_own_text() {
        // the text inside an absolutely positioned box shares its style (position: absolute) but is
        // in flow inside it: the box must be as wide as the text, not just its padding
        let html = "<body style='margin:0'><div style='position:relative;height:150px;width:600px'>\
            <div style='position:absolute;left:50%;top:50%;padding:8px 12px'>centred text here</div></div>";
        let r = run(html, 700.0);
        let b = boxes(&r).into_iter().find(|b| b.x == 300.0).unwrap_or_else(|| panic!("abs box"));
        assert!(b.w > 100.0, "shrink-to-fit width {}", b.w);
        let t = texts(&r);
        assert!(!t.is_empty() && t.iter().all(|w| w.2 == t[0].2), "one line: {t:?}");
    }

    #[test]
    fn absolute_before_inline_block_uses_its_own_containing_block() {
        // python.org news list: an absolutely positioned <time> followed by an inline-block link.
        // The link is laid out in isolation; the <time> must not be captured by it.
        let html = "<body style='margin:0'><ul style='margin:0;padding:0;width:400px'>\
            <li style='position:relative;padding-left:112px;list-style:none'>\
            <time style='position:absolute;top:50%;left:0;width:51px;height:10px;display:block'></time> \
            <a style='display:inline-block;width:200px;height:60px'></a></li></ul>";
        let r = run(html, 600.0);
        let t = box_w(&r, 51.0);
        assert_eq!(t.x, 0.0, "left: 0 of the li");
        let li = box_w(&r, 400.0);
        assert!((t.y - (li.y + li.h / 2.0)).abs() < 0.5, "top: 50% of the li ({t:?} in {li:?})");
    }

    #[test]
    fn rotate_becomes_a_transform_group() {
        let html = "<body style='margin:0'><div style='margin-left:100px;width:200px;height:100px;\
            transform:translateX(10px) rotate(90deg)'><div style='width:50px;height:20px'></div></div>\
            <div style='width:201px;height:10px'></div>";
        let r = run(html, 800.0);
        let at = r.fragments.iter().position(|f| matches!(f, Fragment::TransformStart { .. }));
        let end = r.fragments.iter().position(|f| matches!(f, Fragment::TransformEnd));
        let (Some(at), Some(end)) = (at, end) else {
            panic!("no transform group: {:?}", r.fragments)
        };
        assert!(at < end);
        let Fragment::TransformStart { m, src } = r.fragments[at] else {
            unreachable!()
        };
        // geometry is left untransformed inside the group
        assert_eq!(
            box_w(&r, 200.0),
            Rect {
                x: 100.0,
                y: 0.0,
                w: 200.0,
                h: 100.0
            }
        );
        assert_eq!(
            src,
            Rect {
                x: 100.0,
                y: 0.0,
                w: 200.0,
                h: 100.0
            }
        );
        // the centre (200, 50) maps to itself plus the translation
        let p = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        assert!(near(p(200.0, 50.0), (210.0, 50.0)), "{m:?}");
        // the top-left corner swings to the top-right of the rotated box
        assert!(near(p(100.0, 0.0), (260.0, -50.0)), "{:?}", p(100.0, 0.0));
        // the child is inside the group; later content is unaffected
        let child = r
            .fragments
            .iter()
            .position(|f| matches!(f, Fragment::Box { border_box, .. } if border_box.w == 50.0));
        assert!(child.is_some_and(|c| c > at && c < end));
        assert_eq!(box_w(&r, 201.0).y, 100.0);
    }

    #[test]
    fn hn_story_rows_have_no_extra_vertical_space() {
        // HN story markup: a block div inside an inline <a> in the vote cell, a spacer row with `height`
        let html = "<html><head><style>td{font-size:10pt} .votearrow{width:10px;height:10px;border:0;margin:3px 2px 6px}</style></head><body style='margin:0'><table border=0 cellpadding=0 cellspacing=0><tr><td align=right valign=top><span>1.</span></td><td valign=top><center><a href=x><div class=votearrow></div></a></center></td><td><span><a>Title</a></span></td></tr><tr><td colspan=2></td><td style='font-size:7pt'>sub text that is long</td></tr><tr style='height:5px'></tr><tr><td>2.</td></tr></table>";
        let (d, r) = run_with(html, 800.0, &IntrinsicSizes::new());
        let rows: Vec<Rect> = r
            .fragments
            .iter()
            .filter_map(|f| match f {
                Fragment::Box { node, border_box, .. } if d.tag(*node) == Some("tr") => Some(*border_box),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 4);
        // vote cell: 3 + 10 + 6 px, no empty line boxes around the block-in-inline div
        assert!((rows[0].h - 19.0).abs() < 0.5, "story row {}", rows[0].h);
        // the subtext stays on one line: the table is as wide as its columns side by side
        let sub: Vec<_> = texts(&r).into_iter().filter(|t| t.0 == "sub" || t.0 == "long").collect();
        assert_eq!(sub.len(), 2);
        assert!((sub[0].2 - sub[1].2).abs() < 0.1, "subtext wrapped: {sub:?}");
        // the spacer row's own height is honoured
        assert!((rows[2].h - 5.0).abs() < 0.01, "spacer {}", rows[2].h);
        assert!(rows[2].y >= rows[1].y + rows[1].h - 0.01);
    }

    fn groups(r: &LayoutResult) -> Vec<([f32; 6], usize)> {
        // (matrix, nesting depth) of every transform group
        let mut depth = 0;
        let mut v = Vec::new();
        for f in &r.fragments {
            match f {
                Fragment::TransformStart { m, .. } => {
                    v.push((*m, depth));
                    depth += 1;
                }
                Fragment::TransformEnd => depth -= 1,
                _ => {}
            }
        }
        v
    }

    fn maps(m: [f32; 6], from: (f32, f32), to: (f32, f32)) -> bool {
        let p = (m[0] * from.0 + m[2] * from.1 + m[4], m[1] * from.0 + m[3] * from.1 + m[5]);
        (p.0 - to.0).abs() < 1e-3 && (p.1 - to.1).abs() < 1e-3
    }

    #[test]
    fn ancestor_transforms_compose_into_rotated_descendant() {
        // rotated inside rotated: one composed matrix, no nested group
        let html = "<body style='margin:0'><div style='width:200px;height:100px;transform:rotate(90deg)'>\
            <div style='width:40px;height:40px;transform:rotate(90deg)'></div><p style='margin:0'>after</p></div>";
        let g = groups(&run(html, 800.0));
        assert!(g.iter().all(|x| x.1 == 0), "nested group left: {g:?}");
        // the composed matrix is a 180° turn (cos = -1) keeping the inner centre where the outer puts it
        let inner = g.iter().map(|x| x.0).find(|m| m[0] < -0.5 && maps(*m, (20.0, 20.0), (130.0, -30.0)));
        let Some(inner) = inner else { panic!("no composed inner matrix: {g:?}") };
        // 180° in total: the inner box's corner (0,0) lands at (150,-10)
        assert!(maps(inner, (0.0, 0.0), (150.0, -10.0)), "{inner:?}");
        // the outer group is split around it (content before and after keeps paint order)
        assert!(
            g.iter()
                .filter(|x| maps(x.0, (100.0, 50.0), (100.0, 50.0)) && maps(x.0, (0.0, 0.0), (150.0, -50.0)))
                .count()
                >= 1
        );

        // rotated inside a non-uniformly scaled ancestor: S·T·R about the right origins
        let html = "<body style='margin:0'><div style='width:200px;height:100px;transform:scale(2,1)'>\
            <div style='width:40px;height:20px;transform:translateX(10px) rotate(90deg)'></div></div>";
        let g = groups(&run(html, 800.0));
        assert_eq!(g.len(), 1, "{g:?}");
        // scaled geometry: corner (-100,0) and centre (-60,10) of the child
        assert!(maps(g[0].0, (-100.0, 0.0), (-20.0, -10.0)), "{:?}", g[0].0);
        assert!(maps(g[0].0, (-60.0, 10.0), (-40.0, 10.0)), "{:?}", g[0].0);

        // a rotated child of a pinned sticky box turns about its pinned centre
        let html = "<body style='margin:0'><div style='height:1000px;width:300px'>\
            <div style='position:sticky;top:0;height:100px;width:300px'>\
            <div style='width:40px;height:40px;transform:rotate(90deg)'></div></div></div>";
        let vp = Viewport {
            width: 800.0,
            height: 400.0,
            scroll_y: 50.0,
        };
        let g = groups(&run_vp(html, vp));
        assert_eq!(g.len(), 1, "{g:?}");
        assert!(maps(g[0].0, (20.0, 70.0), (20.0, 70.0)), "{:?}", g[0].0);
        assert!(maps(g[0].0, (0.0, 50.0), (40.0, 50.0)), "{:?}", g[0].0);
    }

    #[test]
    fn center_element_centres_block_children() {
        // Hacker News: a quirks-mode page whose 85% main table sits in <center>
        let html = "<html><body style='margin:0'><center>\
            <table width=85% cellpadding=0 cellspacing=0><tr><td>hi</td></tr></table>\
            <div style='width:200px;height:10px;margin-left:10px'></div>\
            <p style='width:300px;height:10px;margin:0 auto 0 0'></p></center>\
            <div align=center><div style='width:100px;height:10px'></div></div>\
            <div style='text-align:center'><div style='width:101px;height:10px'></div></div></body></html>";
        let r = run(html, 1000.0);
        let t = box_w(&r, 850.0);
        assert!((t.x - 75.0).abs() < 0.5, "main table centred: {t:?}");
        // margins count: centred within the space they leave
        assert_eq!(box_w(&r, 200.0).x, 10.0 + (1000.0 - 10.0 - 200.0) / 2.0);
        // an explicit auto margin keeps its normal meaning
        assert_eq!(box_w(&r, 300.0).x, 0.0);
        assert_eq!(box_w(&r, 100.0).x, 450.0, "align=center centres block children");
        assert_eq!(box_w(&r, 101.0).x, 0.0, "plain text-align:center does not");
    }

    #[test]
    fn transform_translate_and_scale() {
        let html = "<body style='margin:0'><div style='margin-left:100px;width:200px;height:100px;\
            transform:translate(10px, 50%) scale(2)'><div style='width:50px;height:20px'></div></div>";
        let r = run(html, 800.0);
        // scale 2 about the centre (200, 50) then translate (10, 50): x 0..400 → +10, y -50..150 → +50
        assert_eq!(
            box_w(&r, 400.0),
            Rect {
                x: 10.0,
                y: 0.0,
                w: 400.0,
                h: 200.0
            }
        );
        assert_eq!(
            box_w(&r, 100.0),
            Rect {
                x: 10.0,
                y: 0.0,
                w: 100.0,
                h: 40.0
            }
        );
        // percentages refer to the element's own size; layout of later content is unchanged
        let html = "<body style='margin:0'><div style='width:200px;height:100px;transform:translate(-50%,-50%)'></div>\
            <div style='width:201px;height:10px'></div>";
        let r = run(html, 800.0);
        assert_eq!((box_w(&r, 200.0).x, box_w(&r, 200.0).y), (-100.0, -50.0));
        assert_eq!(box_w(&r, 201.0).y, 100.0);
    }
}
