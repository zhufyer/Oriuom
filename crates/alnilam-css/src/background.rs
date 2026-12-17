//! CSS backgrounds: `background-image` (`url()`, `linear-gradient()`, `radial-gradient()`,
//! `conic-gradient()` and their repeating / legacy prefixed forms), `background-repeat`,
//! `background-position`, `background-size`, and the image part of the `background` shorthand.
//! Every property takes a comma-separated list of layers (the first one is painted on top).

use crate::{parse_value, parse_values, split_top_level, Color, Unit, Value};

/// A length-percentage: `pct`% of a reference length plus `px`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LenPct {
    pub px: f32,
    pub pct: f32,
}

impl LenPct {
    pub const fn pct(p: f32) -> Self {
        LenPct { px: 0.0, pct: p }
    }
    pub const fn px(p: f32) -> Self {
        LenPct { px: p, pct: 0.0 }
    }
    pub fn resolve(&self, base: f32) -> f32 {
        self.px + self.pct * base / 100.0
    }
}

/// Direction of a linear gradient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientDir {
    /// CSS angle in radians: 0 points up, π/2 right (`to right`), π down (the default).
    Angle(f32),
    /// `to <corner>`: horizontal sign (−1 left, 1 right) and vertical sign (−1 top, 1 bottom).
    Corner(i8, i8),
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    pub dir: GradientDir,
    /// Color stops with optional positions along the gradient line.
    pub stops: Vec<(Color, Option<LenPct>)>,
    pub repeating: bool,
}

/// Shape of a radial gradient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialShape {
    Circle,
    Ellipse,
}

/// Size of a radial gradient's ending shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialSize {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
    /// Horizontal and vertical radius (equal for a circle).
    Explicit(LenPct, LenPct),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradient {
    pub shape: RadialShape,
    pub size: RadialSize,
    /// Centre: a point inside the gradient box (`pct`% of its size plus `px`).
    pub pos_x: LenPct,
    pub pos_y: LenPct,
    /// Color stops with optional positions along the gradient ray (percentages of the horizontal radius).
    pub stops: Vec<(Color, Option<LenPct>)>,
    pub repeating: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConicGradient {
    /// Start angle in radians (0 = up, clockwise).
    pub from: f32,
    pub pos_x: LenPct,
    pub pos_y: LenPct,
    /// Color stops with optional positions as percentages of a full turn.
    pub stops: Vec<(Color, Option<LenPct>)>,
    pub repeating: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BgImage {
    /// URL as written (the loader resolves it against the stylesheet or document).
    Url(String),
    Linear(LinearGradient),
    Radial(RadialGradient),
    Conic(ConicGradient),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BgSize {
    Auto,
    Cover,
    Contain,
    /// Width and height; `None` = `auto`.
    Explicit(Option<LenPct>, Option<LenPct>),
}

/// One background layer of an element (besides `background-color`).
#[derive(Debug, Clone, PartialEq)]
pub struct BgLayer {
    pub image: Option<BgImage>,
    pub repeat_x: bool,
    pub repeat_y: bool,
    /// Offset of the image inside the positioning area: `pct`% of (area − image) plus `px`.
    pub pos_x: LenPct,
    pub pos_y: LenPct,
    pub size: BgSize,
}

impl Default for BgLayer {
    fn default() -> Self {
        BgLayer {
            image: None,
            repeat_x: true,
            repeat_y: true,
            pos_x: LenPct::default(),
            pos_y: LenPct::default(),
            size: BgSize::Auto,
        }
    }
}

/// The computed background layers of an element: one list per longhand, as cascaded. The number of
/// layers is the length of the `background-image` list; shorter lists repeat (CSS Backgrounds 3 §2.2).
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    pub images: Vec<Option<BgImage>>,
    pub repeat: Vec<(bool, bool)>,
    pub pos_x: Vec<LenPct>,
    pub pos_y: Vec<LenPct>,
    pub size: Vec<BgSize>,
}

impl Default for Background {
    fn default() -> Self {
        Background {
            images: Vec::new(),
            repeat: vec![(true, true)],
            pos_x: vec![LenPct::default()],
            pos_y: vec![LenPct::default()],
            size: vec![BgSize::Auto],
        }
    }
}

impl Background {
    /// A single layer.
    pub fn single(l: BgLayer) -> Self {
        Background {
            images: vec![l.image],
            repeat: vec![(l.repeat_x, l.repeat_y)],
            pos_x: vec![l.pos_x],
            pos_y: vec![l.pos_y],
            size: vec![l.size],
        }
    }
    /// Layer `i` (0 = top), with the shorter longhand lists repeated.
    pub fn layer(&self, i: usize) -> BgLayer {
        fn at<T: Copy>(v: &[T], i: usize, d: T) -> T {
            if v.is_empty() {
                d
            } else {
                v[i % v.len()]
            }
        }
        let (repeat_x, repeat_y) = at(&self.repeat, i, (true, true));
        BgLayer {
            image: self.images.get(i).cloned().flatten(),
            repeat_x,
            repeat_y,
            pos_x: at(&self.pos_x, i, LenPct::default()),
            pos_y: at(&self.pos_y, i, LenPct::default()),
            size: at(&self.size, i, BgSize::Auto),
        }
    }
    /// All layers with an image, top first.
    pub fn layers(&self) -> Vec<BgLayer> {
        (0..self.images.len()).map(|i| self.layer(i)).filter(|l| l.image.is_some()).collect()
    }
    /// Does any layer have an image?
    pub fn has_image(&self) -> bool {
        self.images.iter().any(Option::is_some)
    }
}

/// The layer separator token that comma-separated background lists carry between layers.
pub fn layer_separator() -> Value {
    Value::Keyword(",".into())
}

/// Parse a comma-separated list value, keeping a [`layer_separator`] token between layers.
pub fn parse_layered_values(v: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, part) in split_top_level(v, b',').into_iter().enumerate() {
        if i > 0 {
            out.push(layer_separator());
        }
        out.extend(parse_values(part));
    }
    out
}

/// Split a layered value into its layers.
pub fn split_layers(values: &[Value]) -> Vec<&[Value]> {
    values.split(|v| matches!(v, Value::Keyword(k) if k == ",")).collect()
}

/// The URL inside `url(…)` (quotes removed), if `func` is one.
pub fn css_url(func: &str) -> Option<&str> {
    let t = func.trim();
    let head = t.get(..4)?;
    if !head.eq_ignore_ascii_case("url(") || !t.ends_with(')') {
        return None;
    }
    let inner = t[4..t.len() - 1].trim();
    let inner = inner.strip_prefix(['"', '\'']).unwrap_or(inner);
    let inner = inner.strip_suffix(['"', '\'']).unwrap_or(inner);
    Some(inner.trim())
}

/// Is this value an image function the engine can paint?
pub fn is_supported_image(v: &Value) -> bool {
    matches!(v, Value::Func(f) if css_url(f).is_some() || gradient_kind(f).is_some())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum GradKind {
    Linear,
    Radial,
    Conic,
}

/// `(kind, webkit legacy syntax, repeating, inner text)` of a gradient function.
fn gradient_kind(f: &str) -> Option<(GradKind, bool, bool, &str)> {
    let open = f.find('(')?;
    if !f.ends_with(')') {
        return None;
    }
    let name = f[..open].trim().to_ascii_lowercase();
    let inner = &f[open + 1..f.len() - 1];
    let (legacy, rest) = match ["-webkit-", "-moz-", "-o-"].iter().find(|p| name.starts_with(**p)) {
        Some(p) => (true, &name[p.len()..]),
        None => (false, name.as_str()),
    };
    let (repeating, rest) = match rest.strip_prefix("repeating-") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let kind = match rest {
        "linear-gradient" => GradKind::Linear,
        "radial-gradient" => GradKind::Radial,
        "conic-gradient" if !legacy => GradKind::Conic,
        _ => return None,
    };
    Some((kind, legacy, repeating, inner))
}

fn parse_angle(a: &str) -> Option<f32> {
    let a = a.trim().to_ascii_lowercase();
    let (num, k) = if let Some(n) = a.strip_suffix("deg") {
        (n, std::f32::consts::PI / 180.0)
    } else if let Some(n) = a.strip_suffix("grad") {
        (n, std::f32::consts::PI / 200.0)
    } else if let Some(n) = a.strip_suffix("rad") {
        (n, 1.0)
    } else {
        (a.strip_suffix("turn")?, std::f32::consts::TAU)
    };
    num.parse::<f32>().ok().map(|v| v * k)
}

/// Direction from side/corner keywords (`to` syntax).
fn keyword_dir(words: &[&str]) -> Option<GradientDir> {
    let (mut sx, mut sy) = (0i8, 0i8);
    for w in words {
        match *w {
            "left" => sx = -1,
            "right" => sx = 1,
            "top" => sy = -1,
            "bottom" => sy = 1,
            _ => return None,
        }
    }
    use std::f32::consts::PI;
    Some(match (sx, sy) {
        (0, -1) => GradientDir::Angle(0.0),
        (1, 0) => GradientDir::Angle(PI / 2.0),
        (0, 1) => GradientDir::Angle(PI),
        (-1, 0) => GradientDir::Angle(PI * 1.5),
        (0, 0) => return None,
        (x, y) => GradientDir::Corner(x, y),
    })
}

/// Parse one `background-image` layer (`url()`, a gradient function or its prefixed/repeating forms).
pub fn parse_bg_image(v: &Value, px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<BgImage> {
    let Value::Func(f) = v else { return None };
    if let Some(u) = css_url(f) {
        return (!u.is_empty()).then(|| BgImage::Url(u.to_owned()));
    }
    let (kind, legacy, repeating, inner) = gradient_kind(f)?;
    let parts = split_top_level(inner, b',');
    match kind {
        GradKind::Linear => parse_linear(&parts, legacy, repeating, px_of),
        GradKind::Radial => parse_radial(&parts, legacy, repeating, px_of),
        GradKind::Conic => parse_conic(&parts, repeating, px_of),
    }
}

fn parse_linear(parts: &[&str], legacy: bool, repeating: bool, px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<BgImage> {
    let mut dir = GradientDir::Angle(std::f32::consts::PI);
    let mut first = 0;
    if let Some(p0) = parts.first() {
        let p = p0.trim().to_ascii_lowercase();
        let words: Vec<&str> = p.split_ascii_whitespace().collect();
        if words.first() == Some(&"to") {
            dir = keyword_dir(&words[1..])?;
            first = 1;
        } else if let Some(a) = parse_angle(&p) {
            // the legacy prefixed syntax measures angles counter-clockwise from "to right"
            dir = GradientDir::Angle(if legacy { std::f32::consts::FRAC_PI_2 - a } else { a });
            first = 1;
        } else if legacy && !words.is_empty() && words.iter().all(|w| matches!(*w, "left" | "right" | "top" | "bottom" | "center")) {
            // legacy: the keywords name the starting side, so the line points away from it
            let flipped: Vec<&str> = words
                .iter()
                .filter(|w| **w != "center")
                .map(|w| match *w {
                    "left" => "right",
                    "right" => "left",
                    "top" => "bottom",
                    _ => "top",
                })
                .collect();
            dir = keyword_dir(&flipped)?;
            first = 1;
        }
    }
    let stops = parse_stops(&parts[first..], px_of, false)?;
    Some(BgImage::Linear(LinearGradient { dir, stops, repeating }))
}

/// Does this gradient argument contain a color (i.e. is it a color stop)?
fn is_stop(part: &str) -> bool {
    parse_values(part).iter().any(|v| matches!(v, Value::Color(_)))
}

fn extent_keyword(w: &str) -> Option<RadialSize> {
    Some(match w {
        "closest-side" | "contain" => RadialSize::ClosestSide,
        "farthest-side" => RadialSize::FarthestSide,
        "closest-corner" => RadialSize::ClosestCorner,
        "farthest-corner" | "cover" => RadialSize::FarthestCorner,
        _ => return None,
    })
}

/// `[<shape> || <size>]` of a radial gradient (also the legacy second argument).
fn parse_radial_shape(vals: &[Value], px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<(Option<RadialShape>, Option<RadialSize>)> {
    let (mut shape, mut size) = (None, None);
    let mut lens = Vec::new();
    for v in vals {
        match v {
            Value::Keyword(k) => {
                let k = k.to_ascii_lowercase();
                match k.as_str() {
                    "circle" => shape = Some(RadialShape::Circle),
                    "ellipse" => shape = Some(RadialShape::Ellipse),
                    _ => size = Some(extent_keyword(&k)?),
                }
            }
            Value::Length(n, Unit::Percent) => lens.push(LenPct::pct(*n)),
            other => lens.push(LenPct::px(px_of(other)?.max(0.0))),
        }
    }
    match lens.as_slice() {
        [] => {}
        [r] => {
            if r.pct != 0.0 || shape == Some(RadialShape::Ellipse) {
                return None; // a circle radius is a length
            }
            shape.get_or_insert(RadialShape::Circle);
            size = Some(RadialSize::Explicit(*r, *r));
        }
        [rx, ry] => {
            if shape == Some(RadialShape::Circle) {
                return None;
            }
            shape.get_or_insert(RadialShape::Ellipse);
            size = Some(RadialSize::Explicit(*rx, *ry));
        }
        _ => return None,
    }
    Some((shape, size))
}

/// A gradient centre: `<position>` values as a point in the gradient box.
fn parse_center(vals: &[Value], px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<(LenPct, LenPct)> {
    parse_bg_position(vals, px_of)
}

fn parse_radial(parts: &[&str], legacy: bool, repeating: bool, px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<BgImage> {
    let center = LenPct::pct(50.0);
    let (mut shape, mut size, mut pos) = (None, None, (center, center));
    let mut first = 0;
    if legacy {
        // -webkit-radial-gradient([<position>,] [<shape> || <size>,] <stops>)
        if let Some(p0) = parts.first().filter(|p| !is_stop(p)) {
            let vals = parse_values(p0);
            if let Some(p) = parse_center(&vals, px_of) {
                pos = p;
                first = 1;
            }
        }
        if let Some(p1) = parts.get(first).filter(|p| !is_stop(p)) {
            let (sh, sz) = parse_radial_shape(&parse_values(p1), px_of)?;
            shape = sh;
            size = sz;
            first += 1;
        }
    } else if let Some(p0) = parts.first().filter(|p| !is_stop(p)) {
        let vals = parse_values(p0);
        let at = vals.iter().position(|v| matches!(v, Value::Keyword(k) if k.eq_ignore_ascii_case("at")));
        let (sv, pv) = match at {
            Some(i) => (&vals[..i], Some(&vals[i + 1..])),
            None => (&vals[..], None),
        };
        let (sh, sz) = parse_radial_shape(sv, px_of)?;
        shape = sh;
        size = sz;
        if let Some(pv) = pv {
            pos = parse_center(pv, px_of)?;
        }
        first = 1;
    }
    let stops = parse_stops(&parts[first..], px_of, false)?;
    let shape = shape.unwrap_or(match size {
        Some(RadialSize::Explicit(a, b)) if a == b && a.pct == 0.0 && !legacy => RadialShape::Circle,
        _ => RadialShape::Ellipse,
    });
    Some(BgImage::Radial(RadialGradient {
        shape,
        size: size.unwrap_or(RadialSize::FarthestCorner),
        pos_x: pos.0,
        pos_y: pos.1,
        stops,
        repeating,
    }))
}

/// Top-level whitespace-separated tokens (functions stay whole).
fn raw_tokens(s: &str) -> Vec<&str> {
    split_top_level(s.trim(), b' ').into_iter().map(str::trim).filter(|t| !t.is_empty()).collect()
}

fn parse_conic(parts: &[&str], repeating: bool, px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<BgImage> {
    let center = LenPct::pct(50.0);
    let (mut from, mut pos, mut first) = (0.0, (center, center), 0);
    if let Some(p0) = parts.first().filter(|p| !is_stop(p)) {
        let toks = raw_tokens(p0);
        let mut i = 0;
        while i < toks.len() {
            if toks[i].eq_ignore_ascii_case("from") {
                let a = toks.get(i + 1)?;
                from = if *a == "0" { 0.0 } else { parse_angle(a)? };
                i += 2;
            } else if toks[i].eq_ignore_ascii_case("at") {
                let end = toks[i + 1..]
                    .iter()
                    .position(|t| t.eq_ignore_ascii_case("from"))
                    .map_or(toks.len(), |e| i + 1 + e);
                pos = parse_center(&parse_values(&toks[i + 1..end].join(" ")), px_of)?;
                i = end;
            } else {
                return None;
            }
        }
        first = 1;
    }
    let stops = parse_stops(&parts[first..], px_of, true)?;
    Some(BgImage::Conic(ConicGradient {
        from,
        pos_x: pos.0,
        pos_y: pos.1,
        stops,
        repeating,
    }))
}

/// Color stops (each with up to two positions). `angles`: positions are angles or percentages
/// (stored as percentages of a turn) instead of lengths.
fn parse_stops(parts: &[&str], px_of: &dyn Fn(&Value) -> Option<f32>, angles: bool) -> Option<Vec<(Color, Option<LenPct>)>> {
    let mut stops = Vec::new();
    for part in parts {
        let mut color = None;
        let mut positions = Vec::new();
        if angles {
            // angle units are not kept by `parse_values`: read the raw tokens
            for t in raw_tokens(part) {
                if let Some(a) = parse_angle(t) {
                    positions.push(LenPct::pct(a / std::f32::consts::TAU * 100.0));
                    continue;
                }
                match parse_value(t) {
                    Some(Value::Color(c)) => color = Some(c),
                    Some(Value::Length(n, Unit::Percent)) => positions.push(LenPct::pct(n)),
                    Some(Value::Number(0.0)) => positions.push(LenPct::pct(0.0)),
                    _ => {}
                }
            }
        } else {
            for v in &parse_values(part) {
                match v {
                    Value::Color(c) => color = Some(*c),
                    Value::Length(n, Unit::Percent) => positions.push(LenPct::pct(*n)),
                    other => {
                        if let Some(px) = px_of(other) {
                            positions.push(LenPct::px(px));
                        }
                    }
                }
            }
        }
        let Some(c) = color else { continue };
        if positions.is_empty() {
            stops.push((c, None));
        }
        for p in positions.into_iter().take(2) {
            stops.push((c, Some(p)));
        }
    }
    match stops.len() {
        0 => return None,
        1 => {
            let s = stops[0];
            stops.push(s);
        }
        _ => {}
    }
    Some(stops)
}

/// `background-repeat`: `(repeat_x, repeat_y)`.
pub fn parse_bg_repeat(values: &[Value]) -> Option<(bool, bool)> {
    let kw = |v: &Value| if let Value::Keyword(k) = v { Some(k.to_ascii_lowercase()) } else { None };
    let one = |k: &str| match k {
        "repeat" | "space" | "round" => Some(true),
        "no-repeat" => Some(false),
        _ => None,
    };
    let a = kw(values.first()?)?;
    match a.as_str() {
        "repeat-x" => return Some((true, false)),
        "repeat-y" => return Some((false, true)),
        _ => {}
    }
    let x = one(&a)?;
    let y = match values.get(1).and_then(kw) {
        Some(b) => one(&b).unwrap_or(x),
        None => x,
    };
    Some((x, y))
}

enum PosTok {
    Kw(String),
    Len(LenPct),
}

fn pos_tok(v: &Value, px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<PosTok> {
    match v {
        Value::Keyword(k) => {
            let k = k.to_ascii_lowercase();
            matches!(k.as_str(), "left" | "right" | "top" | "bottom" | "center").then_some(PosTok::Kw(k))
        }
        Value::Length(n, Unit::Percent) => Some(PosTok::Len(LenPct::pct(*n))),
        other => px_of(other).map(|p| PosTok::Len(LenPct::px(p))),
    }
}

/// Is `v` a token that can be part of a `background-position`?
pub fn is_position_token(v: &Value) -> bool {
    match v {
        Value::Keyword(k) => matches!(k.to_ascii_lowercase().as_str(), "left" | "right" | "top" | "bottom" | "center"),
        Value::Length(..) | Value::Calc(_) => true,
        Value::Number(n) => *n == 0.0,
        _ => false,
    }
}

/// `background-position` (1–4 values): `(x, y)`.
pub fn parse_bg_position(values: &[Value], px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<(LenPct, LenPct)> {
    let toks: Vec<PosTok> = values.iter().map(|v| pos_tok(v, px_of)).collect::<Option<_>>()?;
    let kw_x = |k: &str| match k {
        "left" => Some(LenPct::pct(0.0)),
        "center" => Some(LenPct::pct(50.0)),
        "right" => Some(LenPct::pct(100.0)),
        _ => None,
    };
    let kw_y = |k: &str| match k {
        "top" => Some(LenPct::pct(0.0)),
        "center" => Some(LenPct::pct(50.0)),
        "bottom" => Some(LenPct::pct(100.0)),
        _ => None,
    };
    let center = LenPct::pct(50.0);
    match toks.as_slice() {
        [] => None,
        [PosTok::Len(l)] => Some((*l, center)),
        [PosTok::Kw(k)] => match k.as_str() {
            "top" | "bottom" => Some((center, kw_y(k)?)),
            _ => Some((kw_x(k)?, center)),
        },
        [a, b] => {
            let swap = matches!(a, PosTok::Kw(k) if k == "top" || k == "bottom") || matches!(b, PosTok::Kw(k) if k == "left" || k == "right");
            let (xa, ya) = if swap { (b, a) } else { (a, b) };
            let x = match xa {
                PosTok::Len(l) => *l,
                PosTok::Kw(k) => kw_x(k)?,
            };
            let y = match ya {
                PosTok::Len(l) => *l,
                PosTok::Kw(k) => kw_y(k)?,
            };
            Some((x, y))
        }
        _ => {
            // 3–4 values: keywords, each optionally followed by an offset from that edge
            let (mut x, mut y) = (center, center);
            let mut i = 0;
            while i < toks.len() {
                let PosTok::Kw(k) = &toks[i] else { return None };
                let off = match toks.get(i + 1) {
                    Some(PosTok::Len(l)) => {
                        i += 1;
                        *l
                    }
                    _ => LenPct::default(),
                };
                i += 1;
                let from_far = |l: LenPct| LenPct { px: -l.px, pct: 100.0 - l.pct };
                match k.as_str() {
                    "left" => x = off,
                    "right" => x = from_far(off),
                    "top" => y = off,
                    "bottom" => y = from_far(off),
                    _ => {}
                }
            }
            Some((x, y))
        }
    }
}

/// `background-size`.
pub fn parse_bg_size(values: &[Value], px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<BgSize> {
    let one = |v: &Value| -> Option<Option<LenPct>> {
        match v {
            Value::Keyword(k) if k.eq_ignore_ascii_case("auto") => Some(None),
            Value::Length(n, Unit::Percent) => Some(Some(LenPct::pct(*n))),
            other => px_of(other).map(|p| Some(LenPct::px(p.max(0.0)))),
        }
    };
    match values.first()? {
        Value::Keyword(k) if k.eq_ignore_ascii_case("cover") => return Some(BgSize::Cover),
        Value::Keyword(k) if k.eq_ignore_ascii_case("contain") => return Some(BgSize::Contain),
        _ => {}
    }
    let w = one(&values[0])?;
    let h = match values.get(1) {
        Some(v) => one(v)?,
        None => None,
    };
    Some(if w.is_none() && h.is_none() { BgSize::Auto } else { BgSize::Explicit(w, h) })
}

/// Expand the image part of the `background` shorthand into longhands (`name`, values), one entry
/// per comma-separated layer (separated by [`layer_separator`]).
/// Returns `None` when the shorthand names an image function the engine cannot paint
/// (e.g. `image-set()`), in which case the longhands are left alone.
pub fn expand_background_shorthand(value: &[Value]) -> Option<Vec<(&'static str, Vec<Value>)>> {
    if value.iter().any(|v| matches!(v, Value::Func(_)) && !is_supported_image(v)) {
        return None;
    }
    let (mut images, mut repeats, mut positions, mut sizes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, layer) in split_layers(value).into_iter().enumerate() {
        if i > 0 {
            for l in [&mut images, &mut repeats, &mut positions, &mut sizes] {
                l.push(layer_separator());
            }
        }
        let mut image = None;
        let mut repeat = Vec::new();
        let mut position = Vec::new();
        let mut size = Vec::new();
        let mut after_slash = false;
        for v in layer {
            match v {
                Value::Func(_) if image.is_none() => image = Some(v.clone()),
                Value::Keyword(k) if k == "/" => after_slash = true,
                Value::Keyword(k) if matches!(k.as_str(), "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "space" | "round") => {
                    after_slash = false;
                    repeat.push(v.clone());
                }
                Value::Keyword(k) if after_slash && matches!(k.as_str(), "auto" | "cover" | "contain") => size.push(v.clone()),
                _ if after_slash && matches!(v, Value::Length(..) | Value::Calc(_) | Value::Number(_)) => size.push(v.clone()),
                _ if is_position_token(v) => position.push(v.clone()),
                _ => after_slash = false,
            }
        }
        images.push(image.unwrap_or_else(|| Value::Keyword("none".into())));
        if repeat.is_empty() {
            repeat.push(Value::Keyword("repeat".into()));
        }
        if position.is_empty() {
            position = vec![Value::Length(0.0, Unit::Percent), Value::Length(0.0, Unit::Percent)];
        }
        if size.is_empty() {
            size.push(Value::Keyword("auto".into()));
        }
        repeats.extend(repeat);
        positions.extend(position);
        sizes.extend(size);
    }
    Some(vec![
        ("background-image", images),
        ("background-repeat", repeats),
        ("background-position", positions),
        ("background-size", sizes),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(v: &Value) -> Option<f32> {
        match v {
            Value::Length(n, Unit::Px) => Some(*n),
            Value::Length(n, Unit::Em) => Some(n * 16.0),
            Value::Number(n) if *n == 0.0 => Some(0.0),
            _ => None,
        }
    }

    #[test]
    fn background_values() {
        assert_eq!(css_url("url( \"a b.png\" )"), Some("a b.png"));
        assert_eq!(parse_bg_repeat(&parse_values("repeat-y")), Some((false, true)));
        assert_eq!(parse_bg_repeat(&parse_values("repeat no-repeat")), Some((true, false)));
        let p = |s: &str| parse_bg_position(&parse_values(s), &px);
        assert_eq!(p("center"), Some((LenPct::pct(50.0), LenPct::pct(50.0))));
        assert_eq!(p("top right"), Some((LenPct::pct(100.0), LenPct::pct(0.0))));
        assert_eq!(p("10px 25%"), Some((LenPct::px(10.0), LenPct::pct(25.0))));
        assert_eq!(
            p("right 10px bottom 1em"),
            Some((LenPct { px: -10.0, pct: 100.0 }, LenPct { px: -16.0, pct: 100.0 }))
        );
        let sz = |s: &str| parse_bg_size(&parse_values(s), &px);
        assert_eq!(sz("cover"), Some(BgSize::Cover));
        assert_eq!(sz("50% auto"), Some(BgSize::Explicit(Some(LenPct::pct(50.0)), None)));
        assert_eq!(sz("auto"), Some(BgSize::Auto));
        let g = parse_bg_image(&Value::Func("linear-gradient(to top right, red, rgba(0,0,255,.5) 30%, #0f0 40px)".into()), &px);
        let Some(BgImage::Linear(g)) = g else { panic!("gradient") };
        assert_eq!(g.dir, GradientDir::Corner(1, -1));
        assert_eq!(g.stops.len(), 3);
        assert_eq!(g.stops[1].1, Some(LenPct::pct(30.0)));
        assert_eq!(g.stops[2].1, Some(LenPct::px(40.0)));
        let Some(BgImage::Linear(w)) = parse_bg_image(&Value::Func("-webkit-linear-gradient(top, #fff, #000)".into()), &px) else {
            panic!("legacy")
        };
        assert_eq!(w.dir, GradientDir::Angle(std::f32::consts::PI), "legacy `top` = from top = to bottom");
        let sh = expand_background_shorthand(&parse_values("#fff url(x.png) no-repeat right 4px top / 20px auto, url(y.png)")).unwrap_or_default();
        let get = |n: &str| sh.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()).unwrap_or_default();
        assert_eq!(get("background-image"), vec![Value::Func("url(x.png)".into())]);
        assert_eq!(get("background-repeat"), vec![Value::Keyword("no-repeat".into())]);
        assert_eq!(get("background-size"), parse_values("20px auto"));
        assert_eq!(get("background-position"), parse_values("right 4px top"));
        assert!(expand_background_shorthand(&parse_values("image-set(url(a.png) 1x)")).is_none());
    }

    #[test]
    fn background_layer_lists() {
        let v = parse_layered_values("url(a.png) no-repeat, linear-gradient(red, rgba(0, 0, 255, .5)) 10px 20px / 50%, #eee");
        let layers = split_layers(&v);
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[1][0], Value::Func("linear-gradient(red, rgba(0, 0, 255, .5))".into()));
        let sh = expand_background_shorthand(&v).unwrap_or_default();
        let get = |n: &str| sh.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()).unwrap_or_default();
        let images = get("background-image");
        let img_layers = split_layers(&images);
        assert_eq!(img_layers.len(), 3);
        assert_eq!(img_layers[2], &[Value::Keyword("none".into())][..]);
        assert_eq!(split_layers(&get("background-repeat"))[0], &parse_values("no-repeat")[..]);
        assert_eq!(split_layers(&get("background-size"))[1], &parse_values("50%")[..]);
        assert_eq!(split_layers(&get("background-position"))[1], &parse_values("10px 20px")[..]);
        // shorter lists repeat to the number of images
        let bg = Background {
            images: vec![Some(BgImage::Url("a".into())), None, Some(BgImage::Url("c".into()))],
            repeat: vec![(false, false), (true, false)],
            ..Background::default()
        };
        assert_eq!(bg.layers().len(), 2, "`none` layers are skipped");
        assert_eq!((bg.layer(2).repeat_x, bg.layer(2).repeat_y), (false, false));
        assert_eq!((bg.layer(1).repeat_x, bg.layer(1).repeat_y), (true, false));
        assert_eq!(bg.layer(2).size, BgSize::Auto);
    }

    #[test]
    fn radial_and_conic_gradients() {
        let parse = |s: &str| parse_bg_image(&Value::Func(s.into()), &px);
        let Some(BgImage::Radial(g)) = parse("radial-gradient(red, blue)") else {
            panic!("radial")
        };
        assert_eq!((g.shape, g.size), (RadialShape::Ellipse, RadialSize::FarthestCorner));
        assert_eq!((g.pos_x, g.pos_y), (LenPct::pct(50.0), LenPct::pct(50.0)));
        let Some(BgImage::Radial(g)) = parse("radial-gradient(circle closest-side at right 10px top, red 10px, blue 50%)") else {
            panic!("circle")
        };
        assert_eq!((g.shape, g.size), (RadialShape::Circle, RadialSize::ClosestSide));
        assert_eq!((g.pos_x, g.pos_y), (LenPct { px: -10.0, pct: 100.0 }, LenPct::pct(0.0)));
        assert_eq!(g.stops[0].1, Some(LenPct::px(10.0)));
        let Some(BgImage::Radial(g)) = parse("repeating-radial-gradient(20px at 0 0, red, blue 10px)") else {
            panic!("length")
        };
        assert!(g.repeating);
        assert_eq!(
            (g.shape, g.size),
            (RadialShape::Circle, RadialSize::Explicit(LenPct::px(20.0), LenPct::px(20.0)))
        );
        let Some(BgImage::Radial(g)) = parse("radial-gradient(40% 2em, red, blue)") else {
            panic!("ellipse")
        };
        assert_eq!(
            (g.shape, g.size),
            (RadialShape::Ellipse, RadialSize::Explicit(LenPct::pct(40.0), LenPct::px(32.0)))
        );
        assert!(parse("radial-gradient(circle 10%, red, blue)").is_none(), "a circle radius is not a percentage");
        let Some(BgImage::Radial(g)) = parse("-webkit-radial-gradient(30% 40%, circle cover, #fff, #000)") else {
            panic!("legacy")
        };
        assert_eq!(
            (g.shape, g.size, g.pos_x, g.pos_y),
            (RadialShape::Circle, RadialSize::FarthestCorner, LenPct::pct(30.0), LenPct::pct(40.0))
        );
        let Some(BgImage::Conic(c)) = parse("conic-gradient(from 90deg at 25% 75%, red, blue 0.5turn, lime)") else {
            panic!("conic")
        };
        assert!((c.from - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert_eq!((c.pos_x, c.pos_y), (LenPct::pct(25.0), LenPct::pct(75.0)));
        assert_eq!(c.stops[1].1, Some(LenPct::pct(50.0)));
        assert!(is_supported_image(&Value::Func("repeating-conic-gradient(red 0 25%, blue 0 50%)".into())));
    }
}
