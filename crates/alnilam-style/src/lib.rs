//! Alnilam Style — selector matching, cascade, inheritance and computed values.
//!
//! Output is a flat `Vec<Option<ComputedStyle>>` indexed by `NodeId`, so later stages
//! read styles with a single array lookup.
//!
//! Matching uses a **rule index**: every selector is filed under the most specific key of its subject
//! compound (id → class → tag → universal), so an element only tests the selectors that could match it.
//! Custom properties are inherited through a shared `Arc` map and `var()` is substituted per element.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::Arc;

use alnilam_css::{parse_stylesheet, Background, Color, Combinator, Compound, Declaration, MediaEnv, PseudoClass, Rule, Selector, Stylesheet, Unit, Value};
use alnilam_dom::{Document, ElementData, NodeData, NodeId};

mod grid;
pub use grid::{Breadth, GridArea, GridContainer, GridLine, GridPlacement, RepeatCount, TrackItem, TrackSize};

pub const UA_CSS: &str = r#"
html, address, blockquote, body, div, dl, dd, dt, fieldset, form, h1, h2, h3, h4, h5, h6, header, footer, nav,
main, section, article, aside, hr, ol, ul, p, pre, figure, figcaption, details, summary, legend, center, hgroup, search { display: block }
head, script, style, title, meta, link, base, template, area, datalist, param, rp, math, [hidden], input[type=hidden] { display: none }
li { display: list-item }
table { display: table; border-spacing: 2px; box-sizing: border-box }
caption { display: table-caption; text-align: center }
thead, tbody, tfoot { display: table-row-group }
tr { display: table-row }
td, th { display: table-cell; padding: 1px }
th { font-weight: bold; text-align: center }
body { margin: 8px }
h1 { font-size: 2em; margin: 0.67em 0; font-weight: bold }
h2 { font-size: 1.5em; margin: 0.83em 0; font-weight: bold }
h3 { font-size: 1.17em; margin: 1em 0; font-weight: bold }
h4 { margin: 1.33em 0; font-weight: bold }
h5 { font-size: 0.83em; margin: 1.67em 0; font-weight: bold }
h6 { font-size: 0.67em; margin: 2.33em 0; font-weight: bold }
p, blockquote, ul, ol, dl, figure, pre { margin: 1em 0 }
ul ul, ul ol, ol ul, ol ol { margin-top: 0; margin-bottom: 0 }
ul, ol { padding-inline-start: 40px }
ul { list-style-type: disc }
ol { list-style-type: decimal }
ul ul, ol ul { list-style-type: circle }
ul ul ul, ol ul ul, ul ol ul, ol ol ul { list-style-type: square }
dd { margin-inline-start: 40px }
blockquote, figure { margin-inline-start: 40px; margin-inline-end: 40px }
b, strong, th, dt { font-weight: bold }
i, em, cite, var, dfn, address { font-style: italic }
a:link { color: #0000ee; text-decoration: underline }
u, ins { text-decoration: underline }
small { font-size: smaller }
big { font-size: larger }
sub { vertical-align: sub; font-size: smaller }
sup { vertical-align: super; font-size: smaller }
code, pre, kbd, samp, tt { font-family: monospace }
pre, xmp, listing, plaintext { white-space: pre }
nobr { white-space: nowrap }
hr { margin: 0.5em 0; border: 1px inset gray }
fieldset { margin: 0 2px; padding: 0.35em 0.75em 0.625em; border: 2px groove #c0c0c0 }
input, button, select, textarea { display: inline-block; font-size: 13.33px }
input, textarea, select { border: 1px solid #767676; padding: 1px 2px; min-width: 150px; min-height: 1.2em; background-color: white }
button, input[type=submit], input[type=button] { border: 1px solid #767676; padding: 1px 6px; background-color: #efefef; min-width: 0 }
input[type=checkbox], input[type=radio] { min-width: 13px; width: 13px; height: 13px; padding: 0 }
img { vertical-align: baseline }
[dir=rtl] { direction: rtl }
[dir=ltr] { direction: ltr }
center { text-align: -webkit-center }
"#;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Display {
    Block,
    Inline,
    InlineBlock,
    None,
    ListItem,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Table,
    TableRowGroup,
    TableRow,
    TableCell,
    TableCaption,
}

impl Display {
    /// Participates in block layout (as opposed to inline-level).
    #[inline]
    pub fn is_block_level(self) -> bool {
        matches!(
            self,
            Display::Block
                | Display::ListItem
                | Display::Flex
                | Display::Grid
                | Display::Table
                | Display::TableRowGroup
                | Display::TableRow
                | Display::TableCell
                | Display::TableCaption
        )
    }
    /// Atomic inline-level box.
    #[inline]
    pub fn is_atomic_inline(self) -> bool {
        matches!(self, Display::InlineBlock | Display::InlineFlex | Display::InlineGrid)
    }
    #[inline]
    pub fn is_grid(self) -> bool {
        matches!(self, Display::Grid | Display::InlineGrid)
    }
    #[inline]
    pub fn is_flex(self) -> bool {
        matches!(self, Display::Flex | Display::InlineFlex)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextAlign {
    /// `start`: left in LTR, right in RTL (initial value)
    Start,
    End,
    Left,
    Center,
    Right,
    /// `-webkit-center` (`<center>`, `align=center`): centres inline content like `center`, and
    /// also centres block-level children that have no `auto` horizontal margins.
    WebkitCenter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalLeadingZero,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    /// Persian digits (۱، ۲، ۳)
    Persian,
    /// Arabic-Indic digits (١، ٢، ٣)
    ArabicIndic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    Nowrap,
    Pre,
    PreWrap,
    PreLine,
}

impl WhiteSpace {
    /// Spaces and tabs are preserved.
    pub fn preserves_spaces(self) -> bool {
        matches!(self, WhiteSpace::Pre | WhiteSpace::PreWrap)
    }
    /// Newlines are forced breaks.
    pub fn preserves_newlines(self) -> bool {
        matches!(self, WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine)
    }
    /// Lines may wrap at soft opportunities.
    pub fn wraps(self) -> bool {
        !matches!(self, WhiteSpace::Pre | WhiteSpace::Nowrap)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VerticalAlign {
    Baseline,
    Middle,
    Top,
    Bottom,
    TextTop,
    TextBottom,
    Sub,
    Super,
    /// Raise by this many px (positive = up).
    Length(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    /// `normal` / `stretch`: start for flexbox; stretches `auto` tracks in grid.
    Stretch,
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Stretch,
    Start,
    End,
    Center,
    Baseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

/// A 2-D `transform` as an affine matrix about the transform origin (50% 50%).
///
/// `m` is the linear part `[a, b, c, d]` (CSS `matrix(a, b, c, d, e, f)` order); `tx`/`ty` the
/// translation, whose percentages refer to the element's own border box. `cross` holds
/// translation percentages of the *other* axis that rotate/skew carry over (x += cross[0] % of
/// the height, y += cross[1] % of the width). `sx`/`sy` mirror `a`/`d` for the axis-aligned case.
/// 3-D functions and `perspective` still make a stacking context and are recorded in `unsupported`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub tx: Dim,
    pub ty: Dim,
    pub sx: f32,
    pub sy: f32,
    pub m: [f32; 4],
    pub cross: [f32; 2],
    /// perspective / 3-D functions were present (not painted).
    pub unsupported: bool,
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        tx: Dim::Px(0.0),
        ty: Dim::Px(0.0),
        sx: 1.0,
        sy: 1.0,
        m: [1.0, 0.0, 0.0, 1.0],
        cross: [0.0, 0.0],
        unsupported: false,
    };

    /// Rotation or skew present: the painter needs the general matrix path.
    pub fn is_general(&self) -> bool {
        self.m[1].abs() > 1e-6 || self.m[2].abs() > 1e-6
    }

    /// The full matrix `[a, b, c, d, e, f]` for a border box of `w`×`h`, relative to the
    /// transform origin.
    pub fn matrix(&self, w: f32, h: f32) -> [f32; 6] {
        let [a, b, c, d] = self.m;
        [
            a,
            b,
            c,
            d,
            self.tx.resolve(w) + self.cross[0] * h / 100.0,
            self.ty.resolve(h) + self.cross[1] * w / 100.0,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Float {
    None,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
}

/// A length that may be a percentage of the containing block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dim {
    Px(f32),
    Pct(f32),
    /// `calc(px + pct%)`
    Calc(f32, f32),
}

impl Dim {
    #[inline]
    pub fn resolve(self, base: f32) -> f32 {
        match self {
            Dim::Px(v) => v,
            Dim::Pct(p) => base * p / 100.0,
            Dim::Calc(px, p) => px + base * p / 100.0,
        }
    }
    /// Value when the percentage base is unknown (percentages resolve to `None`).
    #[inline]
    pub fn px(self) -> Option<f32> {
        match self {
            Dim::Px(v) => Some(v),
            Dim::Calc(v, 0.0) => Some(v),
            _ => None,
        }
    }
}

/// Inherited custom properties (`--name: value`).
pub type Vars = Arc<HashMap<Box<str>, Box<str>>>;

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: Color,
    pub background: Color,
    pub font_size: f32,
    pub bold: bool,
    pub monospace: bool,
    pub underline: bool,
    pub line_height: f32,
    pub text_align: TextAlign,
    pub direction: Direction,
    pub white_space: WhiteSpace,
    pub vertical_align: VerticalAlign,
    pub list_style: ListStyle,
    /// top, right, bottom, left
    pub margin: [f32; 4],
    pub padding: [f32; 4],
    /// Used border widths (0 where the style is `none`/`hidden`).
    pub border: [f32; 4],
    pub border_style: [BorderStyle; 4],
    /// `None` = currentColor.
    pub border_color: [Option<Color>; 4],
    border_spec: [f32; 4],
    pub width: Option<Dim>,
    pub height: Option<Dim>,
    pub min_width: Option<Dim>,
    pub max_width: Option<Dim>,
    pub min_height: Option<Dim>,
    pub max_height: Option<Dim>,
    pub box_sizing_border: bool,
    pub position: Position,
    /// top, right, bottom, left
    pub inset: [Option<Dim>; 4],
    /// `font-style: italic | oblique`
    pub italic: bool,
    /// Generated text of a `::before`/`::after` box (`content`); None = no box.
    pub content: Option<String>,
    /// `z-index` (None = auto)
    pub z_index: Option<i32>,
    pub float: Float,
    pub visible: bool,
    /// `opacity: 0` on this element or an ancestor.
    pub transparent: bool,
    /// `opacity` of this element (not inherited; the painter composites the whole subtree).
    pub opacity: f32,
    /// `transform` (`None` = none).
    pub transform: Option<Transform>,
    pub overflow_hidden: bool,
    pub flex_direction: FlexDirection,
    pub flex_wrap: bool,
    pub justify_content: Justify,
    pub align_items: Align,
    pub align_self: Option<Align>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    /// `None` = auto
    pub flex_basis: Option<Dim>,
    pub row_gap: f32,
    pub column_gap: f32,
    /// `align-content` (grid track distribution).
    pub align_content: Justify,
    /// `justify-items` (default `justify-self` of grid items).
    pub justify_items: Align,
    /// `justify-self` (None = auto).
    pub justify_self: Option<Align>,
    /// Grid container properties (`display: grid` templates); `None` = all initial.
    pub grid: Option<Arc<GridContainer>>,
    /// Grid item placement; `None` = all `auto`.
    pub grid_item: Option<Arc<GridPlacement>>,
    /// `display: contents`: the element generates no box; flex and grid containers adopt its
    /// children as their own items (elsewhere it lays out as a box-less block).
    pub display_contents: bool,
    pub order: i32,
    pub border_spacing: f32,
    pub vars: Option<Vars>,
    /// Painted through a CSS mask (unsupported): background suppressed.
    pub masked: bool,
    /// `caption-side: bottom` (inherited)
    pub caption_bottom: bool,
    /// `clear`: bit 1 = left, bit 2 = right
    pub clear: u8,
    /// `background-image` and its repeat / position / size (`None` = all initial).
    pub bg: Option<Arc<Background>>,
}

impl ComputedStyle {
    pub fn initial() -> Self {
        ComputedStyle {
            display: Display::Inline,
            color: Color::BLACK,
            background: Color::TRANSPARENT,
            font_size: 16.0,
            bold: false,
            monospace: false,
            underline: false,
            line_height: 1.2,
            text_align: TextAlign::Start,
            direction: Direction::Ltr,
            white_space: WhiteSpace::Normal,
            vertical_align: VerticalAlign::Baseline,
            list_style: ListStyle::Disc,
            margin: [0.0; 4],
            padding: [0.0; 4],
            border: [0.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [None; 4],
            border_spec: [3.0; 4],
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            box_sizing_border: false,
            position: Position::Static,
            inset: [None; 4],
            italic: false,
            content: None,
            z_index: None,
            float: Float::None,
            visible: true,
            transparent: false,
            opacity: 1.0,
            transform: None,
            overflow_hidden: false,
            flex_direction: FlexDirection::Row,
            flex_wrap: false,
            justify_content: Justify::Stretch,
            align_items: Align::Stretch,
            align_self: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: None,
            row_gap: 0.0,
            column_gap: 0.0,
            align_content: Justify::Stretch,
            justify_items: Align::Stretch,
            justify_self: None,
            grid: None,
            grid_item: None,
            display_contents: false,
            order: 0,
            border_spacing: 0.0,
            vars: None,
            masked: false,
            caption_bottom: false,
            clear: 0,
            bg: None,
        }
    }

    /// Start of a child style: inherited properties copied, the rest reset.
    pub fn inherit_from(p: &ComputedStyle) -> Self {
        ComputedStyle {
            color: p.color,
            font_size: p.font_size,
            bold: p.bold,
            italic: p.italic,
            monospace: p.monospace,
            underline: p.underline,
            line_height: p.line_height,
            text_align: p.text_align,
            direction: p.direction,
            white_space: p.white_space,
            list_style: p.list_style,
            visible: p.visible,
            transparent: p.transparent,
            border_spacing: p.border_spacing,
            caption_bottom: p.caption_bottom,
            vars: p.vars.clone(),
            ..Self::initial()
        }
    }

    /// Resolved color of border side `i`.
    #[inline]
    pub fn border_color_of(&self, i: usize) -> Color {
        self.border_color[i].unwrap_or(self.color)
    }

    /// Horizontal padding + border.
    #[inline]
    pub fn h_extra(&self) -> f32 {
        self.padding[1] + self.padding[3] + self.border[1] + self.border[3]
    }
    /// Vertical padding + border.
    #[inline]
    pub fn v_extra(&self) -> f32 {
        self.padding[0] + self.padding[2] + self.border[0] + self.border[2]
    }
    /// Out of normal flow (absolutely positioned).
    #[inline]
    pub fn out_of_flow(&self) -> bool {
        matches!(self.position, Position::Absolute | Position::Fixed)
    }
    /// Painted at all?
    #[inline]
    pub fn paints(&self) -> bool {
        self.visible && !self.transparent
    }
    /// Has a `background-image`?
    #[inline]
    pub fn has_bg_image(&self) -> bool {
        self.bg.as_ref().is_some_and(|b| b.has_image())
    }
    /// Does this element establish a stacking context (CSS 2.1 Appendix E, CSS Positioned Layout 3)?
    /// Positioned with an integer `z-index`; `fixed` and `sticky` always; `opacity < 1`; any `transform`.
    #[inline]
    pub fn stacking_context(&self) -> bool {
        (self.position != Position::Static && self.z_index.is_some())
            || matches!(self.position, Position::Fixed | Position::Sticky)
            || self.opacity < 1.0
            || self.transform.is_some()
    }
}

pub struct StyleEngine {
    sheets: Vec<Stylesheet>, // [0] = UA
    /// Viewport / user preferences that `@media` rules are evaluated against.
    pub media: MediaEnv,
    /// Element under the pointer; it and its ancestors match `:hover`.
    pub hover: Option<NodeId>,
}

impl Default for StyleEngine {
    fn default() -> Self {
        StyleEngine {
            sheets: vec![ua_sheet().clone()],
            media: MediaEnv::default(),
            hover: None,
        }
    }
}

fn ua_sheet() -> &'static Stylesheet {
    static UA: std::sync::OnceLock<Stylesheet> = std::sync::OnceLock::new();
    UA.get_or_init(|| parse_stylesheet(UA_CSS))
}

/// Computed styles: one dense entry per styled element; text nodes share their parent's entry
/// (a text node's inherited properties are exactly its parent's, and layout reads only those).
pub struct StyleMap {
    pub styles: Vec<ComputedStyle>,
    /// Per node: index into `styles`, or `u32::MAX` when the node is not rendered.
    pub slot: Vec<u32>,
}

impl StyleMap {
    #[inline]
    pub fn get(&self, id: NodeId) -> Option<&ComputedStyle> {
        let k = *self.slot.get(id.idx())?;
        self.styles.get(k as usize)
    }
}

/// FxHash-style hasher for the rule index (short string keys; DoS resistance is not needed here).
#[derive(Default, Clone, Copy)]
struct FxHasher(u64);

impl std::hash::Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut h = self.0;
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            h = (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(K);
        }
        for &b in rest {
            h = (h.rotate_left(5) ^ b as u64).wrapping_mul(K);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

type FxMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<FxHasher>>;

/// Text content of a `<style>` element.
pub fn style_text(doc: &Document, id: NodeId) -> String {
    doc.get(id)
        .children
        .iter()
        .filter_map(|&c| if let NodeData::Text(t) = &doc.get(c).data { Some(t.as_str()) } else { None })
        .collect()
}

/// Collect author `<style>` sheets from the document (no external loading).
pub fn author_sheets(doc: &Document) -> Vec<Stylesheet> {
    let mut v = Vec::new();
    for (i, n) in doc.nodes.iter().enumerate() {
        if let NodeData::Element(e) = &n.data {
            if e.name == "style" {
                v.push(parse_stylesheet(&style_text(doc, NodeId(i as u32))));
            }
        }
    }
    v
}

/// One selector of one rule, filed in the index.
#[derive(Clone, Copy)]
struct Entry {
    /// Global rule order (UA rules first).
    rule: u32,
    sel: u16,
    spec: u32,
    /// Bloom bits of tags / ids / classes the selector requires on *ancestors* (fast reject).
    anc: Bloom,
}

/// 256-bit Bloom filter over ancestor tags, ids and classes.
type Bloom = [u64; 4];

#[inline]
fn bloom_bit(kind: u8, s: &str) -> (usize, u64) {
    use std::hash::Hasher;
    let mut h = FxHasher::default();
    h.write_u8(kind);
    h.write(s.as_bytes());
    let v = h.finish();
    let bit = (v >> 32) as usize & 255;
    (bit >> 6, 1u64 << (bit & 63))
}

#[inline]
fn bloom_add(b: &mut Bloom, kind: u8, s: &str) {
    let (w, m) = bloom_bit(kind, s);
    b[w] |= m;
}

/// Ancestor requirements of a selector: compounds linked by child / descendant combinators.
fn selector_bloom(sel: &Selector) -> Bloom {
    let mut b = [0u64; 4];
    for i in 1..sel.parts.len() {
        if !matches!(sel.parts[i - 1].1, Some(Combinator::Child | Combinator::Descendant) | None) {
            continue;
        }
        let c = &sel.parts[i].0;
        if let Some(t) = &c.tag {
            bloom_add(&mut b, b't', t);
        }
        if let Some(id) = &c.id {
            bloom_add(&mut b, b'#', id);
        }
        for cl in &c.classes {
            bloom_add(&mut b, b'.', cl);
        }
    }
    b
}

/// Add an element's own tag / id / classes to a filter.
fn element_bloom(b: &mut Bloom, e: &ElementData) {
    bloom_add(b, b't', &e.name);
    if let Some(id) = e.id() {
        bloom_add(b, b'#', id);
    }
    if let Some(cls) = e.attr("class") {
        for c in cls.split_ascii_whitespace() {
            bloom_add(b, b'.', c);
        }
    }
}

#[derive(Default)]
struct RuleIndex<'s> {
    rules: Vec<(&'s Rule, bool)>, // (rule, author)
    by_id: FxMap<&'s str, Vec<Entry>>,
    by_class: FxMap<&'s str, Vec<Entry>>,
    by_tag: FxMap<&'s str, Vec<Entry>>,
    universal: Vec<Entry>,
}

impl<'s> RuleIndex<'s> {
    fn build(sheets: &'s [Stylesheet], media: &MediaEnv) -> Self {
        let mut ix = RuleIndex::default();
        for (si, sheet) in sheets.iter().enumerate() {
            for rule in &sheet.rules {
                if !rule.media.as_ref().is_none_or(|m| m.matches(media)) {
                    continue;
                }
                let r = ix.rules.len() as u32;
                ix.rules.push((rule, si > 0));
                for (k, sel) in rule.selectors.iter().enumerate() {
                    let e = Entry {
                        rule: r,
                        sel: k as u16,
                        spec: sel.specificity(),
                        anc: selector_bloom(sel),
                    };
                    let subj = &sel.parts[0].0;
                    if let Some(id) = &subj.id {
                        ix.by_id.entry(id.as_str()).or_default().push(e);
                    } else if let Some(c) = subj.classes.first() {
                        ix.by_class.entry(c.as_str()).or_default().push(e);
                    } else if let Some(t) = &subj.tag {
                        ix.by_tag.entry(t.as_str()).or_default().push(e);
                    } else {
                        ix.universal.push(e);
                    }
                }
            }
        }
        ix
    }
}

impl StyleEngine {
    pub fn add_sheet(&mut self, s: Stylesheet) {
        self.sheets.push(s);
    }

    /// Insert generated `::before` / `::after` elements (each with one empty text child) for
    /// elements some rule targets with those pseudo-elements. Call before [`Self::compute`],
    /// then [`fill_generated_content`] after it.
    pub fn generate_pseudo(&self, doc: &mut Document) {
        let sels: Vec<(&Selector, &'static str)> = self
            .sheets
            .iter()
            .flat_map(|sh| sh.rules.iter())
            .filter(|r| r.media.as_ref().is_none_or(|m| m.matches(&self.media)))
            .flat_map(|r| r.selectors.iter())
            .filter_map(|sel| pseudo_target(sel).map(|t| (sel, t)))
            .collect();
        if sels.is_empty() {
            return;
        }
        let mut todo: Vec<(NodeId, bool, bool)> = Vec::new();
        {
            let cx = MatchCx { doc, hover: self.hover };
            for i in 0..doc.nodes.len() {
                let id = NodeId(i as u32);
                let Some(e) = doc.element(id) else { continue };
                if is_pseudo(e)
                    || matches!(
                        e.name.as_str(),
                        "img" | "input" | "br" | "hr" | "svg" | "select" | "textarea" | "iframe" | "video"
                    )
                {
                    continue;
                }
                let (mut b, mut a) = (false, false);
                for &(sel, t) in &sels {
                    if (t == PSEUDO_BEFORE && !b || t == PSEUDO_AFTER && !a) && cx.matches_originating(id, e, sel) {
                        if t == PSEUDO_BEFORE {
                            b = true;
                        } else {
                            a = true;
                        }
                    }
                }
                if b || a {
                    todo.push((id, b, a));
                }
            }
        }
        for (id, b, a) in todo {
            let mk = |name: &str| {
                NodeData::Element(ElementData {
                    name: name.to_owned(),
                    attrs: Vec::new(),
                })
            };
            if b {
                let g = doc.insert_child(id, 0, mk(PSEUDO_BEFORE));
                doc.insert_child(g, 0, NodeData::Text(String::new()));
            }
            if a {
                let g = doc.insert_child(id, usize::MAX, mk(PSEUDO_AFTER));
                doc.insert_child(g, 0, NodeData::Text(String::new()));
            }
        }
    }

    pub fn compute(&self, doc: &Document) -> StyleMap {
        const NONE: u32 = u32::MAX;
        let mut styles: Vec<ComputedStyle> = Vec::with_capacity(doc.nodes.len() / 2 + 1);
        let mut slot: Vec<u32> = vec![NONE; doc.nodes.len()];
        let root_style = ComputedStyle {
            display: Display::Block,
            ..ComputedStyle::initial()
        };
        let ix = RuleIndex::build(&self.sheets, &self.media);
        let cx = MatchCx { doc, hover: self.hover };
        let env = Env {
            media: self.media,
            root_font: 16.0,
        };
        // iterative DFS (no recursion → no stack overflow on deep trees); parents are styled before children
        // (node, parent, Bloom filter of the node's ancestors)
        let mut stack: Vec<(NodeId, NodeId, Bloom)> = vec![(Document::ROOT, Document::ROOT, [0; 4])];
        let mut cands: Vec<(u32, u32)> = Vec::with_capacity(64);
        let mut matched: Vec<(bool, u32, u32, u32)> = Vec::with_capacity(64);
        let mut env = env;
        while let Some((id, parent, anc)) = stack.pop() {
            let node = doc.get(id);
            let parent_slot = slot[parent.idx()];
            let parent_style = if id == Document::ROOT {
                &root_style
            } else {
                styles.get(parent_slot as usize).unwrap_or(&root_style)
            };
            let style = match &node.data {
                NodeData::Document => root_style.clone(),
                NodeData::Element(e) => {
                    cands.clear();
                    let mut test = |list: &[Entry]| {
                        for en in list {
                            if (anc[0] & en.anc[0]) != en.anc[0]
                                || (anc[1] & en.anc[1]) != en.anc[1]
                                || (anc[2] & en.anc[2]) != en.anc[2]
                                || (anc[3] & en.anc[3]) != en.anc[3]
                            {
                                continue; // a required ancestor feature is missing
                            }
                            let (rule, _) = ix.rules[en.rule as usize];
                            if cx.matches(id, e, &rule.selectors[en.sel as usize]) {
                                cands.push((en.rule, en.spec));
                            }
                        }
                    };
                    // generated elements are found through their originating element's keys
                    let key = if is_pseudo(e) {
                        node.parent.and_then(|p| doc.element(p)).unwrap_or(e)
                    } else {
                        e
                    };
                    if let Some(i) = key.id() {
                        if let Some(l) = ix.by_id.get(i) {
                            test(l);
                        }
                    }
                    if let Some(cls) = key.attr("class") {
                        for c in cls.split_ascii_whitespace() {
                            if let Some(l) = ix.by_class.get(c) {
                                test(l);
                            }
                        }
                    }
                    if let Some(l) = ix.by_tag.get(key.name.as_str()) {
                        test(l);
                    }
                    test(&ix.universal);
                    // one entry per rule, with the highest matching specificity
                    cands.sort_unstable();
                    matched.clear();
                    let mut k = 0;
                    while k < cands.len() {
                        let r = cands[k].0;
                        let mut spec = cands[k].1;
                        while k + 1 < cands.len() && cands[k + 1].0 == r {
                            k += 1;
                            spec = spec.max(cands[k].1);
                        }
                        let (rule, author) = ix.rules[r as usize];
                        for (di, d) in rule.declarations.iter().enumerate() {
                            let w = (author as u32) << 24 | spec;
                            matched.push((d.important, w, r, di as u32));
                        }
                        k += 1;
                    }
                    matched.sort_unstable();
                    let inline = e.attr("style").map(alnilam_css::parse_declarations).unwrap_or_default();
                    // cascade order: normal (by weight/order), normal inline, important, important inline
                    let n_normal = matched.iter().take_while(|m| !m.0).count();
                    let decl = |m: &(bool, u32, u32, u32)| &ix.rules[m.2 as usize].0.declarations[m.3 as usize];
                    // presentational hints sit between UA rules and author rules
                    let n_ua = matched[..n_normal].iter().take_while(|m| m.1 >> 24 == 0).count();
                    let hint_css = presentational_hints(doc, id, e);
                    let hints = if hint_css.is_empty() {
                        Vec::new()
                    } else {
                        alnilam_css::parse_declarations(&hint_css)
                    };
                    let ordered = matched[..n_ua]
                        .iter()
                        .map(decl)
                        .chain(hints.iter())
                        .chain(matched[n_ua..n_normal].iter().map(decl))
                        .chain(inline.iter().filter(|d| !d.important))
                        .chain(matched[n_normal..].iter().map(decl))
                        .chain(inline.iter().filter(|d| d.important));
                    let mut s = ComputedStyle::inherit_from(parent_style);
                    let ordered: Vec<&Declaration> = ordered.collect();
                    // custom properties first, so var() sees this element's own definitions
                    if ordered.iter().any(|d| d.is_custom()) {
                        let mut map: HashMap<Box<str>, Box<str>> = s.vars.as_deref().cloned().unwrap_or_default();
                        for d in ordered.iter().filter(|d| d.is_custom()) {
                            if let Some(raw) = &d.raw {
                                map.insert(d.name.as_str().into(), raw.clone());
                            }
                        }
                        s.vars = Some(Arc::new(map));
                    }
                    for d in ordered {
                        if d.is_custom() {
                            continue;
                        }
                        if d.has_var() {
                            apply_with_vars(&mut s, d, parent_style, &env);
                        } else {
                            apply(&mut s, d, parent_style, &env);
                        }
                    }
                    finalize(&mut s, parent_style, e);
                    if is_pseudo(e) && s.content.is_none() {
                        s.display = Display::None;
                    }
                    if e.name == "html" {
                        env.root_font = s.font_size;
                    }
                    s
                }
                NodeData::Text(_) => {
                    slot[id.idx()] = parent_slot;
                    continue;
                }
                NodeData::Comment(_) => continue,
            };
            let display = style.display;
            slot[id.idx()] = styles.len() as u32;
            styles.push(style);
            if display == Display::None {
                continue; // subtree not rendered: skip work entirely
            }
            let mut child_anc = anc;
            if let NodeData::Element(e) = &node.data {
                element_bloom(&mut child_anc, e);
            }
            for &c in node.children.iter().rev() {
                stack.push((c, id, child_anc));
            }
        }
        StyleMap { styles, slot }
    }
}

/// HTML presentational attributes (`bgcolor`, `width`, `align`, `cellpadding`, …) as CSS text.
/// They cascade with zero specificity after the UA sheet and before every author rule
/// (HTML §15.3 "presentational hints").
fn presentational_hints(doc: &Document, id: NodeId, e: &ElementData) -> String {
    use std::fmt::Write as _;
    fn length(v: &str) -> Option<String> {
        let v = v.trim();
        let digits = v.trim_end_matches('%').trim_end_matches("px");
        let n: f32 = digits.trim().parse().ok()?;
        if !n.is_finite() || n < 0.0 {
            return None;
        }
        Some(if v.ends_with('%') { format!("{n}%") } else { format!("{n}px") })
    }
    fn table_of(doc: &Document, id: NodeId) -> Option<&ElementData> {
        let mut cur = doc.get(id).parent;
        while let Some(p) = cur {
            if let Some(el) = doc.element(p) {
                if el.name == "table" {
                    return Some(el);
                }
            }
            cur = doc.get(p).parent;
        }
        None
    }
    let mut css = String::new();
    let name = e.name.as_str();
    let cell = matches!(name, "td" | "th");
    if matches!(name, "body" | "table" | "tr" | "td" | "th" | "thead" | "tbody" | "tfoot") {
        if let Some(c) = e.attr("bgcolor") {
            let c = c.trim();
            if !c.is_empty() && !c.contains([';', '{', '}']) {
                let _ = write!(css, "background-color:{c};");
            }
        }
    }
    if name == "font" {
        if let Some(c) = e.attr("color") {
            let c = c.trim();
            if !c.is_empty() && !c.contains([';', '{', '}']) {
                let _ = write!(css, "color:{c};");
            }
        }
    }
    if matches!(name, "table" | "td" | "th" | "col" | "hr") {
        if let Some(w) = e.attr("width").and_then(length) {
            let _ = write!(css, "width:{w};");
        }
    }
    if matches!(name, "table" | "tr" | "td" | "th") {
        if let Some(h) = e.attr("height").and_then(length) {
            let _ = write!(css, "height:{h};");
        }
    }
    if let Some(a) = e.attr("align") {
        let a = a.trim().to_ascii_lowercase();
        if name == "table" || name == "hr" {
            match a.as_str() {
                "center" | "middle" => css.push_str("margin-left:auto;margin-right:auto;"),
                "left" if name == "table" => css.push_str("float:left;"),
                "right" if name == "table" => css.push_str("float:right;"),
                _ => {}
            }
        } else if matches!(
            name,
            "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ) {
            let v = match a.as_str() {
                "center" | "middle" => "-webkit-center",
                "left" => "left",
                "right" => "right",
                "justify" => "justify",
                _ => "",
            };
            if !v.is_empty() {
                let _ = write!(css, "text-align:{v};");
            }
        }
    }
    if cell || matches!(name, "tr" | "thead" | "tbody" | "tfoot") {
        // a row's valign reaches its cells (vertical-align does not inherit)
        let va = e.attr("valign").or_else(|| {
            if cell {
                doc.get(id).parent.and_then(|p| doc.element(p)).and_then(|r| r.attr("valign"))
            } else {
                None
            }
        });
        if let Some(v) = va {
            let v = v.trim().to_ascii_lowercase();
            if matches!(v.as_str(), "top" | "middle" | "bottom" | "baseline") {
                let _ = write!(css, "vertical-align:{v};");
            }
        }
    }
    if name == "table" {
        if doc.quirks {
            // quirks-mode UA rule: tables do not inherit text-align (HTML §15.3.1)
            css.push_str("text-align:start;");
        }
        if let Some(s) = e.attr("cellspacing").and_then(length) {
            if !s.ends_with('%') {
                let _ = write!(css, "border-spacing:{s};");
            }
        }
        if let Some(b) = e.attr("border").map(|b| length(b).unwrap_or_else(|| "1px".into())) {
            if !b.ends_with('%') && b != "0px" {
                let _ = write!(css, "border:{b} solid gray;");
            }
        }
    }
    if cell {
        if let Some(t) = table_of(doc, id) {
            if let Some(p) = t.attr("cellpadding").and_then(length) {
                if !p.ends_with('%') {
                    let _ = write!(css, "padding:{p};");
                }
            }
            if t.attr("border").is_some_and(|b| length(b).is_none_or(|l| l != "0px")) {
                css.push_str("border:1px solid gray;");
            }
        }
    }
    css
}

/// Put each rendered generated element's `content` text into its text child.
pub fn fill_generated_content(doc: &mut Document, styles: &StyleMap) {
    for i in 0..doc.nodes.len() {
        let id = NodeId(i as u32);
        if !doc.element(id).is_some_and(is_pseudo) {
            continue;
        }
        let Some(text) = styles.get(id).filter(|s| s.display != Display::None).and_then(|s| s.content.clone()) else {
            continue;
        };
        if let Some(&c) = doc.get(id).children.first() {
            if let NodeData::Text(t) = &mut doc.nodes[c.idx()].data {
                *t = text;
            }
        }
    }
}

/// Values computed after all declarations are applied.
fn finalize(s: &mut ComputedStyle, parent: &ComputedStyle, e: &ElementData) {
    if s.masked {
        s.background = Color::TRANSPARENT;
        s.bg = None;
    }
    for i in 0..4 {
        s.border[i] = if s.border_style[i] == BorderStyle::None { 0.0 } else { s.border_spec[i] };
    }
    if s.display_contents {
        // no box of its own
        s.margin = [0.0; 4];
        s.padding = [0.0; 4];
        s.border = [0.0; 4];
        s.background = Color::TRANSPARENT;
        s.bg = None;
        s.width = None;
        s.height = None;
        s.min_width = None;
        s.min_height = None;
        s.max_width = None;
        s.max_height = None;
        s.position = Position::Static;
        s.float = Float::None;
        s.overflow_hidden = false;
        s.opacity = 1.0;
        s.transform = None;
    }
    if s.out_of_flow() || s.float != Float::None {
        // blockification (CSS 2.1 §9.7)
        s.display = match s.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineGrid => Display::Grid,
            d => d,
        };
    }
    if parent.display.is_flex() || parent.display.is_grid() {
        // flex and grid items are blockified
        s.display = match s.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineGrid => Display::Grid,
            d => d,
        };
    }
    let _ = e;
}

/// `transform` functions → [`Transform`]. Translations and scales compose (left to right, the
/// way CSS applies them to points right to left); rotate/skew/3-D functions are flagged.
/// Returns `None` for an unparseable value (the declaration is ignored).
fn parse_transform(values: &[Value], fs: f32, env: &Env) -> Option<Transform> {
    let mut t = Transform::IDENTITY;
    let mut any = false;
    for v in values {
        let Value::Func(f) = v else { return None };
        let open = f.find('(')?;
        let name = f[..open].trim().to_ascii_lowercase();
        let inner = f.get(open + 1..f.len().saturating_sub(1))?;
        let raw: Vec<&str> = alnilam_css::split_top_level(inner, b',').iter().flat_map(|a| a.split_whitespace()).collect();
        let args: Vec<Value> = raw.iter().copied().filter_map(alnilam_css::parse_value).collect();
        let length = |i: usize| -> Option<Dim> {
            match args.get(i) {
                None => Some(Dim::Px(0.0)),
                Some(a) => dim(a, fs, env),
            }
        };
        let number = |i: usize| -> Option<f32> {
            match args.get(i)? {
                Value::Number(n) => Some(*n),
                Value::Length(n, Unit::Percent) => Some(n / 100.0),
                _ => None,
            }
        };
        // an angle in radians; a missing optional angle is 0
        let angle = |i: usize| -> Option<f32> {
            let Some(a) = raw.get(i) else { return Some(0.0) };
            parse_angle(a)
        };
        // append a matrix function: M = M · F (CSS applies functions to points right to left)
        let mul = |t: &mut Transform, f: [f32; 4]| {
            let [a, b, c, d] = t.m;
            t.m = [a * f[0] + c * f[1], b * f[0] + d * f[1], a * f[2] + c * f[3], b * f[2] + d * f[3]];
        };
        // a translation after a linear function is itself transformed by it
        let add = |t: &mut Transform, x: Dim, y: Dim| {
            let [a, b, c, d] = t.m;
            let (xp, xq) = dim_parts(x);
            let (yp, yq) = dim_parts(y);
            let (tp, tq) = dim_parts(t.tx);
            t.tx = dim_from(tp + a * xp + c * yp, tq + a * xq);
            let (tp, tq) = dim_parts(t.ty);
            t.ty = dim_from(tp + b * xp + d * yp, tq + d * yq);
            t.cross[0] += c * yq;
            t.cross[1] += b * xq;
        };
        match name.as_str() {
            "translate" | "translate3d" => {
                let x = length(0)?;
                add(&mut t, x, length(1)?);
            }
            "translatex" => add(&mut t, length(0)?, Dim::Px(0.0)),
            "translatey" => add(&mut t, Dim::Px(0.0), length(0)?),
            "scale" | "scale3d" => {
                let x = number(0)?;
                let y = if name == "scale" { number(1).unwrap_or(x) } else { number(1)? };
                mul(&mut t, [x, 0.0, 0.0, y]);
            }
            "scalex" => mul(&mut t, [number(0)?, 0.0, 0.0, 1.0]),
            "scaley" => mul(&mut t, [1.0, 0.0, 0.0, number(0)?]),
            "rotate" | "rotatez" => {
                let r = angle(0)?;
                let (sn, cs) = r.sin_cos();
                mul(&mut t, [cs, sn, -sn, cs]);
            }
            "skew" => {
                let (ax, ay) = (angle(0)?, angle(1)?);
                mul(&mut t, [1.0, ay.tan(), ax.tan(), 1.0]);
            }
            "skewx" => mul(&mut t, [1.0, 0.0, angle(0)?.tan(), 1.0]),
            "skewy" => mul(&mut t, [1.0, angle(0)?.tan(), 0.0, 1.0]),
            "matrix" => {
                let m: Vec<f32> = (0..6)
                    .map(|i| match args.get(i)? {
                        Value::Number(n) => Some(*n),
                        Value::Length(n, Unit::Px) => Some(*n),
                        _ => None,
                    })
                    .collect::<Option<Vec<f32>>>()?;
                add(&mut t, Dim::Px(m[4]), Dim::Px(m[5]));
                mul(&mut t, [m[0], m[1], m[2], m[3]]);
            }
            "rotatex" | "rotatey" | "rotate3d" | "perspective" | "matrix3d" | "translatez" | "scalez" => {
                // `rotateX(0)` and friends are the identity
                let zero = matches!(args.as_slice(), [Value::Number(n)] | [Value::Length(n, _)] if *n == 0.0)
                    || raw.first().and_then(|a| parse_angle(a)).is_some_and(|a| a == 0.0);
                if !zero {
                    t.unsupported = true;
                }
            }
            _ => return None,
        }
        any = true;
    }
    if !t.m.iter().chain(&t.cross).all(|v| v.is_finite()) {
        return None;
    }
    t.sx = t.m[0];
    t.sy = t.m[3];
    any.then_some(t)
}

/// A CSS `<angle>` in radians (`deg`, `rad`, `grad`, `turn`; a bare `0`).
fn parse_angle(a: &str) -> Option<f32> {
    let a = a.trim().to_ascii_lowercase();
    let (num, k) = if let Some(n) = a.strip_suffix("deg") {
        (n, std::f32::consts::PI / 180.0)
    } else if let Some(n) = a.strip_suffix("grad") {
        (n, std::f32::consts::PI / 200.0)
    } else if let Some(n) = a.strip_suffix("rad") {
        (n, 1.0)
    } else if let Some(n) = a.strip_suffix("turn") {
        (n, std::f32::consts::TAU)
    } else {
        (a.as_str(), 0.0)
    };
    let v: f32 = num.parse().ok()?;
    if k == 0.0 {
        return (v == 0.0).then_some(0.0);
    }
    Some(v * k)
}

/// A [`Dim`] from its px and percent parts.
fn dim_from(px: f32, pct: f32) -> Dim {
    if pct == 0.0 {
        Dim::Px(px)
    } else if px == 0.0 {
        Dim::Pct(pct)
    } else {
        Dim::Calc(px, pct)
    }
}

/// `(px, percent)` parts of a [`Dim`].
fn dim_parts(d: Dim) -> (f32, f32) {
    match d {
        Dim::Px(v) => (v, 0.0),
        Dim::Pct(p) => (0.0, p),
        Dim::Calc(v, p) => (v, p),
    }
}

/// Evaluation context for lengths.
struct Env {
    media: MediaEnv,
    root_font: f32,
}

/// Matching context: the document plus dynamic state (`:hover`).
pub struct MatchCx<'a> {
    pub doc: &'a Document,
    pub hover: Option<NodeId>,
}

impl MatchCx<'_> {
    /// Element siblings of `id` (including itself), in order.
    fn element_siblings(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let kids: &[NodeId] = match self.doc.get(id).parent {
            Some(p) => &self.doc.get(p).children,
            None => &[],
        };
        kids.iter().copied().filter(|&c| self.doc.element(c).is_some_and(|e| !is_pseudo(e)))
    }

    /// 1-based index among element siblings (optionally of the same type), and their count.
    fn position(&self, id: NodeId, same_type: Option<&str>) -> (i32, i32) {
        if self.doc.get(id).parent.is_none() {
            return (1, 1);
        }
        let (mut idx, mut count) = (0, 0);
        for c in self.element_siblings(id) {
            if same_type.is_some_and(|t| self.doc.tag(c) != Some(t)) {
                continue;
            }
            count += 1;
            if c == id {
                idx = count;
            }
        }
        (idx, count)
    }

    fn prev_element(&self, id: NodeId) -> Option<NodeId> {
        let p = self.doc.get(id).parent?;
        let kids = &self.doc.get(p).children;
        let pos = kids.iter().position(|&c| c == id)?;
        kids[..pos].iter().rev().copied().find(|&c| self.doc.element(c).is_some_and(|e| !is_pseudo(e)))
    }

    fn is_hovered(&self, id: NodeId) -> bool {
        let mut cur = self.hover;
        while let Some(h) = cur {
            if h == id {
                return true;
            }
            cur = self.doc.get(h).parent;
        }
        false
    }

    fn compound_matches(&self, id: NodeId, e: &ElementData, c: &Compound) -> bool {
        if let Some(t) = &c.tag {
            if *t != e.name {
                return false;
            }
        }
        if let Some(i) = &c.id {
            if e.id() != Some(i.as_str()) {
                return false;
            }
        }
        if !c.classes.is_empty() {
            let Some(cls) = e.attr("class") else { return false };
            if !c.classes.iter().all(|cl| cls.split_ascii_whitespace().any(|x| x == cl)) {
                return false;
            }
        }
        if !c.attrs.iter().all(|a| a.matches(e.attr(&a.name))) {
            return false;
        }
        c.pseudos.iter().all(|p| match p {
            PseudoClass::Hover => self.is_hovered(id),
            PseudoClass::Root => e.name == "html",
            PseudoClass::FirstChild => self.position(id, None).0 == 1,
            PseudoClass::LastChild => {
                let (i, n) = self.position(id, None);
                i == n
            }
            PseudoClass::OnlyChild => self.position(id, None).1 == 1,
            PseudoClass::NthChild(a, b) => PseudoClass::nth_matches(*a, *b, self.position(id, None).0),
            PseudoClass::NthLastChild(a, b) => {
                let (i, n) = self.position(id, None);
                PseudoClass::nth_matches(*a, *b, n - i + 1)
            }
            PseudoClass::FirstOfType => self.position(id, Some(&e.name)).0 == 1,
            PseudoClass::LastOfType => {
                let (i, n) = self.position(id, Some(&e.name));
                i == n
            }
            PseudoClass::OnlyOfType => self.position(id, Some(&e.name)).1 == 1,
            PseudoClass::NthOfType(a, b) => PseudoClass::nth_matches(*a, *b, self.position(id, Some(&e.name)).0),
            PseudoClass::Empty => self.doc.get(id).children.iter().all(|&c| match &self.doc.get(c).data {
                NodeData::Element(_) => false,
                NodeData::Text(t) => t.is_empty(),
                _ => true,
            }),
            PseudoClass::Link => matches!(e.name.as_str(), "a" | "area") && e.attr("href").is_some(),
            PseudoClass::Never => false,
            PseudoClass::Not(list) => !list.iter().any(|c| self.compound_matches(id, e, c)),
            PseudoClass::Is(list, _) => list.iter().any(|c| self.compound_matches(id, e, c)),
            PseudoClass::Before | PseudoClass::After => true,
        })
    }

    /// Right-to-left matching with backtracking for descendant / sibling combinators.
    pub fn matches(&self, id: NodeId, e: &ElementData, sel: &Selector) -> bool {
        match pseudo_target(sel) {
            // `x::before` matches the generated child when `x` matches its originating element
            Some(tag) => {
                if e.name != tag {
                    return false;
                }
                let Some(p) = self.doc.get(id).parent else { return false };
                let Some(pe) = self.doc.element(p) else { return false };
                self.matches_originating(p, pe, sel)
            }
            None if is_pseudo(e) => false,
            None => self.matches_originating(id, e, sel),
        }
    }

    /// Match ignoring any pseudo-element on the selector (i.e. against the originating element).
    pub fn matches_originating(&self, id: NodeId, e: &ElementData, sel: &Selector) -> bool {
        if !self.compound_matches(id, e, &sel.parts[0].0) {
            return false;
        }
        self.match_from(id, sel, 0)
    }

    fn match_from(&self, id: NodeId, sel: &Selector, i: usize) -> bool {
        if i + 1 >= sel.parts.len() {
            return true;
        }
        let comb = sel.parts[i].1.unwrap_or(Combinator::Descendant);
        let next = &sel.parts[i + 1].0;
        let test = |n: NodeId| {
            self.doc
                .element(n)
                .is_some_and(|ne| self.compound_matches(n, ne, next) && self.match_from(n, sel, i + 1))
        };
        match comb {
            Combinator::Child => self.doc.get(id).parent.is_some_and(test),
            Combinator::Descendant => {
                let mut cur = self.doc.get(id).parent;
                while let Some(p) = cur {
                    if test(p) {
                        return true;
                    }
                    cur = self.doc.get(p).parent;
                }
                false
            }
            Combinator::NextSibling => self.prev_element(id).is_some_and(test),
            Combinator::SubsequentSibling => {
                let mut cur = self.prev_element(id);
                while let Some(p) = cur {
                    if test(p) {
                        return true;
                    }
                    cur = self.prev_element(p);
                }
                false
            }
        }
    }
}

/// Convenience wrapper without dynamic state.
pub fn matches(doc: &Document, id: NodeId, e: &ElementData, sel: &Selector) -> bool {
    MatchCx { doc, hover: None }.matches(id, e, sel)
}

fn calc_dim(c: &alnilam_css::Calc, font: f32, env: &Env) -> Dim {
    let px = c.px + c.em * font + c.rem * env.root_font + c.vw * env.media.width / 100.0 + c.vh * env.media.height / 100.0;
    if c.pct == 0.0 {
        Dim::Px(px)
    } else {
        Dim::Calc(px, c.pct)
    }
}

fn dim(v: &Value, font: f32, env: &Env) -> Option<Dim> {
    match v {
        Value::Length(n, Unit::Percent) => Some(Dim::Pct(*n)),
        Value::Calc(c) => Some(calc_dim(c, font, env)),
        _ => len(v, font, None, env).map(Dim::Px),
    }
}

fn len(v: &Value, font: f32, pct_base: Option<f32>, env: &Env) -> Option<f32> {
    match v {
        Value::Length(n, Unit::Px) => Some(*n),
        Value::Length(n, Unit::Em) => Some(n * font),
        Value::Length(n, Unit::Rem) => Some(n * env.root_font),
        Value::Length(n, Unit::Vw) => Some(n * env.media.width / 100.0),
        Value::Length(n, Unit::Vh) => Some(n * env.media.height / 100.0),
        Value::Length(n, Unit::Percent) => pct_base.map(|b| b * n / 100.0),
        Value::Calc(c) => match calc_dim(c, font, env) {
            Dim::Px(p) => Some(p),
            d => pct_base.map(|b| d.resolve(b)),
        },
        Value::Number(n) if *n == 0.0 => Some(0.0),
        _ => None,
    }
}

/// Apply one background longhand (a comma-separated list of layers). A list with an item the engine
/// cannot parse is ignored as a whole, like an invalid declaration.
fn apply_background(s: &mut ComputedStyle, name: &str, values: &[Value], fs: f32, env: &Env) {
    use alnilam_css::LenPct;
    let px_of = |v: &Value| len(v, fs, None, env);
    let layers = alnilam_css::split_layers(values);
    fn all<T>(layers: &[&[Value]], f: impl Fn(&[Value]) -> Option<T>) -> Option<Vec<T>> {
        layers.iter().map(|l| f(l)).collect()
    }
    if name == "background-image" {
        let is_none = |l: &[Value]| matches!(l, [Value::Keyword(k)] if k.eq_ignore_ascii_case("none"));
        if !layers.iter().all(|l| is_none(l) || l.first().is_some_and(alnilam_css::is_supported_image)) {
            return; // an image the painter cannot draw: keep the cascaded value
        }
        let images: Vec<_> = layers.iter().map(|l| l.first().and_then(|v| alnilam_css::parse_bg_image(v, &px_of))).collect();
        if s.bg.is_none() && images.iter().all(Option::is_none) {
            return; // `none` on an element without a background layer
        }
        Arc::make_mut(s.bg.get_or_insert_with(|| Arc::new(Background::default()))).images = images;
        return;
    }
    let pos_x = |l: &[Value]| alnilam_css::parse_bg_position(&l[..l.len().min(1)], &px_of).map(|p| p.0);
    let pos_y = |l: &[Value]| -> Option<LenPct> {
        match l.first() {
            Some(Value::Keyword(k)) if k == "left" || k == "right" => None,
            Some(v @ Value::Keyword(_)) => alnilam_css::parse_bg_position(std::slice::from_ref(v), &px_of).map(|p| p.1),
            Some(v) => alnilam_css::parse_bg_position(&[Value::Keyword("center".into()), v.clone()], &px_of).map(|p| p.1),
            None => None,
        }
    };
    let b = Arc::make_mut(s.bg.get_or_insert_with(|| Arc::new(Background::default())));
    match name {
        "background-repeat" => {
            if let Some(r) = all(&layers, alnilam_css::parse_bg_repeat) {
                b.repeat = r;
            }
        }
        "background-position" => {
            if let Some(p) = all(&layers, |l| alnilam_css::parse_bg_position(l, &px_of)) {
                b.pos_x = p.iter().map(|p| p.0).collect();
                b.pos_y = p.iter().map(|p| p.1).collect();
            }
        }
        "background-position-x" => {
            if let Some(x) = all(&layers, pos_x) {
                b.pos_x = x;
            }
        }
        "background-position-y" => {
            if let Some(y) = all(&layers, pos_y) {
                b.pos_y = y;
            }
        }
        _ => {
            if let Some(sz) = all(&layers, |l| alnilam_css::parse_bg_size(l, &px_of)) {
                b.size = sz;
            }
        }
    }
}

/// Substitute `var()` references from the element's custom properties, re-parse and apply.
fn apply_with_vars(s: &mut ComputedStyle, d: &Declaration, parent: &ComputedStyle, env: &Env) {
    let Some(raw) = &d.raw else { return };
    let vars = s.vars.clone();
    let lookup = |n: &str| vars.as_ref().and_then(|m| m.get(n)).map(|v| &**v);
    let Some(text) = alnilam_css::substitute_vars(raw, &lookup) else { return };
    let mut decls = Vec::with_capacity(4);
    alnilam_css::expand_declaration(&d.name, &text, d.important, &mut decls);
    for x in &decls {
        apply(s, x, parent, env);
    }
}

fn side_index(side: &str, dir: Direction) -> Option<usize> {
    Some(match side {
        "top" => 0,
        "right" => 1,
        "bottom" => 2,
        "left" => 3,
        "inline-start" => {
            if dir == Direction::Rtl {
                1
            } else {
                3
            }
        }
        "inline-end" => {
            if dir == Direction::Rtl {
                3
            } else {
                1
            }
        }
        _ => return None,
    })
}

/// Text of a `content` value: strings and quotes concatenated; `none`/`normal` → no box.
/// Private-use code points (icon fonts we do not have) are dropped instead of drawing tofu.
fn content_text(value: &[Value]) -> Option<String> {
    let mut out = String::new();
    for v in value {
        match v {
            Value::Str(t) => out.extend(css_unescape(t).chars().filter(|c| !('\u{E000}'..='\u{F8FF}').contains(c))),
            Value::Keyword(k) => match k.as_str() {
                "none" | "normal" => return None,
                "open-quote" => out.push('\u{201C}'),
                "close-quote" => out.push('\u{201D}'),
                _ => {}
            },
            _ => {}
        }
    }
    Some(out)
}

/// Decode CSS string escapes (`\\201C`, `\\"`); a single whitespace after a hex escape is eaten.
fn css_unescape(t: &str) -> String {
    if !t.contains('\\') {
        return t.to_owned();
    }
    let mut out = String::with_capacity(t.len());
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut hex = String::new();
        while hex.len() < 6 && it.peek().is_some_and(|h| h.is_ascii_hexdigit()) {
            hex.extend(it.next());
        }
        if hex.is_empty() {
            match it.next() {
                Some('\n') | None => {}
                Some(o) => out.push(o),
            }
            continue;
        }
        if it.peek().is_some_and(|w| w.is_whitespace()) {
            it.next();
        }
        let cp = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).filter(|&c| c != '\0');
        out.push(cp.unwrap_or('\u{FFFD}'));
    }
    out
}

/// Name of the generated element a selector's pseudo-element targets, if any.
fn pseudo_target(sel: &Selector) -> Option<&'static str> {
    sel.parts.first()?.0.pseudos.iter().find_map(|p| match p {
        PseudoClass::Before => Some(PSEUDO_BEFORE),
        PseudoClass::After => Some(PSEUDO_AFTER),
        _ => None,
    })
}

/// Tag of the generated `::before` element.
pub const PSEUDO_BEFORE: &str = "::before";
/// Tag of the generated `::after` element.
pub const PSEUDO_AFTER: &str = "::after";

/// Generated (pseudo) element?
pub fn is_pseudo(e: &ElementData) -> bool {
    e.name.starts_with("::")
}

/// `justify-content` / `align-content` keyword.
fn content_kw(kw: &str) -> Option<Justify> {
    Some(match kw {
        "normal" | "stretch" => Justify::Stretch,
        "flex-start" | "start" | "left" => Justify::Start,
        "flex-end" | "end" | "right" => Justify::End,
        "center" => Justify::Center,
        "space-between" => Justify::SpaceBetween,
        "space-around" => Justify::SpaceAround,
        "space-evenly" => Justify::SpaceEvenly,
        _ => return None,
    })
}

fn align_kw(kw: &str) -> Option<Align> {
    Some(match kw {
        "stretch" | "normal" => Align::Stretch,
        "flex-start" | "start" | "self-start" | "left" => Align::Start,
        "flex-end" | "end" | "self-end" | "right" => Align::End,
        "center" => Align::Center,
        "baseline" | "first" | "last" => Align::Baseline,
        _ => return None,
    })
}

fn apply(s: &mut ComputedStyle, d: &Declaration, parent: &ComputedStyle, env: &Env) {
    let Some(v) = d.value.first() else { return };
    let kw = if let Value::Keyword(k) = v { k.as_str() } else { "" };
    if kw == "inherit" {
        match d.name.as_str() {
            "color" => s.color = parent.color,
            "direction" => s.direction = parent.direction,
            "background-color" => s.background = parent.background,
            "font-size" => s.font_size = parent.font_size,
            "font-weight" => s.bold = parent.bold,
            "line-height" => s.line_height = parent.line_height,
            "text-align" => s.text_align = parent.text_align,
            "white-space" => s.white_space = parent.white_space,
            "display" => s.display = parent.display,
            "width" => s.width = parent.width,
            "height" => s.height = parent.height,
            "visibility" => s.visible = parent.visible,
            _ => {}
        }
        return;
    }
    if kw == "initial" || kw == "unset" || kw == "revert" || kw == "revert-layer" {
        let init = ComputedStyle::initial();
        match d.name.as_str() {
            "display" if kw == "initial" => s.display = init.display,
            "color" if kw == "initial" => s.color = init.color,
            "background-color" => s.background = init.background,
            "background-image" => s.bg = None,
            "width" => s.width = None,
            "height" => s.height = None,
            "max-width" => s.max_width = None,
            "min-width" => s.min_width = None,
            "float" => s.float = Float::None,
            "position" => s.position = Position::Static,
            "z-index" => s.z_index = None,
            "opacity" => s.opacity = 1.0,
            "transform" => s.transform = None,
            _ => {}
        }
        return;
    }
    let fs = s.font_size;
    let name = d.name.as_str();
    if name.starts_with("grid-") && grid::apply_grid(s, name, &d.value, fs, env) {
        return;
    }
    match name {
        "display" => {
            let kw2 = d.value.get(1).and_then(|v| if let Value::Keyword(k) = v { Some(k.as_str()) } else { None });
            s.display_contents = kw == "contents" && kw2.is_none();
            s.display = match (kw, kw2) {
                ("block" | "flow-root" | "flow" | "-webkit-box" | "contents" | "ruby", None) => Display::Block,
                ("block", Some("flex")) | ("flex", None) | ("-webkit-flex", None) | ("-ms-flexbox", None) => Display::Flex,
                ("inline", Some("flex")) | ("inline-flex", None) | ("-webkit-inline-flex", None) => Display::InlineFlex,
                ("list-item", _) | ("block", Some("list-item")) => Display::ListItem,
                ("inline", None) | ("inline", Some("flow")) => Display::Inline,
                ("grid", None) | ("block", Some("grid")) | ("-ms-grid", None) => Display::Grid,
                ("inline-grid", None) | ("inline", Some("grid")) | ("-ms-inline-grid", None) => Display::InlineGrid,
                ("inline-block" | "inline-table", None) | ("inline", Some("flow-root")) => Display::InlineBlock,
                ("table", None) => Display::Table,
                ("table-row-group" | "table-header-group" | "table-footer-group", None) => Display::TableRowGroup,
                ("table-row", None) => Display::TableRow,
                ("table-cell", None) => Display::TableCell,
                ("table-caption", None) => Display::TableCaption,
                ("table-column" | "table-column-group", None) => Display::None,
                ("none", _) => Display::None,
                _ => s.display,
            }
        }
        "color" => match v {
            Value::Color(c) => s.color = *c,
            Value::Keyword(k) if k == "currentcolor" => s.color = parent.color,
            _ => {}
        },
        "background-color" => match v {
            Value::Color(c) => s.background = *c,
            Value::Keyword(k) if k == "currentcolor" => s.background = s.color,
            _ => {}
        },
        "background-image" | "background-repeat" | "background-position" | "background-position-x" | "background-position-y" | "background-size" => {
            apply_background(s, name, &d.value, fs, env)
        }
        "font-size" => {
            s.font_size = match (v, kw) {
                (Value::Length(n, Unit::Percent), _) => parent.font_size * n / 100.0,
                (Value::Length(n, Unit::Em), _) => parent.font_size * n,
                (Value::Calc(c), _) => match calc_dim(c, parent.font_size, env) {
                    d @ Dim::Calc(..) => d.resolve(parent.font_size),
                    d => d.resolve(0.0),
                },
                (_, "xx-small") => 9.0,
                (_, "x-small") => 10.0,
                (_, "small") => 13.0,
                (_, "medium") => 16.0,
                (_, "large") => 18.0,
                (_, "x-large") => 24.0,
                (_, "xx-large") => 32.0,
                (_, "smaller") => parent.font_size / 1.2,
                (_, "larger") => parent.font_size * 1.2,
                _ => len(v, parent.font_size, None, env).unwrap_or(s.font_size),
            }
            .max(0.0)
        }
        "font-weight" => {
            s.bold = match v {
                Value::Number(n) => *n >= 600.0,
                _ => match kw {
                    "bold" | "bolder" => true,
                    "normal" | "lighter" => false,
                    _ => s.bold,
                },
            }
        }
        "font-family" => {
            s.monospace = d.value.iter().any(|v| match v {
                Value::Keyword(k) => k == "monospace" || k.contains("mono") || k == "courier",
                Value::Str(t) => t.to_ascii_lowercase().contains("mono") || t.to_ascii_lowercase().contains("courier"),
                _ => false,
            });
        }
        "text-decoration" | "text-decoration-line" => {
            if d.value.iter().any(|v| matches!(v, Value::Keyword(k) if k == "underline")) {
                s.underline = true;
            } else if d.value.iter().any(|v| matches!(v, Value::Keyword(k) if k == "none")) {
                s.underline = false;
            }
        }
        "line-height" => {
            s.line_height = match v {
                Value::Number(n) => *n,
                Value::Length(..) | Value::Calc(_) => len(v, fs, Some(fs), env).map(|px| px / fs.max(1e-3)).unwrap_or(1.2),
                _ => 1.2,
            }
        }
        "text-align" => {
            s.text_align = match kw {
                "center" => TextAlign::Center,
                "-webkit-center" => TextAlign::WebkitCenter,
                "right" | "-webkit-right" => TextAlign::Right,
                "left" | "-webkit-left" => TextAlign::Left,
                "end" => TextAlign::End,
                "start" | "justify" => TextAlign::Start,
                _ => s.text_align,
            }
        }
        "direction" => {
            s.direction = match kw {
                "rtl" => Direction::Rtl,
                "ltr" => Direction::Ltr,
                _ => s.direction,
            }
        }
        "white-space" | "white-space-collapse" | "text-wrap-mode" => {
            s.white_space = match kw {
                "normal" | "collapse" | "wrap" => WhiteSpace::Normal,
                "nowrap" => WhiteSpace::Nowrap,
                "pre" | "preserve" => WhiteSpace::Pre,
                "pre-wrap" | "break-spaces" => WhiteSpace::PreWrap,
                "pre-line" | "preserve-breaks" => WhiteSpace::PreLine,
                _ => s.white_space,
            }
        }
        "vertical-align" => {
            s.vertical_align = match (v, kw) {
                (_, "baseline") => VerticalAlign::Baseline,
                (_, "middle") => VerticalAlign::Middle,
                (_, "top") => VerticalAlign::Top,
                (_, "bottom") => VerticalAlign::Bottom,
                (_, "text-top") => VerticalAlign::TextTop,
                (_, "text-bottom") => VerticalAlign::TextBottom,
                (_, "sub") => VerticalAlign::Sub,
                (_, "super") => VerticalAlign::Super,
                (Value::Length(n, Unit::Percent), _) => VerticalAlign::Length(n / 100.0 * fs * s.line_height),
                _ => match len(v, fs, None, env) {
                    Some(px) => VerticalAlign::Length(px),
                    None => s.vertical_align,
                },
            }
        }
        "list-style-type" => {
            s.list_style = match (v, kw) {
                (_, "none") => ListStyle::None,
                (_, "disc") => ListStyle::Disc,
                (_, "circle") => ListStyle::Circle,
                (_, "square") => ListStyle::Square,
                (_, "decimal") => ListStyle::Decimal,
                (_, "decimal-leading-zero") => ListStyle::DecimalLeadingZero,
                (_, "lower-alpha" | "lower-latin") => ListStyle::LowerAlpha,
                (_, "upper-alpha" | "upper-latin") => ListStyle::UpperAlpha,
                (_, "lower-roman") => ListStyle::LowerRoman,
                (_, "upper-roman") => ListStyle::UpperRoman,
                (_, "persian") => ListStyle::Persian,
                (_, "arabic-indic") => ListStyle::ArabicIndic,
                (Value::Str(_), _) => ListStyle::Disc,
                _ => s.list_style,
            }
        }
        "width" => s.width = dim(v, fs, env),
        "height" => s.height = dim(v, fs, env),
        "min-width" => s.min_width = dim(v, fs, env),
        "max-width" => s.max_width = dim(v, fs, env),
        "min-height" => s.min_height = dim(v, fs, env),
        "max-height" => s.max_height = dim(v, fs, env),
        "box-sizing" => s.box_sizing_border = kw == "border-box",
        "position" => {
            s.position = match kw {
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" | "-webkit-sticky" => Position::Sticky,
                "static" => Position::Static,
                _ => s.position,
            }
        }
        "font-style" => s.italic = matches!(kw, "italic" | "oblique"),
        "content" => s.content = content_text(&d.value),
        "z-index" => {
            s.z_index = match v {
                Value::Number(z) if z.fract() == 0.0 => Some(*z as i32),
                Value::Keyword(k) if k == "auto" => None,
                _ => s.z_index,
            }
        }
        "top" | "right" | "bottom" | "left" => {
            if let Some(i) = side_index(name, s.direction) {
                s.inset[i] = if kw == "auto" { None } else { dim(v, fs, env) };
            }
        }
        "float" => {
            s.float = match kw {
                "left" => Float::Left,
                "right" => Float::Right,
                "inline-start" => {
                    if s.direction == Direction::Rtl {
                        Float::Right
                    } else {
                        Float::Left
                    }
                }
                "inline-end" => {
                    if s.direction == Direction::Rtl {
                        Float::Left
                    } else {
                        Float::Right
                    }
                }
                "none" => Float::None,
                _ => s.float,
            }
        }
        "visibility" => {
            s.visible = match kw {
                "hidden" | "collapse" => false,
                "visible" => true,
                _ => s.visible,
            }
        }
        "opacity" => {
            let o = match v {
                Value::Number(n) => Some(*n),
                Value::Length(n, Unit::Percent) => Some(n / 100.0),
                _ => None,
            };
            if let Some(o) = o.filter(|o| o.is_finite()) {
                let o = o.clamp(0.0, 1.0);
                s.opacity = o;
                if o < 0.05 {
                    s.transparent = true;
                }
            }
        }
        "transform" => {
            s.transform = if kw == "none" {
                None
            } else {
                parse_transform(&d.value, fs, env).or(s.transform)
            };
        }
        "overflow-x" | "overflow-y" => {
            if matches!(kw, "hidden" | "clip" | "auto" | "scroll") {
                s.overflow_hidden = true;
            }
        }
        "clip" | "clip-path" => {
            // `clip: rect(0 0 0 0)` / `clip-path: inset(50%)` — the visually-hidden pattern
            if let Value::Func(f) = v {
                let f = f.replace(' ', "");
                if f.starts_with("rect(0") || f.starts_with("rect(1px,1px,1px,1px") || f.starts_with("inset(50%") || f.starts_with("rect(1px1px1px1px") {
                    s.transparent = true;
                }
            }
        }
        "mask" | "mask-image" | "-webkit-mask" | "-webkit-mask-image" => {
            // masks are not supported: an element painted through an icon mask would show as a solid
            // block of its background colour, so its background is suppressed instead
            if d.value
                .iter()
                .any(|v| matches!(v, Value::Func(f) if f.starts_with("url(") || f.contains("gradient(")))
            {
                s.masked = true;
            }
        }
        "flex-direction" => {
            s.flex_direction = match kw {
                "row" => FlexDirection::Row,
                "row-reverse" => FlexDirection::RowReverse,
                "column" => FlexDirection::Column,
                "column-reverse" => FlexDirection::ColumnReverse,
                _ => s.flex_direction,
            }
        }
        "flex-wrap" => s.flex_wrap = matches!(kw, "wrap" | "wrap-reverse"),
        "justify-content" => s.justify_content = content_kw(kw).unwrap_or(s.justify_content),
        "align-content" => s.align_content = content_kw(kw).unwrap_or(s.align_content),
        "justify-items" => {
            if let Some(a) = d.value.iter().find_map(|v| if let Value::Keyword(k) = v { align_kw(k) } else { None }) {
                s.justify_items = a
            }
        }
        "justify-self" => s.justify_self = if kw == "auto" { None } else { align_kw(kw).or(s.justify_self) },
        "align-items" => {
            if let Some(a) = align_kw(kw) {
                s.align_items = a
            }
        }
        "align-self" => s.align_self = if kw == "auto" { None } else { align_kw(kw).or(s.align_self) },
        "flex-grow" => {
            if let Value::Number(n) = v {
                s.flex_grow = n.max(0.0)
            }
        }
        "flex-shrink" => {
            if let Value::Number(n) = v {
                s.flex_shrink = n.max(0.0)
            }
        }
        "flex-basis" => s.flex_basis = if matches!(kw, "auto" | "content") { None } else { dim(v, fs, env) },
        "row-gap" | "grid-row-gap" => s.row_gap = len(v, fs, None, env).unwrap_or(0.0),
        "column-gap" | "grid-column-gap" => s.column_gap = len(v, fs, None, env).unwrap_or(0.0),
        "order" => {
            if let Value::Number(n) = v {
                s.order = *n as i32
            }
        }
        "clear" => {
            s.clear = match kw {
                "left" => 1,
                "right" => 2,
                "both" => 3,
                "inline-start" => {
                    if s.direction == Direction::Rtl {
                        2
                    } else {
                        1
                    }
                }
                "inline-end" => {
                    if s.direction == Direction::Rtl {
                        1
                    } else {
                        2
                    }
                }
                _ => 0,
            }
        }
        "caption-side" => s.caption_bottom = kw == "bottom",
        "border-spacing" => s.border_spacing = len(v, fs, None, env).unwrap_or(s.border_spacing),
        "border-collapse" => {
            if kw == "collapse" {
                s.border_spacing = 0.0;
            }
        }
        n if n.starts_with("border-") && (n.ends_with("-width") || n.ends_with("-style") || n.ends_with("-color")) => {
            let side = &n[7..n.len() - 6];
            let Some(i) = side_index(side, s.direction) else { return };
            match &n[n.len() - 5..] {
                "width" => {
                    s.border_spec[i] = match kw {
                        "thin" => 1.0,
                        "medium" => 3.0,
                        "thick" => 5.0,
                        _ => len(v, fs, None, env).unwrap_or(s.border_spec[i]).max(0.0),
                    }
                }
                "style" => {
                    s.border_style[i] = match kw {
                        "none" | "hidden" => BorderStyle::None,
                        "dashed" => BorderStyle::Dashed,
                        "dotted" => BorderStyle::Dotted,
                        "double" => BorderStyle::Double,
                        _ => BorderStyle::Solid,
                    }
                }
                _ => {
                    s.border_color[i] = match v {
                        Value::Color(c) => Some(*c),
                        _ => None,
                    }
                }
            }
        }
        n if n.starts_with("margin-") || n.starts_with("padding-") => {
            let Some((prop, side)) = n.split_once('-') else { return };
            let Some(i) = side_index(side, s.direction) else { return };
            let val = if kw == "auto" {
                f32::NAN
            } else {
                // percentages of the containing block width are not known here; treated as 0
                len(v, fs, None, env).unwrap_or(0.0)
            };
            if prop == "margin" {
                s.margin[i] = val
            } else if !val.is_nan() {
                s.padding[i] = val.max(0.0)
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(html: &str) -> (Document, StyleMap) {
        let doc = Document::parse(html);
        let mut eng = StyleEngine::default();
        for s in author_sheets(&doc) {
            eng.add_sheet(s);
        }
        let m = eng.compute(&doc);
        (doc, m)
    }

    #[test]
    fn cascade_specificity_and_inherit() {
        let (d, m) = styled("<style>p{color:red} .x{color:blue} div p{font-size:2em}</style><div><p class=x>hi</p></div>");
        let p = d.find("p").unwrap();
        let s = m.get(p).unwrap();
        assert_eq!(s.color, Color::rgb(0, 0, 255));
        assert_eq!(s.font_size, 32.0);
        assert_eq!(s.display, Display::Block);
        let text = d.get(p).children[0];
        assert_eq!(m.get(text).unwrap().color, Color::rgb(0, 0, 255));
    }

    #[test]
    fn rotate_skew_and_matrix_compose() {
        let (d, m) = styled(
            "<div id=a style='transform: rotate(0.25turn) translate(10px, 0)'></div>\
             <div id=b style='transform: skewX(45deg)'></div>\
             <div id=c style='transform: matrix(1, 0.5, -0.5, 1, 3, 4)'></div>\
             <div id=d style='transform: rotate(90deg) translateY(50%)'></div>\
             <div id=e style='transform: rotate(12furlongs)'></div>",
        );
        let tf = |id: &str| {
            let n = (0..d.nodes.len() as u32)
                .map(NodeId)
                .find(|&n| d.element(n).and_then(|e| e.id()) == Some(id))
                .unwrap_or_else(|| panic!("#{id}"));
            m.get(n).and_then(|s| s.transform)
        };
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let a = tf("a").unwrap_or_else(|| panic!("a"));
        // the translate is rotated: (10, 0) → (0, 10)
        let [_, _, _, _, e, f] = a.matrix(100.0, 50.0);
        assert!(near(e, 0.0) && near(f, 10.0), "{e} {f}");
        let b = tf("b").unwrap_or_else(|| panic!("b"));
        assert!(near(b.m[2], 1.0) && near(b.m[1], 0.0) && b.is_general());
        let c = tf("c").unwrap_or_else(|| panic!("c"));
        assert_eq!(c.matrix(10.0, 10.0), [1.0, 0.5, -0.5, 1.0, 3.0, 4.0]);
        // translateY(50%) of the height, rotated onto the x axis
        let dd = tf("d").unwrap_or_else(|| panic!("d"));
        let [_, _, _, _, e, f] = dd.matrix(100.0, 40.0);
        assert!(near(e, -20.0) && near(f, 0.0), "{e} {f}");
        assert!(tf("e").is_none(), "bad angle ignores the declaration");
    }

    #[test]
    fn opacity_transform_and_stacking_context() {
        let (d, m) = styled(
            "<div id=a style='opacity:40%'><p id=b>x</p></div>\
             <div id=c style='transform: translateX(-50%) scale(1.5) translate(4px, 2em)'></div>\
             <div id=e style='transform: rotate(45deg)'></div><div id=f style='transform: none'></div>\
             <div id=g style='position:relative'></div><div id=h style='position:absolute;z-index:0'></div>\
             <div id=i style='position:sticky'></div><div id=j style='transform: bogus(1)'></div>",
        );
        let st = |id: &str| {
            let n = (0..d.nodes.len() as u32)
                .map(NodeId)
                .find(|&n| d.element(n).and_then(|e| e.id()) == Some(id))
                .unwrap_or_else(|| panic!("#{id}"));
            m.get(n).cloned().unwrap_or_else(|| panic!("style #{id}"))
        };
        assert!((st("a").opacity - 0.4).abs() < 1e-6);
        assert_eq!(st("b").opacity, 1.0, "opacity is not inherited");
        let t = st("c").transform.unwrap_or_else(|| panic!("transform"));
        // the later translate is scaled by the earlier scale
        assert_eq!((t.tx, t.ty, t.sx, t.sy), (Dim::Calc(6.0, -50.0), Dim::Px(48.0), 1.5, 1.5));
        assert!(!t.unsupported);
        let e = st("e").transform.unwrap_or_else(|| panic!("rotate"));
        assert!(!e.unsupported && e.is_general());
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!(e.m.iter().zip([h, h, -h, h]).all(|(a, b)| (a - b).abs() < 1e-5), "{:?}", e.m);
        assert!(st("f").transform.is_none());
        assert!(st("j").transform.is_none(), "invalid value ignored");
        for (id, ctx) in [
            ("a", true),
            ("b", false),
            ("c", true),
            ("e", true),
            ("f", false),
            ("g", false),
            ("h", true),
            ("i", true),
        ] {
            assert_eq!(st(id).stacking_context(), ctx, "#{id}");
        }
    }

    #[test]
    fn inline_and_important() {
        let (d, m) = styled("<style>p{color:red!important}</style><p style='color:blue;margin:0 auto'>x</p>");
        let s = m.get(d.find("p").unwrap()).unwrap();
        assert_eq!(s.color, Color::rgb(255, 0, 0));
        assert!(s.margin[1].is_nan());
    }

    #[test]
    fn background_layer_lists_cascade() {
        use alnilam_css::{BgImage, BgSize, LenPct};
        let (d, m) = styled(
            "<style>p{background:url(a.png) no-repeat right top, linear-gradient(red, blue) 0 0 / 10px 20px, #abc}\
             p{background-position-x:5px, 50%} i{background-image:url(a.png), image-set(url(b.png) 1x)}</style><p>x<i>y</i>",
        );
        let s = m.get(d.find("p").unwrap()).unwrap();
        assert_eq!(s.background, Color::rgb(0xaa, 0xbb, 0xcc));
        let bg = s.bg.as_ref().unwrap();
        let layers = bg.layers();
        assert_eq!(layers.len(), 2);
        assert!(matches!(layers[0].image, Some(BgImage::Url(_))) && !layers[0].repeat_x);
        assert!(matches!(layers[1].image, Some(BgImage::Linear(_))));
        assert_eq!(layers[1].size, BgSize::Explicit(Some(LenPct::px(10.0)), Some(LenPct::px(20.0))));
        assert_eq!(
            (layers[0].pos_x, layers[1].pos_x),
            (LenPct::px(5.0), LenPct::pct(50.0)),
            "position-x list overrides per layer"
        );
        assert_eq!(layers[0].pos_y, LenPct::pct(0.0));
        assert!(
            !m.get(d.find("i").unwrap()).unwrap().has_bg_image(),
            "a list with an unsupported image is ignored"
        );
    }

    #[test]
    fn presentational_hints_between_ua_and_author() {
        let html = "<style>.c{background-color:blue}</style>\
            <table width=85% cellpadding=3 cellspacing=0 bgcolor='#ff6600' align=center>\
            <tr valign=top><td width=18 align=right>a</td><td class=c bgcolor=red height=10>b</td></tr></table>";
        let (d, m) = styled(html);
        let t = m.get(d.find("table").unwrap()).unwrap();
        assert_eq!(t.background, Color::rgb(255, 102, 0));
        assert_eq!(t.border_spacing, 0.0);
        assert_eq!(t.width.map(|w| w.resolve(1000.0)), Some(850.0));
        assert!(t.margin[1].is_nan() && t.margin[3].is_nan(), "align=center centres the table");
        let a = m.get(d.find("td").unwrap()).unwrap();
        assert_eq!(a.width.map(|w| w.resolve(1000.0)), Some(18.0));
        assert_eq!(a.padding, [3.0; 4], "cellpadding beats the UA cell padding");
        assert_eq!(a.text_align, TextAlign::Right);
        assert_eq!(a.vertical_align, VerticalAlign::Top, "row valign reaches the cell");
        let td = d.find("td").unwrap();
        let tr = d.get(td).parent.unwrap();
        let b = m.get(d.get(tr).children[1]).unwrap();
        assert_eq!(b.background, Color::rgb(0, 0, 255), "author CSS beats bgcolor");
        assert_eq!(b.height.and_then(|h| h.px()), Some(10.0));
        // quirks mode (no doctype): tables do not inherit text-align from <center>
        let (d, m) = styled("<center><table><tr><td>x</td></tr></table></center>");
        assert_eq!(m.get(d.find("td").unwrap()).unwrap().text_align, TextAlign::Start);
        let (d, m) = styled("<!DOCTYPE html><center><table><tr><td>x</td></tr></table></center>");
        assert_ne!(m.get(d.find("td").unwrap()).unwrap().text_align, TextAlign::Start);
    }

    #[test]
    fn display_none_skips_subtree() {
        let (d, m) = styled("<p>a</p><div style='display:none'><span>z</span></div>");
        assert!(m.get(d.find("span").unwrap()).is_none());
    }

    #[test]
    fn structural_attr_hover_media() {
        let html = r#"<style>
            li:first-child{color:red} li:last-child{color:blue} li:nth-child(2){font-size:20px}
            a[href$=".pdf"]{color:green} a[rel~=me]{font-weight:bold} [data-x]{line-height:2}
            p:hover{color:orange}
            @media (max-width: 500px){ ul{padding-left:0} }
            @media (prefers-color-scheme: dark){ body{background:black} }
        </style><ul><li>a<li>b<li>c</ul><a href="x.pdf" rel="me friend" data-x>f</a><p><span>h</span></p>"#;
        let doc = Document::parse(html);
        let mut eng = StyleEngine::default();
        for s in author_sheets(&doc) {
            eng.add_sheet(s);
        }
        let lis: Vec<NodeId> = (0..doc.nodes.len() as u32).map(NodeId).filter(|&n| doc.tag(n) == Some("li")).collect();
        let span = doc.find("span").unwrap();
        eng.hover = Some(span);
        eng.media = MediaEnv {
            width: 400.0,
            dark: true,
            ..MediaEnv::default()
        };
        let m = eng.compute(&doc);
        assert_eq!(m.get(lis[0]).unwrap().color, Color::rgb(255, 0, 0));
        assert_eq!(m.get(lis[2]).unwrap().color, Color::rgb(0, 0, 255));
        assert_eq!(m.get(lis[1]).unwrap().font_size, 20.0);
        let a = m.get(doc.find("a").unwrap()).unwrap();
        assert_eq!(a.color, Color::rgb(0, 128, 0));
        assert!(a.bold);
        assert_eq!(a.line_height, 2.0);
        assert_eq!(
            m.get(doc.find("p").unwrap()).unwrap().color,
            Color::rgb(255, 165, 0),
            "ancestor of hovered matches :hover"
        );
        assert_eq!(m.get(doc.find("ul").unwrap()).unwrap().padding[3], 0.0);
        assert_eq!(m.get(doc.find("body").unwrap()).unwrap().background, Color::BLACK);
        // light + wide: media rules off, no hover
        eng.hover = None;
        eng.media = MediaEnv {
            width: 900.0,
            dark: false,
            ..MediaEnv::default()
        };
        let m = eng.compute(&doc);
        assert_eq!(m.get(doc.find("ul").unwrap()).unwrap().padding[3], 40.0);
        assert_eq!(m.get(doc.find("p").unwrap()).unwrap().color, Color::BLACK);
        assert_eq!(m.get(doc.find("body").unwrap()).unwrap().background, Color::TRANSPARENT);
    }

    #[test]
    fn dir_attribute_and_min_max() {
        let (d, m) = styled("<style>div{max-width:50%;min-height:10px}</style><div dir=rtl><p>x</p></div>");
        let p = m.get(d.find("p").unwrap()).unwrap();
        assert_eq!(p.direction, Direction::Rtl);
        let div = m.get(d.find("div").unwrap()).unwrap();
        assert_eq!(div.max_width, Some(Dim::Pct(50.0)));
        assert_eq!(div.min_height, Some(Dim::Px(10.0)));
    }

    #[test]
    fn child_combinator() {
        let (d, m) = styled("<style>div>b{color:red}</style><div><i><b>x</b></i></div>");
        assert_eq!(m.get(d.find("b").unwrap()).unwrap().color, Color::BLACK);
    }

    #[test]
    fn siblings_not_vars_and_lists() {
        let (d, m) = styled(
            r#"<style>
            :root { --accent: #ff0000; --pad: 6px }
            h2 + p { color: var(--accent) }
            h2 ~ p { font-size: 20px }
            p:not(.x, #y) { line-height: 2 }
            div { padding: var(--pad) var(--nope, 3px); border-bottom: 2px solid; border-top-color: blue }
            span { border: 1px dotted green; display: flex }
            .z { display: flex } .z > b { margin-inline-start: 4px }
            ol.p { list-style: persian inside }
            </style><h2>t</h2><p id=a>1</p><p class=x>2</p><div>d</div><span>s</span><ol class=p><li>i</li></ol><div class=z dir=rtl><b>b</b></div>"#,
        );
        let ps: Vec<NodeId> = (0..d.nodes.len() as u32).map(NodeId).filter(|&n| d.tag(n) == Some("p")).collect();
        let p0 = m.get(ps[0]).unwrap();
        let p1 = m.get(ps[1]).unwrap();
        assert_eq!(p0.color, Color::rgb(255, 0, 0), "adjacent sibling + var()");
        assert_eq!(p1.color, Color::BLACK);
        assert_eq!((p0.font_size, p1.font_size), (20.0, 20.0), "general sibling");
        assert_eq!((p0.line_height, p1.line_height), (2.0, 1.2), ":not(.x, #y)");
        let div = m.get(d.find("div").unwrap()).unwrap();
        assert_eq!(div.padding, [6.0, 3.0, 6.0, 3.0], "var() with fallback");
        assert_eq!(div.border, [0.0, 0.0, 2.0, 0.0], "border-style none → width 0");
        assert_eq!(div.border_color_of(2), Color::BLACK, "currentColor");
        let span = m.get(d.find("span").unwrap()).unwrap();
        assert_eq!(span.border, [1.0; 4]);
        assert_eq!(span.display, Display::Flex);
        let li = m.get(d.find("li").unwrap()).unwrap();
        assert_eq!((li.display, li.list_style), (Display::ListItem, ListStyle::Persian));
        let b = m.get(d.find("b").unwrap()).unwrap();
        assert_eq!(b.display, Display::Block, "flex items are blockified");
        assert_eq!(b.margin[1], 4.0, "margin-inline-start maps to right in RTL");
    }

    #[test]
    fn rule_index_keeps_cascade_order() {
        // same specificity: later rule wins even when filed in different buckets
        let (d, m) = styled("<style>.a{color:red} p{color:blue} p.a{font-size:10px} .a{font-size:12px} #i{color:green} *{line-height:3}</style><p class=a>x</p><p id=i class=a>y</p>");
        let ps: Vec<NodeId> = (0..d.nodes.len() as u32).map(NodeId).filter(|&n| d.tag(n) == Some("p")).collect();
        let a = m.get(ps[0]).unwrap();
        assert_eq!(a.color, Color::rgb(255, 0, 0), ".a beats p by specificity");
        assert_eq!(a.font_size, 10.0, "p.a beats .a");
        assert_eq!(a.line_height, 3.0);
        assert_eq!(m.get(ps[1]).unwrap().color, Color::rgb(0, 128, 0));
    }

    #[test]
    fn ancestor_bloom_never_rejects_a_match() {
        let (d, m) = styled(
            "<style>.x + p b{color:red} div.outer > p i{color:blue} #top .deep u{color:green} .nope u{font-size:40px}</style><div id=top class=outer><span class=x>s</span><p><b>b</b><i>i</i><span class=deep><u>u</u></span></p></div>",
        );
        let c = |t: &str| m.get(d.find(t).unwrap()).unwrap().color;
        assert_eq!(c("b"), Color::rgb(255, 0, 0), "sibling compound is not an ancestor requirement");
        assert_eq!(c("i"), Color::rgb(0, 0, 255));
        assert_eq!(c("u"), Color::rgb(0, 128, 0));
        assert_eq!(m.get(d.find("u").unwrap()).unwrap().font_size, 16.0, "missing ancestor class rejected");
    }

    #[test]
    fn before_after_generated_content() {
        let mut d = Document::parse("<style>p.q::before{content:\"\\00AB\" ;color:#ff0000} p:after{content:'!' ' end'} li::before{content:none} p::marker{content:'x'}</style><p class=q>hi</p><p>yo</p><ul><li>a</li></ul>");
        let mut e = StyleEngine::default();
        e.add_sheet(parse_stylesheet(&style_text(&d, d.find("style").expect("style"))));
        e.generate_pseudo(&mut d);
        let m = e.compute(&d);
        fill_generated_content(&mut d, &m);
        let p = d.find("p").expect("p");
        let kids = &d.get(p).children;
        let first = kids[0];
        assert_eq!(d.tag(first), Some(PSEUDO_BEFORE));
        assert_eq!(m.get(first).map(|s| s.color), Some(Color::rgb(255, 0, 0)));
        let mut t = String::new();
        d.text_content(p, &mut t);
        assert_eq!(t.replace('\n', ""), "\u{AB}hi! end");
        assert_eq!(css_unescape("\\201C x\\\"\\41"), "\u{201C}x\"A");
        // li::before { content: none } → no box; :first-child still sees the real first child
        let li = d.find("li").expect("li");
        let gen = d.get(li).children[0];
        assert_eq!(m.get(gen).map(|s| s.display), Some(Display::None));
    }
}
