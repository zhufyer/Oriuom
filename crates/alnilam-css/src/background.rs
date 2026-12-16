//! CSS backgrounds: `background-image` (`url()` and `linear-gradient()`), `background-repeat`,
//! `background-position`, `background-size`, and the image part of the `background` shorthand.
//! One layer is supported; later comma-separated layers are ignored.

use crate::{parse_values, split_top_level, Color, Unit, Value};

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

#[derive(Debug, Clone, PartialEq)]
pub enum BgImage {
    /// URL as written (the loader resolves it against the stylesheet or document).
    Url(String),
    Linear(LinearGradient),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BgSize {
    Auto,
    Cover,
    Contain,
    /// Width and height; `None` = `auto`.
    Explicit(Option<LenPct>, Option<LenPct>),
}

/// The computed background layer of an element (besides `background-color`).
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    pub image: Option<BgImage>,
    pub repeat_x: bool,
    pub repeat_y: bool,
    /// Offset of the image inside the positioning area: `pct`% of (area − image) plus `px`.
    pub pos_x: LenPct,
    pub pos_y: LenPct,
    pub size: BgSize,
}

impl Default for Background {
    fn default() -> Self {
        Background {
            image: None,
            repeat_x: true,
            repeat_y: true,
            pos_x: LenPct::default(),
            pos_y: LenPct::default(),
            size: BgSize::Auto,
        }
    }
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

/// `(webkit legacy syntax, repeating, inner text)` of a linear gradient function.
fn gradient_kind(f: &str) -> Option<(bool, bool, &str)> {
    let open = f.find('(')?;
    if !f.ends_with(')') {
        return None;
    }
    let name = f[..open].trim().to_ascii_lowercase();
    let inner = &f[open + 1..f.len() - 1];
    match name.as_str() {
        "linear-gradient" => Some((false, false, inner)),
        "repeating-linear-gradient" => Some((false, true, inner)),
        "-webkit-linear-gradient" | "-moz-linear-gradient" | "-o-linear-gradient" => Some((true, false, inner)),
        "-webkit-repeating-linear-gradient" => Some((true, true, inner)),
        _ => None,
    }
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

/// Parse a `background-image` value (`url()`, `linear-gradient()` and prefixed/repeating forms).
pub fn parse_bg_image(v: &Value, px_of: &dyn Fn(&Value) -> Option<f32>) -> Option<BgImage> {
    let Value::Func(f) = v else { return None };
    if let Some(u) = css_url(f) {
        return (!u.is_empty()).then(|| BgImage::Url(u.to_owned()));
    }
    let (legacy, repeating, inner) = gradient_kind(f)?;
    let parts = split_top_level(inner, b',');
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
    let mut stops = Vec::new();
    for part in &parts[first..] {
        let vals = parse_values(part);
        let mut color = None;
        let mut positions = Vec::new();
        for v in &vals {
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
    Some(BgImage::Linear(LinearGradient { dir, stops, repeating }))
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

/// Expand the image part of the `background` shorthand into longhands (`name`, values).
/// Returns `None` when the shorthand names an image function the engine cannot paint
/// (e.g. `radial-gradient()`), in which case the longhands are left alone.
pub fn expand_background_shorthand(value: &[Value]) -> Option<Vec<(&'static str, Vec<Value>)>> {
    // only the first layer: stop at a second image
    let mut layer: &[Value] = value;
    let mut images = value.iter().enumerate().filter(|(_, v)| matches!(v, Value::Func(_)));
    let first_img = images.next();
    if let Some((_, img)) = first_img {
        if !is_supported_image(img) {
            return None;
        }
    }
    if let Some((j, _)) = images.next() {
        layer = &value[..j];
    }
    let mut image = vec![Value::Keyword("none".into())];
    let mut repeat = Vec::new();
    let mut position = Vec::new();
    let mut size = Vec::new();
    let mut after_slash = false;
    for v in layer {
        match v {
            Value::Func(_) if is_supported_image(v) => image = vec![v.clone()],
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
    if repeat.is_empty() {
        repeat.push(Value::Keyword("repeat".into()));
    }
    if position.is_empty() {
        position = vec![Value::Length(0.0, Unit::Percent), Value::Length(0.0, Unit::Percent)];
    }
    if size.is_empty() {
        size.push(Value::Keyword("auto".into()));
    }
    Some(vec![
        ("background-image", image),
        ("background-repeat", repeat),
        ("background-position", position),
        ("background-size", size),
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
        assert!(expand_background_shorthand(&parse_values("radial-gradient(red, blue)")).is_none());
    }
}
