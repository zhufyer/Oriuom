//! Alnilam CSS — stylesheet parser, selectors, specificity and values.
//!
//! Robust against real-world (minified) stylesheets: comments and strings are respected,
//! declarations split only on top-level `;`, unknown at-rules and invalid selectors are skipped.
//!
//! * selectors: type / `*` / `.class` / `#id` / attribute, combinators ` `, `>`, `+`, `~`,
//!   structural pseudo-classes, `:not()` / `:is()` / `:where()` with compound arguments
//! * at-rules: `@media`, `@supports` (evaluated against what the engine implements), `@layer` (flattened),
//!   `@import` (collected for the loader); everything else is skipped
//! * values: lengths (px, em, rem, %, vw, vh, ex, ch, pt, pc, cm, mm, in, Q), numbers, colors (hex, named,
//!   `rgb[a]()`, `hsl[a]()`), `calc()` with linear length terms, custom properties and `var()` (resolved at
//!   cascade time; see [`Declaration::raw`])
#![forbid(unsafe_code)]

mod background;
pub use background::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b, a: 255 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    Px,
    Em,
    Rem,
    Percent,
    Vw,
    Vh,
    /// Flexible grid track fraction (`1fr`).
    Fr,
}

/// A linear combination of length units, the result of `calc()`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Calc {
    pub px: f32,
    pub em: f32,
    pub rem: f32,
    pub pct: f32,
    pub vw: f32,
    pub vh: f32,
}

impl Calc {
    fn from_value(v: &Value) -> Option<Calc> {
        let mut c = Calc::default();
        match *v {
            Value::Length(n, Unit::Px) => c.px = n,
            Value::Length(n, Unit::Em) => c.em = n,
            Value::Length(n, Unit::Rem) => c.rem = n,
            Value::Length(n, Unit::Percent) => c.pct = n,
            Value::Length(n, Unit::Vw) => c.vw = n,
            Value::Length(n, Unit::Vh) => c.vh = n,
            Value::Number(n) => c.px = n, // unitless only valid as 0 / factor; treated as px
            Value::Calc(k) => c = k,
            _ => return None,
        }
        Some(c)
    }
    fn add(self, o: Calc, sign: f32) -> Calc {
        Calc {
            px: self.px + sign * o.px,
            em: self.em + sign * o.em,
            rem: self.rem + sign * o.rem,
            pct: self.pct + sign * o.pct,
            vw: self.vw + sign * o.vw,
            vh: self.vh + sign * o.vh,
        }
    }
    fn scale(self, f: f32) -> Calc {
        Calc {
            px: self.px * f,
            em: self.em * f,
            rem: self.rem * f,
            pct: self.pct * f,
            vw: self.vw * f,
            vh: self.vh * f,
        }
    }
    fn is_scalar(&self) -> bool {
        self.em == 0.0 && self.rem == 0.0 && self.pct == 0.0 && self.vw == 0.0 && self.vh == 0.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Keyword(String),
    Length(f32, Unit),
    Number(f32),
    Color(Color),
    Calc(Calc),
    /// Quoted string.
    Str(String),
    /// Any other function, kept as raw text (`url(…)`, `linear-gradient(…)`, …).
    Func(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub value: Vec<Value>,
    pub important: bool,
    /// Unparsed value text, kept for custom properties (`--x`) and for declarations containing `var()`,
    /// which are substituted and parsed during the cascade (see [`expand_declaration`]).
    pub raw: Option<Box<str>>,
}

impl Declaration {
    /// Custom property (`--name`)?
    pub fn is_custom(&self) -> bool {
        self.name.starts_with("--")
    }
    /// Needs `var()` substitution before it can be applied?
    pub fn has_var(&self) -> bool {
        !self.is_custom() && self.raw.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOp {
    /// `[a]`
    Exists,
    /// `[a=b]`
    Equals,
    /// `[a~=b]` whitespace-separated list contains
    Includes,
    /// `[a|=b]` equals or starts with `b-`
    DashMatch,
    /// `[a^=b]`
    Prefix,
    /// `[a$=b]`
    Suffix,
    /// `[a*=b]`
    Substring,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttrSelector {
    pub name: String,
    pub op: AttrOp,
    pub value: String,
    /// `[a=b i]`
    pub ignore_case: bool,
}

impl AttrSelector {
    pub fn matches(&self, actual: Option<&str>) -> bool {
        let Some(a) = actual else { return false };
        if self.ignore_case {
            let a = a.to_ascii_lowercase();
            let s = AttrSelector {
                value: self.value.to_ascii_lowercase(),
                ignore_case: false,
                ..self.clone()
            };
            return s.matches(Some(&a));
        }
        let v = self.value.as_str();
        match self.op {
            AttrOp::Exists => true,
            AttrOp::Equals => a == v,
            AttrOp::Includes => !v.is_empty() && a.split_ascii_whitespace().any(|x| x == v),
            AttrOp::DashMatch => a == v || (a.starts_with(v) && a.as_bytes().get(v.len()) == Some(&b'-')),
            AttrOp::Prefix => !v.is_empty() && a.starts_with(v),
            AttrOp::Suffix => !v.is_empty() && a.ends_with(v),
            AttrOp::Substring => !v.is_empty() && a.contains(v),
        }
    }
}

/// Supported pseudo-classes. `:nth-*(an+b)` is stored as `(a, b)`.
#[derive(Debug, Clone, PartialEq)]
pub enum PseudoClass {
    /// `::before` pseudo-element (matches the generated child, see alnilam-style)
    Before,
    /// `::after` pseudo-element
    After,
    Hover,
    FirstChild,
    LastChild,
    OnlyChild,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthOfType(i32, i32),
    Root,
    Empty,
    /// `:link` / `:any-link` — `a`/`area` with `href`.
    Link,
    /// Dynamic or form states a static renderer never has (`:visited`, `:focus`, `:checked`, …).
    Never,
    /// `:not(a, b)` — matches when no argument compound matches.
    Not(Vec<Compound>),
    /// `:is()` / `:matches()` / `:where()` (bool = contributes specificity).
    Is(Vec<Compound>, bool),
}

impl PseudoClass {
    /// Does 1-based position `idx` satisfy `an+b` for some n >= 0?
    pub fn nth_matches(a: i32, b: i32, idx: i32) -> bool {
        if a == 0 {
            return idx == b;
        }
        let d = idx - b;
        d % a == 0 && d / a >= 0
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSelector>,
    pub pseudos: Vec<PseudoClass>,
}

impl Compound {
    /// (ids, classes+attrs+pseudos, types)
    fn spec(&self) -> (u32, u32, u32) {
        let mut a = self.id.is_some() as u32;
        let mut b = (self.classes.len() + self.attrs.len()) as u32;
        let mut c = self.tag.is_some() as u32;
        for p in &self.pseudos {
            match p {
                PseudoClass::Not(list) | PseudoClass::Is(list, true) => {
                    let m = list.iter().map(|x| x.spec()).max().unwrap_or((0, 0, 0));
                    a += m.0;
                    b += m.1;
                    c += m.2;
                }
                PseudoClass::Is(_, false) => {}
                _ => b += 1,
            }
        }
        (a, b, c)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Combinator {
    Descendant,
    Child,
    /// `+`
    NextSibling,
    /// `~`
    SubsequentSibling,
}

/// Selector stored right-to-left: `parts[0]` is the subject compound; `parts[i].1` is the
/// combinator linking `parts[i]` to `parts[i + 1]` (the compound on its left).
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    pub parts: Vec<(Compound, Option<Combinator>)>,
}

impl Selector {
    /// (ids, classes, types) packed into one comparable u32.
    pub fn specificity(&self) -> u32 {
        let (mut a, mut b, mut c) = (0u32, 0u32, 0u32);
        for (p, _) in &self.parts {
            let s = p.spec();
            a += s.0;
            b += s.1;
            c += s.2;
        }
        (a.min(255) << 16) | (b.min(255) << 8) | c.min(255)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    /// Set when the rule sits inside `@media`; the rule applies only when it matches.
    pub media: Option<MediaQueryList>,
}

/// The environment media queries are evaluated against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaEnv {
    pub width: f32,
    pub height: f32,
    pub dark: bool,
}

impl Default for MediaEnv {
    fn default() -> Self {
        MediaEnv {
            width: 1024.0,
            height: 768.0,
            dark: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MediaFeature {
    /// Media type; `false` for types that never match on screen (print, speech, unknown).
    Type(bool),
    Width(f32),
    MinWidth(f32),
    MaxWidth(f32),
    MinHeight(f32),
    MaxHeight(f32),
    Dark(bool),
    /// A feature with a fixed answer for this renderer (`hover`, `pointer`, `prefers-reduced-motion`, …).
    Const(bool),
    /// Unsupported feature: never matches (spec: unknown features evaluate to false).
    Unknown,
}

/// One query: `not`? + conjunction of features.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaQuery {
    pub negated: bool,
    pub features: Vec<MediaFeature>,
}

/// Comma-separated list of queries (logical OR).
#[derive(Debug, Clone, PartialEq)]
pub struct MediaQueryList(pub Vec<MediaQuery>);

impl MediaQueryList {
    pub fn matches(&self, env: &MediaEnv) -> bool {
        self.0.iter().any(|q| {
            let all = q.features.iter().all(|f| match *f {
                MediaFeature::Type(t) => t,
                MediaFeature::Width(w) => (env.width - w).abs() < 0.5,
                MediaFeature::MinWidth(w) => env.width >= w,
                MediaFeature::MaxWidth(w) => env.width <= w,
                MediaFeature::MinHeight(h) => env.height >= h,
                MediaFeature::MaxHeight(h) => env.height <= h,
                MediaFeature::Dark(d) => env.dark == d,
                MediaFeature::Const(b) => b,
                MediaFeature::Unknown => false,
            });
            all != q.negated
        })
    }
}

pub fn parse_media_query_list(s: &str) -> MediaQueryList {
    let mut out = Vec::new();
    for q in split_top_level(s, b',') {
        let q = q.trim().to_ascii_lowercase();
        if q.is_empty() {
            continue;
        }
        let mut negated = false;
        let mut features = Vec::new();
        let mut rest = q.as_str();
        while !rest.is_empty() {
            rest = rest.trim_start();
            if let Some(r) = rest.strip_prefix('(') {
                let end = matching_paren(r).unwrap_or(r.len());
                features.push(parse_media_feature(&r[..end]));
                rest = r.get(end + 1..).unwrap_or("");
                continue;
            }
            let end = rest.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(rest.len());
            let word = &rest[..end];
            rest = &rest[end..];
            match word {
                "and" | "only" | "" => {}
                "not" => negated = true,
                "all" | "screen" => features.push(MediaFeature::Type(true)),
                _ => features.push(MediaFeature::Type(false)),
            }
        }
        out.push(MediaQuery { negated, features });
    }
    MediaQueryList(out)
}

/// Index of the `)` matching an already-consumed `(`.
fn matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn media_len(v: &str) -> Option<f32> {
    match parse_value(v)? {
        Value::Length(n, Unit::Px) => Some(n),
        Value::Length(n, Unit::Em | Unit::Rem) => Some(n * 16.0),
        Value::Number(0.0) => Some(0.0),
        _ => None,
    }
}

fn parse_media_feature(f: &str) -> MediaFeature {
    let f = f.trim();
    // range syntax: (width >= 600px), (400px <= width)
    for (op, lt) in [(">=", false), ("<=", true), (">", false), ("<", true)] {
        if let Some((l, r)) = f.split_once(op) {
            let (l, r) = (l.trim(), r.trim());
            let (name, val, less) = if l.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                (l, r, lt)
            } else {
                (r, l, !lt)
            };
            let Some(v) = media_len(val) else { return MediaFeature::Unknown };
            return match (name, less) {
                ("width", false) => MediaFeature::MinWidth(v),
                ("width", true) => MediaFeature::MaxWidth(v),
                ("height", false) => MediaFeature::MinHeight(v),
                ("height", true) => MediaFeature::MaxHeight(v),
                _ => MediaFeature::Unknown,
            };
        }
    }
    let Some((name, val)) = f.split_once(':') else {
        return match f {
            "color" | "hover" | "pointer" | "any-hover" | "any-pointer" => MediaFeature::Const(true),
            "grid" | "monochrome" | "prefers-reduced-motion" | "inverted-colors" | "forced-colors" => MediaFeature::Const(false),
            _ => MediaFeature::Unknown,
        };
    };
    let (name, val) = (name.trim(), val.trim());
    let l = media_len(val);
    match (name, l) {
        ("width", Some(w)) => MediaFeature::Width(w),
        ("min-width", Some(w)) => MediaFeature::MinWidth(w),
        ("max-width", Some(w)) => MediaFeature::MaxWidth(w),
        ("min-height", Some(h)) => MediaFeature::MinHeight(h),
        ("max-height", Some(h)) => MediaFeature::MaxHeight(h),
        ("prefers-color-scheme", _) => match val {
            "dark" => MediaFeature::Dark(true),
            "light" => MediaFeature::Dark(false),
            _ => MediaFeature::Unknown,
        },
        ("prefers-reduced-motion", _) => MediaFeature::Const(val == "no-preference"),
        ("hover" | "any-hover", _) => MediaFeature::Const(val == "hover"),
        ("pointer" | "any-pointer", _) => MediaFeature::Const(val == "fine"),
        ("forced-colors" | "inverted-colors", _) => MediaFeature::Const(val == "none"),
        ("orientation", _) => MediaFeature::Const(val == "landscape"),
        ("min-resolution" | "min-device-pixel-ratio" | "-webkit-min-device-pixel-ratio", _) => MediaFeature::Const(
            val.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .parse::<f32>()
                .map(|r| r <= 1.0)
                .unwrap_or(false),
        ),
        _ => MediaFeature::Unknown,
    }
}

/// Properties the style engine implements; `@supports (prop: value)` answers from this list.
pub const SUPPORTED_PROPERTIES: &[&str] = &[
    "display",
    "color",
    "background",
    "background-color",
    "background-image",
    "background-repeat",
    "background-position",
    "background-size",
    "font-size",
    "font-weight",
    "font",
    "line-height",
    "text-align",
    "direction",
    "margin",
    "padding",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "border",
    "list-style",
    "list-style-type",
    "white-space",
    "vertical-align",
    "flex",
    "flex-direction",
    "flex-wrap",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "justify-content",
    "align-items",
    "gap",
    "position",
    "visibility",
    "overflow",
    "box-sizing",
    "opacity",
];

/// Evaluate an `@supports` condition (`(prop: value)`, `not`, `and`, `or`, `selector()`).
pub fn supports_condition(cond: &str) -> bool {
    let toks = supports_tokens(cond);
    match toks.first().map(String::as_str) {
        None => false,
        Some("not") => !supports_condition(&toks[1..].join(" ")),
        Some(_) => {
            let mut acc = supports_atom(&toks[0]);
            let mut i = 1;
            while i + 1 < toks.len() {
                let rhs = supports_atom(&toks[i + 1]);
                acc = if toks[i] == "or" { acc || rhs } else { acc && rhs };
                i += 2;
            }
            acc
        }
    }
}

/// Top-level tokens: words and whole parenthesised groups.
fn supports_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in s.trim().chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 && c.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn supports_atom(t: &str) -> bool {
    if let Some(inner) = t.strip_prefix("selector(") {
        return inner.strip_suffix(')').and_then(parse_selector).is_some();
    }
    let Some(inner) = t.strip_prefix('(').and_then(|r| r.strip_suffix(')')) else {
        return false;
    };
    let inner = inner.trim();
    if inner.starts_with('(') || inner.starts_with("not ") || inner.starts_with("selector(") {
        return supports_condition(inner);
    }
    let Some((p, v)) = inner.split_once(':') else { return false };
    let p = p.trim().to_ascii_lowercase();
    let v = v.trim().to_ascii_lowercase();
    if p.starts_with("--") {
        return true;
    }
    if !SUPPORTED_PROPERTIES.contains(&p.as_str()) {
        return false;
    }
    match p.as_str() {
        "display" => matches!(
            v.as_str(),
            "block" | "inline" | "inline-block" | "none" | "flex" | "inline-flex" | "list-item" | "table" | "flow-root"
        ),
        "position" => !v.contains("sticky"),
        _ => true,
    }
}

/// Result of parsing a stylesheet: rules plus `@import`s the loader should fetch.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    /// `@import` targets (URL as written, optional media list), in order.
    pub imports: Vec<(String, Option<MediaQueryList>)>,
}

/// Remove `/* … */` comments, leaving quoted strings intact.
fn strip_comments(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut last = 0;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        match quote {
            Some(q) => {
                if c == b'\\' {
                    i += 2;
                    continue;
                }
                if c == q || c == b'\n' {
                    quote = None;
                }
                i += 1;
            }
            None => {
                if c == b'"' || c == b'\'' {
                    quote = Some(c);
                    i += 1;
                } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
                    out.push_str(&s[last..i]);
                    let end = s[i + 2..].find("*/").map(|e| i + 2 + e + 2).unwrap_or(b.len());
                    out.push(' ');
                    i = end;
                    last = end;
                } else {
                    i += 1;
                }
            }
        }
    }
    out.push_str(&s[last.min(s.len())..]);
    out
}

/// Byte index of the `}` closing a block whose `{` is just before `start` (strings and nesting respected).
fn block_end(s: &str, start: usize) -> usize {
    let b = s.as_bytes();
    let mut depth = 1;
    let mut quote: Option<u8> = None;
    let mut i = start;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    s.len()
}

/// Find the first top-level occurrence of any byte in `set` (outside strings and parens).
fn find_top_level(s: &str, set: &[u8]) -> Option<usize> {
    let b = s.as_bytes();
    let (mut depth, mut quote) = (0i32, None::<u8>);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                _ if depth == 0 && set.contains(&c) => return Some(i),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// Split on a separator byte at top level (outside strings, `()` and `[]`).
pub fn split_top_level(s: &str, sep: u8) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = find_top_level(rest, &[sep]) {
        out.push(&rest[..i]);
        rest = &rest[i + 1..];
    }
    out.push(rest);
    out
}

pub fn parse_stylesheet(src: &str) -> Stylesheet {
    let src = strip_comments(src);
    let mut sheet = Stylesheet::default();
    parse_rules_into(&src, None, &mut sheet, 0);
    sheet
}

fn combine_media(outer: Option<&MediaQueryList>, inner: MediaQueryList) -> MediaQueryList {
    let Some(outer) = outer else { return inner };
    // nested @media: approximate as conjunction of each pair
    let mut combined = Vec::new();
    for o in &outer.0 {
        for i in &inner.0 {
            let mut f = o.features.clone();
            f.extend(i.features.iter().cloned());
            combined.push(MediaQuery {
                negated: o.negated || i.negated,
                features: f,
            });
        }
    }
    MediaQueryList(combined)
}

fn parse_import(prelude: &str) -> Option<(String, Option<MediaQueryList>)> {
    let p = prelude.trim();
    let (url, rest) = if let Some(r) = p.strip_prefix("url(") {
        let end = r.find(')')?;
        (r[..end].trim().trim_matches(|c| c == '"' || c == '\''), &r[end + 1..])
    } else {
        let q = p.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let r = &p[1..];
        let end = r.find(q)?;
        (&r[..end], &r[end + 1..])
    };
    let rest = rest.trim();
    // `layer(...)` / `supports(...)` modifiers are ignored
    let media = rest.trim_start_matches(|c: char| c != '(' && !c.is_ascii_alphabetic());
    let media = if media.starts_with("layer") || media.starts_with("supports") || media.is_empty() {
        None
    } else {
        Some(parse_media_query_list(media))
    };
    Some((url.to_owned(), media))
}

fn parse_rules_into(src: &str, media: Option<&MediaQueryList>, sheet: &mut Stylesheet, depth: u32) {
    if depth > 16 {
        return;
    }
    let mut pos = 0;
    while pos < src.len() {
        let rest = &src[pos..];
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            break;
        }
        pos += rest.len() - trimmed.len();
        if trimmed.starts_with('@') {
            let stop = find_top_level(trimmed, b";{");
            match stop.map(|i| (i, trimmed.as_bytes()[i])) {
                Some((s, b';')) => {
                    if let Some(prelude) = trimmed[..s].strip_prefix("@import") {
                        if let Some(imp) = parse_import(prelude) {
                            sheet.imports.push(imp);
                        }
                    }
                    pos += s + 1;
                }
                Some((b, _)) => {
                    let end = block_end(trimmed, b + 1);
                    let prelude = trimmed[..b].trim();
                    let body = &trimmed[b + 1..end.min(trimmed.len())];
                    let name_end = prelude.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(prelude.len());
                    let name = prelude[..name_end].to_ascii_lowercase();
                    let cond = &prelude[name_end..];
                    match name.as_str() {
                        "@media" => {
                            let list = combine_media(media, parse_media_query_list(cond));
                            parse_rules_into(body, Some(&list), sheet, depth + 1);
                        }
                        "@supports" => {
                            if supports_condition(cond) {
                                parse_rules_into(body, media, sheet, depth + 1);
                            }
                        }
                        "@layer" | "@document" | "@-moz-document" => parse_rules_into(body, media, sheet, depth + 1),
                        // @font-face, @keyframes, @counter-style, @page, @container, @property …: skipped
                        _ => {}
                    }
                    pos += (end + 1).min(trimmed.len());
                }
                None => pos += trimmed.len(),
            }
            continue;
        }
        let Some(open) = find_top_level(trimmed, b"{") else { break };
        let close = block_end(trimmed, open + 1);
        let sel_text = &trimmed[..open];
        let body = &trimmed[open + 1..close.min(trimmed.len())];
        pos += (close + 1).min(trimmed.len());
        let selectors: Vec<Selector> = split_top_level(sel_text, b',').iter().filter_map(|s| parse_selector(s)).collect();
        if selectors.is_empty() {
            continue;
        }
        // CSS nesting (`a { b { } }`) is not supported: nested blocks are dropped by parse_declarations
        sheet.rules.push(Rule {
            selectors,
            declarations: parse_declarations(body),
            media: media.cloned(),
        });
    }
}

pub fn parse_selector(s: &str) -> Option<Selector> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // Tokenize into compounds and combinators, respecting [..] and (..) and quotes.
    let mut parts: Vec<(Compound, Option<Combinator>)> = Vec::new();
    let mut pending: Option<Combinator> = None;
    let mut cur = String::new();
    let (mut depth, mut quote) = (0i32, None::<char>);
    let flush = |cur: &mut String, pending: &mut Option<Combinator>, parts: &mut Vec<(Compound, Option<Combinator>)>| -> Option<()> {
        if cur.is_empty() {
            return Some(());
        }
        let comp = parse_compound(cur)?;
        let comb = if parts.is_empty() {
            None
        } else {
            Some(pending.unwrap_or(Combinator::Descendant))
        };
        parts.push((comp, comb));
        *pending = None;
        cur.clear();
        Some(())
    };
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' if depth > 0 => {
                quote = Some(c);
                cur.push(c);
            }
            '[' | '(' => {
                depth += 1;
                cur.push(c);
            }
            ']' | ')' => {
                depth -= 1;
                cur.push(c);
            }
            c if depth > 0 => cur.push(c),
            c if c.is_whitespace() => flush(&mut cur, &mut pending, &mut parts)?,
            '>' | '+' | '~' => {
                flush(&mut cur, &mut pending, &mut parts)?;
                if parts.is_empty() || pending.is_some() {
                    return None;
                }
                pending = Some(match c {
                    '>' => Combinator::Child,
                    '+' => Combinator::NextSibling,
                    _ => Combinator::SubsequentSibling,
                });
            }
            c => cur.push(c),
        }
    }
    flush(&mut cur, &mut pending, &mut parts)?;
    if parts.is_empty() || pending.is_some() {
        return None;
    }
    // each compound carries the combinator to its left neighbour; reversing gives right-to-left order
    // where parts[i].1 links parts[i] to parts[i + 1]
    parts.reverse();
    Some(Selector { parts })
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

/// Read an identifier starting at `from`, handling CSS escapes (`\:`, `\31 `). Returns (ident, end).
fn read_ident(b: &str, from: usize) -> (String, usize) {
    let mut out = String::new();
    let mut i = from;
    let bytes = b.as_bytes();
    while i < b.len() {
        let Some(ch) = b[i..].chars().next() else { break };
        if ch == '\\' {
            let rest = &b[i + 1..];
            let hex_len = rest.bytes().take(6).take_while(|c| c.is_ascii_hexdigit()).count();
            if hex_len > 0 {
                if let Some(c) = u32::from_str_radix(&rest[..hex_len], 16).ok().and_then(char::from_u32) {
                    out.push(c);
                }
                i += 1 + hex_len;
                if bytes.get(i) == Some(&b' ') {
                    i += 1;
                }
            } else if let Some(c) = rest.chars().next() {
                out.push(c);
                i += 1 + c.len_utf8();
            } else {
                i += 1;
            }
            continue;
        }
        if !is_ident_char(ch) {
            break;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, i)
}

fn parse_compound(t: &str) -> Option<Compound> {
    let mut c = Compound::default();
    let b = t;
    let mut i = 0;
    // type selector or universal (namespace prefixes `*|`, `svg|` are dropped)
    let b = b.strip_prefix("*|").unwrap_or(b);
    if b.starts_with('*') {
        i = 1;
    } else {
        let (name, e) = read_ident(b, 0);
        if e > 0 {
            if b[e..].starts_with('|') {
                return None; // namespaced type selector
            }
            c.tag = Some(name.to_ascii_lowercase());
            i = e;
        }
    }
    while i < b.len() {
        let ch = b[i..].chars().next()?;
        match ch {
            '#' | '.' => {
                let (name, e) = read_ident(b, i + 1);
                if name.is_empty() {
                    return None;
                }
                if ch == '#' {
                    c.id = Some(name);
                } else {
                    c.classes.push(name);
                }
                i = e;
            }
            '[' => {
                let close = find_close_bracket(&b[i..]).map(|o| i + o)?;
                c.attrs.push(parse_attr_selector(&b[i + 1..close])?);
                i = close + 1;
            }
            ':' => {
                if b[i + 1..].starts_with(':') {
                    // only ::before / ::after are supported; other pseudo-elements drop the selector
                    let (name, e) = read_ident(b, i + 2);
                    c.pseudos.push(match name.to_ascii_lowercase().as_str() {
                        "before" => PseudoClass::Before,
                        "after" => PseudoClass::After,
                        _ => return None,
                    });
                    i = e;
                    continue;
                }
                let (name, e) = read_ident(b, i + 1);
                let name = name.to_ascii_lowercase();
                let mut arg = None;
                let mut next = e;
                if b[e..].starts_with('(') {
                    let close = matching_paren(&b[e + 1..]).map(|o| e + 1 + o)?;
                    arg = Some(b[e + 1..close].trim());
                    next = close + 1;
                }
                let list = |a: &str| -> Option<Vec<Compound>> {
                    let v: Option<Vec<Compound>> = split_top_level(a, b',').iter().map(|s| parse_compound(s.trim())).collect();
                    v.filter(|v| !v.is_empty())
                };
                c.pseudos.push(match (name.as_str(), arg) {
                    ("hover", None) => PseudoClass::Hover,
                    ("first-child", None) => PseudoClass::FirstChild,
                    ("last-child", None) => PseudoClass::LastChild,
                    ("only-child", None) => PseudoClass::OnlyChild,
                    ("first-of-type", None) => PseudoClass::FirstOfType,
                    ("last-of-type", None) => PseudoClass::LastOfType,
                    ("only-of-type", None) => PseudoClass::OnlyOfType,
                    ("root", None) => PseudoClass::Root,
                    ("empty", None) => PseudoClass::Empty,
                    ("link" | "any-link", None) => PseudoClass::Link,
                    // legacy single-colon pseudo-elements
                    ("before", None) => PseudoClass::Before,
                    ("after", None) => PseudoClass::After,
                    ("first-line" | "first-letter", None) => return None,
                    (
                        "visited" | "active" | "focus" | "focus-within" | "focus-visible" | "checked" | "disabled" | "target" | "indeterminate"
                        | "placeholder-shown" | "invalid" | "required" | "read-only" | "autofill" | "-webkit-autofill" | "fullscreen" | "modal"
                        | "popover-open",
                        None,
                    ) => PseudoClass::Never,
                    ("enabled" | "valid" | "optional" | "read-write" | "defined", None) => PseudoClass::Is(vec![Compound::default()], false),
                    ("nth-child", Some(a)) => {
                        let (a, b) = parse_nth(&a.to_ascii_lowercase())?;
                        PseudoClass::NthChild(a, b)
                    }
                    ("nth-last-child", Some(a)) => {
                        let (a, b) = parse_nth(&a.to_ascii_lowercase())?;
                        PseudoClass::NthLastChild(a, b)
                    }
                    ("nth-of-type", Some(a)) => {
                        let (a, b) = parse_nth(&a.to_ascii_lowercase())?;
                        PseudoClass::NthOfType(a, b)
                    }
                    ("not", Some(a)) => PseudoClass::Not(list(a)?),
                    ("is" | "matches" | "-webkit-any" | "-moz-any", Some(a)) => PseudoClass::Is(list(a)?, true),
                    ("where", Some(a)) => PseudoClass::Is(list(a)?, false),
                    ("lang", Some(_)) | ("dir", Some(_)) | ("has", Some(_)) => PseudoClass::Never,
                    _ => return None,
                });
                i = next;
            }
            _ => return None,
        }
    }
    Some(c)
}

/// Index of the `]` closing the `[` at position 0, skipping quoted text.
fn find_close_bracket(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, ']') => return Some(i),
            _ => {}
        }
    }
    None
}

fn parse_attr_selector(inner: &str) -> Option<AttrSelector> {
    let ops: [(&str, AttrOp); 5] = [
        ("~=", AttrOp::Includes),
        ("|=", AttrOp::DashMatch),
        ("^=", AttrOp::Prefix),
        ("$=", AttrOp::Suffix),
        ("*=", AttrOp::Substring),
    ];
    let first_eq = inner.find('=');
    let Some(eq) = first_eq else {
        let name = inner.trim().to_ascii_lowercase();
        return (!name.is_empty()).then_some(AttrSelector {
            name,
            op: AttrOp::Exists,
            value: String::new(),
            ignore_case: false,
        });
    };
    let (op, name_end) = ops
        .iter()
        .find(|(sym, _)| eq > 0 && inner[..eq + 1].ends_with(sym))
        .map(|(_, op)| (*op, eq - 1))
        .unwrap_or((AttrOp::Equals, eq));
    let name = inner[..name_end].trim().to_ascii_lowercase();
    let mut value = inner[eq + 1..].trim();
    let mut ignore_case = false;
    // trailing case-sensitivity flag ( i / s ) after the value
    if let Some(stripped) = value.strip_suffix(" i").or_else(|| value.strip_suffix(" I")) {
        value = stripped.trim_end();
        ignore_case = true;
    } else if let Some(stripped) = value.strip_suffix(" s") {
        value = stripped.trim_end();
    }
    let value = value.trim_matches(|c| c == '"' || c == '\'').to_owned();
    if name.is_empty() || !name.chars().all(is_ident_char) {
        return None;
    }
    Some(AttrSelector { name, op, value, ignore_case })
}

/// Parse `an+b` (`odd`, `even`, `3`, `2n+1`, `-n+3`, `n`). `of S` suffixes are not supported.
pub fn parse_nth(s: &str) -> Option<(i32, i32)> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(npos) = s.find('n') {
        let a = match &s[..npos] {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let rest = &s[npos + 1..];
        let b = if rest.is_empty() { 0 } else { rest.trim_start_matches('+').parse().ok()? };
        Some((a, b))
    } else {
        Some((0, s.parse().ok()?))
    }
}

/// Parse a declaration block body into declarations, expanding shorthands.
pub fn parse_declarations(body: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    for d in split_top_level(body, b';') {
        // a nested block (CSS nesting) inside the body: drop it
        if find_top_level(d, b"{").is_some() {
            continue;
        }
        let Some(colon) = find_top_level(d, b":") else { continue };
        let name = d[..colon].trim().to_ascii_lowercase();
        let mut val = d[colon + 1..].trim();
        let mut important = false;
        if let Some(i) = val.rfind('!') {
            if val[i + 1..].trim().eq_ignore_ascii_case("important") {
                important = true;
                val = val[..i].trim();
            }
        }
        if name.is_empty() {
            continue;
        }
        if name.starts_with("--") || val.contains("var(") {
            out.push(Declaration {
                name,
                value: Vec::new(),
                important,
                raw: Some(val.into()),
            });
            continue;
        }
        expand_declaration(&name, val, important, &mut out);
    }
    out
}

/// Parse one `name: value` pair (value without `!important`) and expand shorthands into `out`.
/// Used by the parser and by the cascade after `var()` substitution.
pub fn expand_declaration(name: &str, val: &str, important: bool, out: &mut Vec<Declaration>) {
    // background lists keep their layer commas
    let layered = matches!(
        name,
        "background" | "background-image" | "background-repeat" | "background-position" | "background-position-x" | "background-position-y" | "background-size"
    );
    let value = if layered { parse_layered_values(val) } else { parse_values(val) };
    if value.is_empty() {
        return;
    }
    let push = |out: &mut Vec<Declaration>, n: String, v: Vec<Value>| {
        out.push(Declaration {
            name: n,
            value: v,
            important,
            raw: None,
        })
    };
    let four = |v: &[Value]| -> [Value; 4] {
        match v.len() {
            1 => [v[0].clone(), v[0].clone(), v[0].clone(), v[0].clone()],
            2 => [v[0].clone(), v[1].clone(), v[0].clone(), v[1].clone()],
            3 => [v[0].clone(), v[1].clone(), v[2].clone(), v[1].clone()],
            _ => [v[0].clone(), v[1].clone(), v[2].clone(), v[3].clone()],
        }
    };
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    match name {
        "margin" | "padding" => {
            for (side, x) in SIDES.iter().zip(four(&value)) {
                push(out, format!("{name}-{side}"), vec![x]);
            }
        }
        "margin-inline" | "padding-inline" | "margin-block" | "padding-block" => {
            let (prop, axis) = name.split_once('-').unwrap_or((name, "inline"));
            let a = value[0].clone();
            let b = value.get(1).cloned().unwrap_or_else(|| a.clone());
            let (s1, s2) = if axis == "inline" { ("left", "right") } else { ("top", "bottom") };
            // inline-start/end approximated as physical left/right
            push(out, format!("{prop}-{s1}"), vec![a]);
            push(out, format!("{prop}-{s2}"), vec![b]);
        }
        "margin-inline-start" | "padding-inline-start" | "margin-inline-end" | "padding-inline-end" => {
            // logical properties: mapped at cascade time using the element's direction
            push(out, name.to_owned(), value);
        }
        "margin-block-start" | "padding-block-start" => push(out, name.replace("-block-start", "-top"), value),
        "margin-block-end" | "padding-block-end" => push(out, name.replace("-block-end", "-bottom"), value),
        "background" => {
            // the color belongs to the final layer
            let c = split_layers(&value)
                .last()
                .and_then(|l| l.iter().find(|v| matches!(v, Value::Color(_))).cloned());
            let none = value.iter().any(|v| matches!(v, Value::Keyword(k) if k == "none"));
            // `None` = an image function the painter cannot draw: keep the longhands (and any
            // earlier color, as a fallback) untouched
            let layers = expand_background_shorthand(&value);
            match c {
                Some(c) => push(out, "background-color".into(), vec![c]),
                None if none || layers.is_some() || value.iter().all(|v| !matches!(v, Value::Func(_))) => {
                    push(out, "background-color".into(), vec![Value::Color(Color::TRANSPARENT)])
                }
                None => {}
            }
            for (n, v) in layers.unwrap_or_default() {
                push(out, n.into(), v);
            }
        }
        "border"
        | "border-top"
        | "border-right"
        | "border-bottom"
        | "border-left"
        | "border-inline-start"
        | "border-inline-end"
        | "border-block-start"
        | "border-block-end"
        | "border-inline"
        | "border-block" => {
            let sides: Vec<&str> = match name {
                "border" => SIDES.to_vec(),
                "border-inline" => vec!["left", "right"],
                "border-block" => vec!["top", "bottom"],
                "border-block-start" => vec!["top"],
                "border-block-end" => vec!["bottom"],
                "border-inline-start" => vec!["inline-start"],
                "border-inline-end" => vec!["inline-end"],
                n => vec![n.trim_start_matches("border-")],
            };
            let mut width = Value::Keyword("medium".into());
            let mut style = Value::Keyword("none".into());
            let mut color = Value::Keyword("currentcolor".into());
            for v in &value {
                match v {
                    Value::Length(..) | Value::Number(_) | Value::Calc(_) => width = v.clone(),
                    Value::Keyword(k) if matches!(k.as_str(), "thin" | "medium" | "thick") => width = v.clone(),
                    Value::Keyword(k) if is_border_style(k) => style = v.clone(),
                    Value::Color(_) | Value::Keyword(_) => color = v.clone(),
                    _ => {}
                }
            }
            for s in sides {
                push(out, format!("border-{s}-width"), vec![width.clone()]);
                push(out, format!("border-{s}-style"), vec![style.clone()]);
                push(out, format!("border-{s}-color"), vec![color.clone()]);
            }
        }
        "border-width" | "border-style" | "border-color" => {
            let kind = &name[7..];
            for (side, x) in SIDES.iter().zip(four(&value)) {
                push(out, format!("border-{side}-{kind}"), vec![x]);
            }
        }
        "list-style" => {
            for v in &value {
                if let Value::Keyword(k) = v {
                    if matches!(k.as_str(), "inside" | "outside") {
                        push(out, "list-style-position".into(), vec![v.clone()]);
                    } else {
                        push(out, "list-style-type".into(), vec![v.clone()]);
                    }
                } else if matches!(v, Value::Str(_)) {
                    push(out, "list-style-type".into(), vec![v.clone()]);
                }
            }
        }
        "flex" => {
            // flex: none | auto | <grow> [<shrink>] [<basis>]
            let (g, s, b) = match value.as_slice() {
                [Value::Keyword(k)] if k == "none" => (0.0, 0.0, Value::Keyword("auto".into())),
                [Value::Keyword(k)] if k == "auto" => (1.0, 1.0, Value::Keyword("auto".into())),
                [Value::Keyword(k)] if k == "initial" => (0.0, 1.0, Value::Keyword("auto".into())),
                [Value::Number(g)] => (*g, 1.0, Value::Length(0.0, Unit::Percent)),
                [Value::Number(g), Value::Number(s)] => (*g, *s, Value::Length(0.0, Unit::Percent)),
                [Value::Number(g), Value::Number(s), b] => (*g, *s, b.clone()),
                [Value::Number(g), b] => (*g, 1.0, b.clone()),
                [b] => (1.0, 1.0, b.clone()),
                _ => return,
            };
            push(out, "flex-grow".into(), vec![Value::Number(g)]);
            push(out, "flex-shrink".into(), vec![Value::Number(s)]);
            push(out, "flex-basis".into(), vec![b]);
        }
        "flex-flow" => {
            for v in &value {
                if let Value::Keyword(k) = v {
                    let n = if k.contains("wrap") { "flex-wrap" } else { "flex-direction" };
                    push(out, n.into(), vec![v.clone()]);
                }
            }
        }
        "gap" | "grid-gap" => {
            let row = value[0].clone();
            let col = value.get(1).cloned().unwrap_or_else(|| row.clone());
            push(out, "row-gap".into(), vec![row]);
            push(out, "column-gap".into(), vec![col]);
        }
        "font" => {
            // [style] [variant] [weight] size[/line-height] family
            let mut size_seen = false;
            for (i, v) in value.iter().enumerate() {
                match v {
                    Value::Keyword(k) if !size_seen && (k == "bold" || k == "bolder" || k == "normal" || k == "lighter") => {
                        push(out, "font-weight".into(), vec![v.clone()]);
                    }
                    Value::Number(n) if !size_seen && *n >= 100.0 => push(out, "font-weight".into(), vec![v.clone()]),
                    Value::Keyword(k) if !size_seen && k == "italic" => push(out, "font-style".into(), vec![v.clone()]),
                    Value::Length(..) | Value::Calc(_) if !size_seen => {
                        size_seen = true;
                        push(out, "font-size".into(), vec![v.clone()]);
                        if let Some(Value::Keyword(k)) = value.get(i + 1) {
                            if k == "/" {
                                if let Some(lh) = value.get(i + 2) {
                                    push(out, "line-height".into(), vec![lh.clone()]);
                                }
                            }
                        }
                    }
                    Value::Keyword(k) if !size_seen && matches!(k.as_str(), "small" | "medium" | "large" | "x-small" | "x-large" | "smaller" | "larger") => {
                        size_seen = true;
                        push(out, "font-size".into(), vec![v.clone()]);
                    }
                    _ => {}
                }
            }
            if size_seen {
                let fam: Vec<Value> = value
                    .iter()
                    .rev()
                    .take_while(|v| matches!(v, Value::Keyword(_) | Value::Str(_)))
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                if !fam.is_empty() {
                    push(out, "font-family".into(), fam);
                }
            }
        }
        "grid-column" | "grid-row" => {
            let parts = split_slash(&value);
            let start = parts.first().cloned().unwrap_or_default();
            let end = match parts.get(1) {
                Some(e) => e.clone(),
                None => grid_end_default(&start),
            };
            push(out, format!("{name}-start"), start);
            push(out, format!("{name}-end"), end);
        }
        "grid-area" => {
            // row-start / column-start / row-end / column-end
            let parts = split_slash(&value);
            let rs = parts.first().cloned().unwrap_or_default();
            let cs = parts.get(1).cloned().unwrap_or_else(|| grid_end_default(&rs));
            let re = parts.get(2).cloned().unwrap_or_else(|| grid_end_default(&rs));
            let ce = parts.get(3).cloned().unwrap_or_else(|| grid_end_default(&cs));
            push(out, "grid-row-start".into(), rs);
            push(out, "grid-column-start".into(), cs);
            push(out, "grid-row-end".into(), re);
            push(out, "grid-column-end".into(), ce);
        }
        "grid-template" | "grid" => {
            if let [Value::Keyword(k)] = value.as_slice() {
                if k == "none" {
                    for p in ["grid-template-rows", "grid-template-columns", "grid-template-areas"] {
                        push(out, p.into(), vec![Value::Keyword("none".into())]);
                    }
                    return;
                }
            }
            let parts = split_slash(&value);
            let (rows, cols) = (parts.first().cloned().unwrap_or_default(), parts.get(1).cloned());
            let is_flow = |v: &[Value]| v.iter().any(|x| matches!(x, Value::Keyword(k) if k == "auto-flow"));
            if name == "grid" && is_flow(&rows) {
                // grid: auto-flow [dense] <auto-rows> / <columns>
                let dense = rows.iter().any(|x| matches!(x, Value::Keyword(k) if k == "dense"));
                let sizes: Vec<Value> = rows
                    .iter()
                    .filter(|x| !matches!(x, Value::Keyword(k) if k == "auto-flow" || k == "dense"))
                    .cloned()
                    .collect();
                let mut flow = vec![Value::Keyword("row".into())];
                if dense {
                    flow.push(Value::Keyword("dense".into()));
                }
                push(out, "grid-auto-flow".into(), flow);
                if !sizes.is_empty() {
                    push(out, "grid-auto-rows".into(), sizes);
                }
                if let Some(c) = cols {
                    push(out, "grid-template-columns".into(), c);
                }
                return;
            }
            if let Some(c) = cols.as_ref().filter(|c| name == "grid" && is_flow(c)) {
                let dense = c.iter().any(|x| matches!(x, Value::Keyword(k) if k == "dense"));
                let sizes: Vec<Value> = c
                    .iter()
                    .filter(|x| !matches!(x, Value::Keyword(k) if k == "auto-flow" || k == "dense"))
                    .cloned()
                    .collect();
                let mut flow = vec![Value::Keyword("column".into())];
                if dense {
                    flow.push(Value::Keyword("dense".into()));
                }
                push(out, "grid-auto-flow".into(), flow);
                if !sizes.is_empty() {
                    push(out, "grid-auto-columns".into(), sizes);
                }
                push(out, "grid-template-rows".into(), rows);
                return;
            }
            // [ <area-string> <row-size>? ]+ form: strings are areas, a size after a string sizes that row
            if rows.iter().any(|v| matches!(v, Value::Str(_))) {
                let mut areas = Vec::new();
                let mut sizes = Vec::new();
                let mut last_was_str = false;
                for v in &rows {
                    match v {
                        Value::Str(_) => {
                            if last_was_str {
                                sizes.push(Value::Keyword("auto".into()));
                            }
                            areas.push(v.clone());
                            last_was_str = true;
                        }
                        Value::Keyword(k) if k.starts_with('[') || k.ends_with(']') => {}
                        other => {
                            sizes.push(other.clone());
                            last_was_str = false;
                        }
                    }
                }
                if last_was_str {
                    sizes.push(Value::Keyword("auto".into()));
                }
                push(out, "grid-template-areas".into(), areas);
                push(out, "grid-template-rows".into(), sizes);
            } else {
                push(out, "grid-template-rows".into(), rows);
                push(out, "grid-template-areas".into(), vec![Value::Keyword("none".into())]);
            }
            push(out, "grid-template-columns".into(), cols.unwrap_or_else(|| vec![Value::Keyword("none".into())]));
        }
        "place-items" | "place-self" | "place-content" => {
            let kind = &name[6..];
            let parts: Vec<&Value> = value
                .iter()
                .filter(|v| !matches!(v, Value::Keyword(k) if k == "safe" || k == "unsafe"))
                .collect();
            let a = parts.first().map(|v| (*v).clone()).unwrap_or_else(|| value[0].clone());
            let j = parts.get(1).map(|v| (*v).clone()).unwrap_or_else(|| a.clone());
            push(out, format!("align-{kind}"), vec![a]);
            push(out, format!("justify-{kind}"), vec![j]);
        }
        "inset" => {
            for (side, x) in SIDES.iter().zip(four(&value)) {
                push(out, (*side).to_owned(), vec![x]);
            }
        }
        "overflow" => {
            push(out, "overflow-x".into(), vec![value[0].clone()]);
            push(out, "overflow-y".into(), vec![value.get(1).cloned().unwrap_or_else(|| value[0].clone())]);
        }
        "inline-size" => push(out, "width".into(), value),
        "block-size" => push(out, "height".into(), value),
        "min-inline-size" => push(out, "min-width".into(), value),
        "max-inline-size" => push(out, "max-width".into(), value),
        "min-block-size" => push(out, "min-height".into(), value),
        "max-block-size" => push(out, "max-height".into(), value),
        _ => push(out, name.to_owned(), value),
    }
}

/// Split component values at top-level `/` tokens (`grid-area: 1 / 2 / 3`).
fn split_slash(value: &[Value]) -> Vec<Vec<Value>> {
    let mut parts = vec![Vec::new()];
    for v in value {
        match v {
            Value::Keyword(k) if k == "/" => parts.push(Vec::new()),
            v => {
                if let Some(last) = parts.last_mut() {
                    last.push(v.clone());
                }
            }
        }
    }
    parts
}

/// The omitted end line of `grid-row`/`grid-column`/`grid-area`: the same area name when the start
/// is a single custom identifier, otherwise `auto` (CSS Grid §8.4).
fn grid_end_default(start: &[Value]) -> Vec<Value> {
    match start {
        [Value::Keyword(k)] if k != "auto" && k != "span" => vec![Value::Keyword(k.clone())],
        _ => vec![Value::Keyword("auto".into())],
    }
}

fn is_border_style(k: &str) -> bool {
    matches!(
        k,
        "none" | "hidden" | "solid" | "dotted" | "dashed" | "double" | "groove" | "ridge" | "inset" | "outset"
    )
}

/// Split a value into component values: whitespace and top-level commas separate tokens; functions and
/// strings stay whole. `/` (as in `font: 12px/1.5`) becomes a keyword token.
pub fn parse_values(v: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || c == b',' {
            i += 1;
            continue;
        }
        if c == b'/' {
            out.push(Value::Keyword("/".into()));
            i += 1;
            continue;
        }
        if c == b'"' || c == b'\'' {
            let end = v[i + 1..].find(c as char).map(|e| i + 1 + e).unwrap_or(v.len());
            out.push(Value::Str(v[i + 1..end].to_owned()));
            i = (end + 1).min(v.len());
            continue;
        }
        // token until whitespace / comma / slash at depth 0
        let start = i;
        let mut depth = 0;
        while i < b.len() {
            match b[i] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'"' | b'\'' if depth > 0 => {
                    let q = b[i];
                    i += 1;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                }
                x if depth == 0 && (x.is_ascii_whitespace() || x == b',' || x == b'/') => break,
                _ => {}
            }
            i += 1;
        }
        if let Some(val) = parse_value(&v[start..i.min(v.len())]) {
            out.push(val);
        }
    }
    out
}

fn clamp_u8(f: f32) -> u8 {
    f.round().clamp(0.0, 255.0) as u8
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        clamp_u8(hue(h + 1.0 / 3.0) * 255.0),
        clamp_u8(hue(h) * 255.0),
        clamp_u8(hue(h - 1.0 / 3.0) * 255.0),
    )
}

fn parse_color_fn(name: &str, inner: &str) -> Option<Color> {
    let parts: Vec<&str> = inner.split([',', ' ', '/']).map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.len() < 3 {
        return None;
    }
    let num = |s: &str, scale: f32| -> Option<f32> {
        if let Some(p) = s.strip_suffix('%') {
            p.parse::<f32>().ok().map(|v| v / 100.0 * scale)
        } else {
            s.trim_end_matches("deg").parse::<f32>().ok()
        }
    };
    let alpha = parts.get(3).and_then(|a| num(a, 1.0)).map(|a| clamp_u8(a * 255.0)).unwrap_or(255);
    match name {
        "rgb" | "rgba" => Some(Color {
            r: clamp_u8(num(parts[0], 255.0)?),
            g: clamp_u8(num(parts[1], 255.0)?),
            b: clamp_u8(num(parts[2], 255.0)?),
            a: alpha,
        }),
        "hsl" | "hsla" => {
            let h = num(parts[0], 360.0)?;
            let s = parts[1].strip_suffix('%').unwrap_or(parts[1]).parse::<f32>().ok()? / 100.0;
            let l = parts[2].strip_suffix('%').unwrap_or(parts[2]).parse::<f32>().ok()? / 100.0;
            let (r, g, b) = hsl_to_rgb(h, s, l);
            Some(Color { r, g, b, a: alpha })
        }
        _ => None,
    }
}

/// Evaluate a `calc()` expression with + - * / over lengths and numbers.
pub fn parse_calc(expr: &str) -> Option<Calc> {
    // tokenize: numbers with units, operators, parentheses
    let toks = calc_tokens(expr)?;
    let mut pos = 0;
    let r = calc_sum(&toks, &mut pos)?;
    (pos == toks.len()).then_some(r)
}

#[derive(Debug, Clone)]
enum CalcTok {
    Val(Calc),
    Op(char),
    Open,
    Close,
}

fn calc_tokens(s: &str) -> Option<Vec<CalcTok>> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' | b'\n' => i += 1,
            b'(' => {
                out.push(CalcTok::Open);
                i += 1;
            }
            b')' => {
                out.push(CalcTok::Close);
                i += 1;
            }
            b'*' | b'/' => {
                out.push(CalcTok::Op(c as char));
                i += 1;
            }
            b'+' | b'-'
                if !(i + 1 < b.len()
                    && (b[i + 1].is_ascii_digit() || b[i + 1] == b'.')
                    && matches!(out.last(), None | Some(CalcTok::Op(_)) | Some(CalcTok::Open))) =>
            {
                out.push(CalcTok::Op(c as char));
                i += 1;
            }
            _ => {
                if s[i..].starts_with("calc(") {
                    out.push(CalcTok::Open);
                    i += 5;
                    continue;
                }
                let start = i;
                i += 1;
                while i < b.len() && !matches!(b[i], b' ' | b'(' | b')' | b'*' | b'/') && !(matches!(b[i], b'+' | b'-') && !b[i - 1].is_ascii_alphabetic()) {
                    i += 1;
                }
                let v = parse_value(&s[start..i])?;
                out.push(CalcTok::Val(Calc::from_value(&v)?));
            }
        }
    }
    Some(out)
}

fn calc_sum(t: &[CalcTok], pos: &mut usize) -> Option<Calc> {
    let mut acc = calc_product(t, pos)?;
    while let Some(CalcTok::Op(op @ ('+' | '-'))) = t.get(*pos) {
        *pos += 1;
        let rhs = calc_product(t, pos)?;
        acc = acc.add(rhs, if *op == '+' { 1.0 } else { -1.0 });
    }
    Some(acc)
}

fn calc_product(t: &[CalcTok], pos: &mut usize) -> Option<Calc> {
    let mut acc = calc_atom(t, pos)?;
    while let Some(CalcTok::Op(op @ ('*' | '/'))) = t.get(*pos) {
        *pos += 1;
        let rhs = calc_atom(t, pos)?;
        acc = if *op == '*' {
            if rhs.is_scalar() {
                acc.scale(rhs.px)
            } else if acc.is_scalar() {
                rhs.scale(acc.px)
            } else {
                return None;
            }
        } else {
            if !rhs.is_scalar() || rhs.px == 0.0 {
                return None;
            }
            acc.scale(1.0 / rhs.px)
        };
    }
    Some(acc)
}

fn calc_atom(t: &[CalcTok], pos: &mut usize) -> Option<Calc> {
    match t.get(*pos)? {
        CalcTok::Val(v) => {
            *pos += 1;
            Some(*v)
        }
        CalcTok::Open => {
            *pos += 1;
            let v = calc_sum(t, pos)?;
            if !matches!(t.get(*pos), Some(CalcTok::Close)) {
                return None;
            }
            *pos += 1;
            Some(v)
        }
        _ => None,
    }
}

pub fn parse_value(t: &str) -> Option<Value> {
    let t = t.trim().trim_end_matches(',');
    if t.is_empty() {
        return None;
    }
    if let Some(h) = t.strip_prefix('#') {
        return parse_hex(h).map(Value::Color);
    }
    if let Some(open) = t.find('(') {
        if t.ends_with(')') && open > 0 {
            let name = t[..open].to_ascii_lowercase();
            let inner = &t[open + 1..t.len() - 1];
            return match name.as_str() {
                "rgb" | "rgba" | "hsl" | "hsla" => parse_color_fn(&name, inner).map(Value::Color),
                "calc" | "-webkit-calc" => {
                    let c = parse_calc(inner)?;
                    Some(if c.is_scalar() { Value::Length(c.px, Unit::Px) } else { Value::Calc(c) })
                }
                // min()/max()/clamp(): pick a representative argument (the preferred / first one)
                "min" | "max" => split_top_level(inner, b',').first().and_then(|a| parse_value(a)),
                "clamp" => split_top_level(inner, b',').get(1).and_then(|a| parse_value(a)),
                // light-dark(light, dark): the light value (media env is not known at parse time)
                "light-dark" => split_top_level(inner, b',').first().and_then(|a| parse_value(a)),
                _ => Some(Value::Func(t.to_owned())),
            };
        }
    }
    let bytes = t.as_bytes();
    let numeric_start =
        bytes[0].is_ascii_digit() || (bytes.len() > 1 && matches!(bytes[0], b'-' | b'+' | b'.') && (bytes[1].is_ascii_digit() || bytes[1] == b'.'));
    if numeric_start {
        let mut num_end = 1;
        while num_end < bytes.len() && (bytes[num_end].is_ascii_digit() || bytes[num_end] == b'.') {
            num_end += 1;
        }
        // exponent
        if num_end + 1 < bytes.len()
            && (bytes[num_end] == b'e' || bytes[num_end] == b'E')
            && (bytes[num_end + 1].is_ascii_digit() || bytes[num_end + 1] == b'-')
        {
            num_end += 2;
            while num_end < bytes.len() && bytes[num_end].is_ascii_digit() {
                num_end += 1;
            }
        }
        let n: f32 = t[..num_end].parse().ok()?;
        let unit = t[num_end..].to_ascii_lowercase();
        return Some(match unit.as_str() {
            "" => Value::Number(n),
            "px" => Value::Length(n, Unit::Px),
            "em" => Value::Length(n, Unit::Em),
            "rem" => Value::Length(n, Unit::Rem),
            "%" => Value::Length(n, Unit::Percent),
            "vw" | "dvw" | "svw" | "lvw" | "vi" => Value::Length(n, Unit::Vw),
            "vh" | "dvh" | "svh" | "lvh" | "vb" => Value::Length(n, Unit::Vh),
            "vmin" => Value::Length(n, Unit::Vw),
            "ex" | "ch" => Value::Length(n * 0.5, Unit::Em),
            "pt" => Value::Length(n * 4.0 / 3.0, Unit::Px),
            "pc" => Value::Length(n * 16.0, Unit::Px),
            "in" => Value::Length(n * 96.0, Unit::Px),
            "cm" => Value::Length(n * 96.0 / 2.54, Unit::Px),
            "mm" => Value::Length(n * 96.0 / 25.4, Unit::Px),
            "q" => Value::Length(n * 96.0 / 101.6, Unit::Px),
            "fr" => Value::Length(n, Unit::Fr),
            "s" | "ms" | "deg" | "rad" | "turn" | "dpi" | "dppx" | "x" => Value::Number(n),
            _ => return None,
        });
    }
    let k = t.to_ascii_lowercase();
    if let Some(c) = named_color(&k) {
        return Some(Value::Color(c));
    }
    Some(Value::Keyword(k))
}

fn parse_hex(h: &str) -> Option<Color> {
    let x = |s: &str| u8::from_str_radix(s, 16).ok();
    let d = |c: char| c.to_digit(16).map(|v| (v * 17) as u8);
    let ch: Vec<char> = h.chars().collect();
    match ch.len() {
        3 => Some(Color::rgb(d(ch[0])?, d(ch[1])?, d(ch[2])?)),
        4 => Some(Color {
            r: d(ch[0])?,
            g: d(ch[1])?,
            b: d(ch[2])?,
            a: d(ch[3])?,
        }),
        6 if h.is_ascii() => Some(Color::rgb(x(&h[0..2])?, x(&h[2..4])?, x(&h[4..6])?)),
        8 if h.is_ascii() => Some(Color {
            r: x(&h[0..2])?,
            g: x(&h[2..4])?,
            b: x(&h[4..6])?,
            a: x(&h[6..8])?,
        }),
        _ => None,
    }
}

fn named_color(n: &str) -> Option<Color> {
    Some(match n {
        "black" => Color::BLACK,
        "white" => Color::WHITE,
        "red" => Color::rgb(255, 0, 0),
        "green" => Color::rgb(0, 128, 0),
        "blue" => Color::rgb(0, 0, 255),
        "gray" | "grey" => Color::rgb(128, 128, 128),
        "darkgray" | "darkgrey" => Color::rgb(169, 169, 169),
        "lightgray" | "lightgrey" => Color::rgb(211, 211, 211),
        "dimgray" | "dimgrey" => Color::rgb(105, 105, 105),
        "gainsboro" => Color::rgb(220, 220, 220),
        "whitesmoke" => Color::rgb(245, 245, 245),
        "silver" => Color::rgb(192, 192, 192),
        "navy" => Color::rgb(0, 0, 128),
        "maroon" => Color::rgb(128, 0, 0),
        "olive" => Color::rgb(128, 128, 0),
        "lime" => Color::rgb(0, 255, 0),
        "aqua" | "cyan" => Color::rgb(0, 255, 255),
        "fuchsia" | "magenta" => Color::rgb(255, 0, 255),
        "orange" => Color::rgb(255, 165, 0),
        "yellow" => Color::rgb(255, 255, 0),
        "purple" => Color::rgb(128, 0, 128),
        "teal" => Color::rgb(0, 128, 128),
        "brown" => Color::rgb(165, 42, 42),
        "pink" => Color::rgb(255, 192, 203),
        "gold" => Color::rgb(255, 215, 0),
        "beige" => Color::rgb(245, 245, 220),
        "ivory" => Color::rgb(255, 255, 240),
        "lavender" => Color::rgb(230, 230, 250),
        "darkblue" => Color::rgb(0, 0, 139),
        "darkred" => Color::rgb(139, 0, 0),
        "darkgreen" => Color::rgb(0, 100, 0),
        "lightblue" => Color::rgb(173, 216, 230),
        "lightyellow" => Color::rgb(255, 255, 224),
        "lightgreen" => Color::rgb(144, 238, 144),
        "aliceblue" => Color::rgb(240, 248, 255),
        "ghostwhite" => Color::rgb(248, 248, 255),
        "steelblue" => Color::rgb(70, 130, 180),
        "royalblue" => Color::rgb(65, 105, 225),
        "crimson" => Color::rgb(220, 20, 60),
        "transparent" => Color::TRANSPARENT,
        _ => return None,
    })
}

/// Substitute `var(--name[, fallback])` references using `lookup`. Returns `None` when a reference
/// has neither a value nor a fallback (the declaration is then invalid at computed-value time).
pub fn substitute_vars<'a>(raw: &str, lookup: &dyn Fn(&str) -> Option<&'a str>) -> Option<String> {
    substitute_depth(raw, lookup, 0)
}

fn substitute_depth<'a>(raw: &str, lookup: &dyn Fn(&str) -> Option<&'a str>, depth: u32) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find("var(") {
        out.push_str(&rest[..i]);
        let inner_start = i + 4;
        let close = matching_paren(&rest[inner_start..]).map(|c| inner_start + c)?;
        let inner = &rest[inner_start..close];
        let (name, fallback) = match find_top_level(inner, b",") {
            Some(c) => (inner[..c].trim(), Some(inner[c + 1..].trim())),
            None => (inner.trim(), None),
        };
        let value = match lookup(name) {
            Some(v) => substitute_depth(v, lookup, depth + 1)?,
            None => substitute_depth(fallback?, lookup, depth + 1)?,
        };
        out.push_str(&value);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rules() {
        let s =
            parse_stylesheet("/* c */ @import url(x.css) print; h1, .a#b { color: #3D7BFF; margin: 4px 8px !important } @media x { p{} } div>p{padding:1em}");
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.imports.len(), 1);
        assert_eq!(s.imports[0].0, "x.css");
        assert!(s.rules[1].media.is_some());
        let r = &s.rules[0];
        assert_eq!(r.selectors.len(), 2);
        assert_eq!(r.selectors[1].specificity(), (1 << 16) | (1 << 8));
        assert_eq!(r.declarations[0].value, vec![Value::Color(Color::rgb(0x3d, 0x7b, 0xff))]);
        assert_eq!(r.declarations.len(), 5);
        assert!(r.declarations[1].important);
        let sel = &s.rules[2].selectors[0];
        assert_eq!(sel.parts[0].0.tag.as_deref(), Some("p"));
        assert_eq!(sel.parts[0].1, Some(Combinator::Child));
    }

    #[test]
    fn attribute_and_pseudo_selectors() {
        let s = parse_selector(r#"a[href^="https://x"][data-k~=v] > li:nth-child(2n+1):first-child"#).unwrap();
        let subj = &s.parts[0].0;
        assert_eq!(subj.tag.as_deref(), Some("li"));
        assert_eq!(subj.pseudos, vec![PseudoClass::NthChild(2, 1), PseudoClass::FirstChild]);
        let a = &s.parts[1].0;
        assert_eq!(
            a.attrs[0],
            AttrSelector {
                name: "href".into(),
                op: AttrOp::Prefix,
                value: "https://x".into(),
                ignore_case: false,
            }
        );
        assert_eq!(a.attrs[1].op, AttrOp::Includes);
        assert_eq!(s.specificity(), (4 << 8) | 2);
        assert!(AttrSelector {
            name: "x".into(),
            op: AttrOp::Suffix,
            value: ".png".into(),
            ignore_case: false,
        }
        .matches(Some("a.png")));
        assert!(AttrSelector {
            name: "x".into(),
            op: AttrOp::Substring,
            value: "ell".into(),
            ignore_case: false,
        }
        .matches(Some("hello")));
        assert!(!AttrSelector {
            name: "x".into(),
            op: AttrOp::Exists,
            value: String::new(),
            ignore_case: false,
        }
        .matches(None));
        assert_eq!(parse_nth("odd"), Some((2, 1)));
        assert_eq!(parse_nth("-n+3"), Some((-1, 3)));
        assert!(PseudoClass::nth_matches(-1, 3, 2) && !PseudoClass::nth_matches(-1, 3, 4));
        assert!(PseudoClass::nth_matches(2, 0, 4) && !PseudoClass::nth_matches(2, 0, 3));
        assert!(parse_selector("a::marker").is_none());
        let sel = parse_selector("a.x::before").expect("::before parses");
        assert!(sel.parts[0].0.pseudos.contains(&PseudoClass::Before));
        assert!(parse_selector("p:after").expect(":after").parts[0].0.pseudos.contains(&PseudoClass::After));
        let sib = parse_selector("h2 + p ~ ul > li:not(.x, #y)").expect("siblings");
        assert_eq!(sib.parts[2].1, Some(Combinator::NextSibling));
        assert_eq!(sib.parts[1].1, Some(Combinator::SubsequentSibling));
        assert_eq!(sib.parts[0].1, Some(Combinator::Child));
        assert_eq!(sib.specificity(), (1 << 16) | 4);
        let list = parse_stylesheet(r#"a[title="x, y"], b { color: red }"#);
        assert_eq!(list.rules[0].selectors.len(), 2);
    }

    #[test]
    fn media_queries() {
        let s = parse_stylesheet("@media (max-width: 600px) { p { color: red } } @media screen and (min-width: 40em) and (prefers-color-scheme: dark) { b { color: blue } } @media print { i {} }");
        assert_eq!(s.rules.len(), 3);
        let narrow = MediaEnv {
            width: 500.0,
            ..MediaEnv::default()
        };
        let wide_dark = MediaEnv {
            width: 800.0,
            dark: true,
            ..MediaEnv::default()
        };
        let m = |i: usize, e: &MediaEnv| s.rules[i].media.as_ref().is_some_and(|q| q.matches(e));
        assert!(m(0, &narrow) && !m(0, &wide_dark));
        assert!(!m(1, &narrow) && m(1, &wide_dark));
        assert!(!m(2, &narrow) && !m(2, &wide_dark));
        assert!(parse_media_query_list("not print").matches(&narrow));
    }

    #[test]
    fn values() {
        assert_eq!(parse_value("1.5em"), Some(Value::Length(1.5, Unit::Em)));
        assert_eq!(parse_value("rgb(1, 2, 3)"), Some(Value::Color(Color::rgb(1, 2, 3))));
        assert_eq!(parse_value("#fff"), Some(Value::Color(Color::WHITE)));
    }

    #[test]
    fn real_world_robustness() {
        // minified, data: URL with ';' inside url(), strings with braces, unknown at-rules, @supports
        let css = r#"a{background:url("data:image/svg+xml;utf8,<svg>}</svg>");color:red}@font-face{font-family:x;src:url(a.woff)}@keyframes k{0%{opacity:0}}@supports (display:flex){.f{display:flex}}@supports not (display:flex){.g{color:blue}}@supports (display:grid) and (gap:1px){.h{color:green}}b::before{content:"}"}i{margin:0 auto!important}:root{--w:10px;--c:#123}"#;
        let s = parse_stylesheet(css);
        let sels: Vec<String> = s
            .rules
            .iter()
            .map(|r| {
                format!(
                    "{:?}",
                    r.selectors[0].parts[0].0.tag.clone().or(r.selectors[0].parts[0].0.classes.first().cloned())
                )
            })
            .collect();
        assert_eq!(s.rules.len(), 5, "{sels:?}");
        let d0 = &s.rules[0].declarations;
        assert!(d0
            .iter()
            .any(|d| d.name == "background-image" && matches!(&d.value[0], Value::Func(f) if f.contains("</svg>"))));
        assert_eq!(
            d0.iter().find(|d| d.name == "color").map(|d| d.value.clone()),
            Some(vec![Value::Color(Color::rgb(255, 0, 0))])
        );
        assert_eq!(s.rules[1].selectors[0].parts[0].0.classes, vec!["f".to_owned()]);
        assert!(s.rules[2].selectors[0].parts[0].0.pseudos.contains(&PseudoClass::Before), "b::before kept");
        assert!(s.rules[3].declarations[0].important);
        let root = &s.rules[4].declarations;
        assert!(root[0].is_custom() && root[0].raw.as_deref() == Some("10px"));
    }

    #[test]
    fn vars_calc_and_colors() {
        let d = parse_declarations("width: calc(100% - 2*10px); color: var(--c, #fff); margin: var(--m)");
        assert_eq!(
            d[0].value,
            vec![Value::Calc(Calc {
                px: -20.0,
                pct: 100.0,
                ..Calc::default()
            })]
        );
        assert!(d[1].has_var());
        let vars = [("--c", "rgb(1 2 3 / 50%)"), ("--a", "var(--c)")];
        let look = |n: &str| vars.iter().find(|v| v.0 == n).map(|v| v.1);
        assert_eq!(substitute_vars("var(--a)", &look).as_deref(), Some("rgb(1 2 3 / 50%)"));
        assert_eq!(substitute_vars("var(--zz, 4px) solid", &look).as_deref(), Some("4px solid"));
        assert_eq!(substitute_vars("var(--zz)", &look), None);
        assert_eq!(parse_value("rgb(1 2 3 / 50%)"), Some(Value::Color(Color { r: 1, g: 2, b: 3, a: 128 })));
        assert_eq!(parse_value("hsl(0, 100%, 50%)"), Some(Value::Color(Color::rgb(255, 0, 0))));
        assert_eq!(parse_value("#0f08"), Some(Value::Color(Color { r: 0, g: 255, b: 0, a: 136 })));
        assert_eq!(parse_value("calc(1em + 1em)"), Some(Value::Calc(Calc { em: 2.0, ..Calc::default() })));
        let b = parse_declarations("border-bottom: 1px solid #a2a9b1; border-color: red");
        assert_eq!(b.len(), 7);
        assert_eq!(b[1].value, vec![Value::Keyword("solid".into())]);
        let f = parse_declarations("flex: 1 0 auto; gap: 4px 8px; list-style: none");
        assert_eq!(
            f.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["flex-grow", "flex-shrink", "flex-basis", "row-gap", "column-gap", "list-style-type"]
        );
    }
}
