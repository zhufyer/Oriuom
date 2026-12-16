//! Computed values for CSS Grid Layout (level 1): track lists, `repeat()`, `minmax()`,
//! `fit-content()`, named areas and line-based item placement.
//!
//! Container properties live behind an `Arc` ([`GridContainer`]) and item placement behind another
//! ([`GridPlacement`]), so the common non-grid element pays one pointer per group and cloning a
//! style stays cheap.

use std::sync::Arc;

use alnilam_css::{Unit, Value};

use crate::{dim, ComputedStyle, Dim, Env};

/// One end of a track's sizing function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Breadth {
    /// `<length-percentage>`
    Fixed(Dim),
    /// `<flex>` (`1fr`); only valid as a maximum.
    Fr(f32),
    Auto,
    MinContent,
    MaxContent,
}

impl Breadth {
    #[inline]
    pub fn is_intrinsic(self) -> bool {
        matches!(self, Breadth::Auto | Breadth::MinContent | Breadth::MaxContent)
    }
}

/// A track sizing function: `minmax(min, max)`; plain sizes set both ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackSize {
    pub min: Breadth,
    pub max: Breadth,
    /// `fit-content(limit)`: behaves as `minmax(auto, max-content)` clamped to `limit`.
    pub fit_content: Option<Dim>,
}

impl TrackSize {
    pub const AUTO: TrackSize = TrackSize {
        min: Breadth::Auto,
        max: Breadth::Auto,
        fit_content: None,
    };
    /// Flexible track (`fr` maximum)?
    #[inline]
    pub fn flex(&self) -> Option<f32> {
        match self.max {
            Breadth::Fr(f) => Some(f),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatCount {
    Count(u16),
    AutoFill,
    AutoFit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TrackItem {
    Single(TrackSize),
    Repeat(RepeatCount, Vec<TrackSize>),
    /// `[name …]`: names of the grid line at this position.
    Names(Vec<Box<str>>),
}

/// A named area from `grid-template-areas`, as 0-based line indices (`end` exclusive).
#[derive(Debug, Clone, PartialEq)]
pub struct GridArea {
    pub name: Box<str>,
    pub row_start: u16,
    pub row_end: u16,
    pub col_start: u16,
    pub col_end: u16,
}

/// Grid container properties.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridContainer {
    pub columns: Vec<TrackItem>,
    pub rows: Vec<TrackItem>,
    /// Empty = `auto`.
    pub auto_columns: Vec<TrackSize>,
    pub auto_rows: Vec<TrackSize>,
    pub areas: Vec<GridArea>,
    /// Size of the explicit grid implied by `grid-template-areas`.
    pub area_rows: u16,
    pub area_cols: u16,
    /// `grid-auto-flow: column`
    pub flow_column: bool,
    /// `grid-auto-flow: … dense`
    pub dense: bool,
}

/// One of the four placement properties (`grid-row-start` …).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum GridLine {
    #[default]
    Auto,
    /// 1-based line number; negative counts from the end of the explicit grid.
    Line(i32),
    Span(u32),
    /// Named area (or `name-start` / `name-end` line of one).
    Name(Box<str>),
}

/// Item placement: `grid-row-start`, `grid-row-end`, `grid-column-start`, `grid-column-end`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridPlacement {
    pub row_start: GridLine,
    pub row_end: GridLine,
    pub col_start: GridLine,
    pub col_end: GridLine,
}

fn container(s: &mut ComputedStyle) -> &mut GridContainer {
    Arc::make_mut(s.grid.get_or_insert_with(Default::default))
}

fn placement(s: &mut ComputedStyle) -> &mut GridPlacement {
    Arc::make_mut(s.grid_item.get_or_insert_with(Default::default))
}

fn breadth(v: &Value, fs: f32, env: &Env) -> Option<Breadth> {
    match v {
        Value::Length(n, Unit::Fr) => (*n >= 0.0).then_some(Breadth::Fr(*n)),
        Value::Keyword(k) => match k.as_str() {
            "auto" => Some(Breadth::Auto),
            "min-content" => Some(Breadth::MinContent),
            "max-content" => Some(Breadth::MaxContent),
            _ => None,
        },
        v => dim(v, fs, env).map(Breadth::Fixed),
    }
}

/// Function name and argument list of a `Value::Func` (`minmax(10px, 1fr)` → `("minmax", [..])`).
fn func(v: &Value) -> Option<(String, Vec<Value>)> {
    let Value::Func(f) = v else { return None };
    let open = f.find('(')?;
    let inner = f.get(open + 1..f.len().checked_sub(1)?)?;
    Some((f[..open].to_ascii_lowercase(), alnilam_css::parse_values(inner)))
}

fn track_size(v: &Value, fs: f32, env: &Env) -> Option<TrackSize> {
    if let Some((name, args)) = func(v) {
        return match (name.as_str(), args.as_slice()) {
            ("minmax", [a, b]) => {
                let min = breadth(a, fs, env)?;
                let max = breadth(b, fs, env)?;
                // a flexible minimum is invalid
                (!matches!(min, Breadth::Fr(_))).then_some(TrackSize { min, max, fit_content: None })
            }
            ("fit-content", [a]) => Some(TrackSize {
                min: Breadth::Auto,
                max: Breadth::MaxContent,
                fit_content: Some(dim(a, fs, env)?),
            }),
            _ => None,
        };
    }
    let b = breadth(v, fs, env)?;
    Some(match b {
        // `1fr` is `minmax(auto, 1fr)`
        Breadth::Fr(_) => TrackSize {
            min: Breadth::Auto,
            max: b,
            fit_content: None,
        },
        b => TrackSize {
            min: b,
            max: b,
            fit_content: None,
        },
    })
}

/// Drop `[line-name]` groups (used inside `repeat()`, where line names are not supported yet).
fn without_line_names(values: &[Value]) -> Vec<&Value> {
    let mut out = Vec::with_capacity(values.len());
    let mut in_names = false;
    for v in values {
        if let Value::Keyword(k) = v {
            if k.starts_with('[') {
                in_names = !k.ends_with(']');
                continue;
            }
            if in_names {
                in_names = !k.ends_with(']');
                continue;
            }
        }
        out.push(v);
    }
    out
}

/// `<track-list>` / `<auto-track-list>`; `None` when invalid (the declaration is then ignored).
pub(crate) fn track_list(values: &[Value], fs: f32, env: &Env) -> Option<Vec<TrackItem>> {
    if matches!(values, [Value::Keyword(k)] if k == "none") {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut auto_repeats = 0;
    let mut names: Option<Vec<Box<str>>> = None;
    for v in values {
        if let Value::Keyword(k) = v {
            let opens = k.starts_with('[');
            if opens || names.is_some() {
                let group = names.get_or_insert_with(Vec::new);
                let word = k.trim_start_matches('[').trim_end_matches(']');
                if !word.is_empty() {
                    group.push(word.into());
                }
                if k.ends_with(']') {
                    if let Some(g) = names.take() {
                        out.push(TrackItem::Names(g));
                    }
                }
                continue;
            }
        }
        if let Some((name, args)) = func(v) {
            if name == "repeat" {
                let (count, rest) = args.split_first()?;
                let count = match count {
                    Value::Number(n) if *n >= 1.0 && n.fract() == 0.0 => RepeatCount::Count((*n).min(10_000.0) as u16),
                    Value::Keyword(k) if k == "auto-fill" => RepeatCount::AutoFill,
                    Value::Keyword(k) if k == "auto-fit" => RepeatCount::AutoFit,
                    _ => return None,
                };
                let sizes: Option<Vec<TrackSize>> = without_line_names(rest).into_iter().map(|t| track_size(t, fs, env)).collect();
                let sizes = sizes?;
                if sizes.is_empty() {
                    return None;
                }
                if !matches!(count, RepeatCount::Count(_)) {
                    auto_repeats += 1;
                }
                out.push(TrackItem::Repeat(count, sizes));
                continue;
            }
        }
        out.push(TrackItem::Single(track_size(v, fs, env)?));
    }
    // at most one auto-repeat per list
    (auto_repeats <= 1).then_some(out)
}

fn track_sizes(values: &[Value], fs: f32, env: &Env) -> Option<Vec<TrackSize>> {
    if matches!(values, [Value::Keyword(k)] if k == "auto") {
        return Some(Vec::new());
    }
    values.iter().map(|v| track_size(v, fs, env)).collect()
}

/// `grid-template-areas` strings → rectangular named areas. Invalid (non-rectangular or ragged)
/// templates return `None`, as the spec requires the declaration to be dropped.
pub(crate) fn template_areas(values: &[Value]) -> Option<(Vec<GridArea>, u16, u16)> {
    if matches!(values, [Value::Keyword(k)] if k == "none") {
        return Some((Vec::new(), 0, 0));
    }
    let mut rows: Vec<Vec<Option<String>>> = Vec::new();
    for v in values {
        let Value::Str(t) = v else { return None };
        let mut cells = Vec::new();
        for tok in t.split_ascii_whitespace() {
            // a run of dots is one null cell token
            if tok.chars().all(|c| c == '.') {
                cells.push(None);
            } else {
                cells.push(Some(tok.to_ascii_lowercase()));
            }
        }
        rows.push(cells);
    }
    let ncols = rows.first().map_or(0, Vec::len);
    if rows.iter().any(|r| r.len() != ncols) {
        return None;
    }
    let mut areas: Vec<GridArea> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let Some(name) = cell else { continue };
            let (r, c) = (r as u16, c as u16);
            match areas.iter_mut().find(|a| &*a.name == name.as_str()) {
                Some(a) => {
                    a.row_start = a.row_start.min(r);
                    a.row_end = a.row_end.max(r + 1);
                    a.col_start = a.col_start.min(c);
                    a.col_end = a.col_end.max(c + 1);
                }
                None => areas.push(GridArea {
                    name: name.as_str().into(),
                    row_start: r,
                    row_end: r + 1,
                    col_start: c,
                    col_end: c + 1,
                }),
            }
        }
    }
    // every cell inside an area's bounding box must carry its name (rectangular areas)
    for a in &areas {
        for r in a.row_start..a.row_end {
            for c in a.col_start..a.col_end {
                if rows[r as usize][c as usize].as_deref() != Some(&*a.name) {
                    return None;
                }
            }
        }
    }
    Some((areas, rows.len().min(u16::MAX as usize) as u16, ncols.min(u16::MAX as usize) as u16))
}

pub(crate) fn grid_line(values: &[Value]) -> Option<GridLine> {
    let mut span = false;
    let mut num: Option<i32> = None;
    let mut name: Option<&str> = None;
    for v in values {
        match v {
            Value::Keyword(k) if k == "span" => span = true,
            Value::Keyword(k) if k == "auto" && values.len() == 1 => return Some(GridLine::Auto),
            Value::Keyword(k) => name = Some(k.as_str()),
            Value::Number(n) if n.fract() == 0.0 && *n != 0.0 => num = Some(n.clamp(-10_000.0, 10_000.0) as i32),
            _ => return None,
        }
    }
    Some(match (span, num, name) {
        (true, Some(n), _) if n > 0 => GridLine::Span(n as u32),
        (true, None, Some(_)) => GridLine::Span(1),
        (true, _, _) => return None,
        (false, Some(n), None) => GridLine::Line(n),
        // `name N` (nth named line) is approximated by the area name
        (false, _, Some(nm)) => GridLine::Name(nm.into()),
        (false, None, None) => return None,
    })
}

/// Apply one grid declaration; returns `false` when the property is not a grid property.
pub(crate) fn apply_grid(s: &mut ComputedStyle, name: &str, values: &[Value], fs: f32, env: &Env) -> bool {
    match name {
        "grid-template-columns" => {
            if let Some(t) = track_list(values, fs, env) {
                container(s).columns = t;
            }
        }
        "grid-template-rows" => {
            if let Some(t) = track_list(values, fs, env) {
                container(s).rows = t;
            }
        }
        "grid-auto-columns" => {
            if let Some(t) = track_sizes(values, fs, env) {
                container(s).auto_columns = t;
            }
        }
        "grid-auto-rows" => {
            if let Some(t) = track_sizes(values, fs, env) {
                container(s).auto_rows = t;
            }
        }
        "grid-template-areas" => {
            if let Some((areas, r, c)) = template_areas(values) {
                let g = container(s);
                g.areas = areas;
                g.area_rows = r;
                g.area_cols = c;
            }
        }
        "grid-auto-flow" => {
            let kws: Vec<&str> = values
                .iter()
                .filter_map(|v| if let Value::Keyword(k) = v { Some(k.as_str()) } else { None })
                .collect();
            if !kws.is_empty() && kws.iter().all(|k| matches!(*k, "row" | "column" | "dense")) {
                let g = container(s);
                g.flow_column = kws.contains(&"column");
                g.dense = kws.contains(&"dense");
            }
        }
        "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
            if let Some(l) = grid_line(values) {
                let p = placement(s);
                match name {
                    "grid-row-start" => p.row_start = l,
                    "grid-row-end" => p.row_end = l,
                    "grid-column-start" => p.col_start = l,
                    _ => p.col_end = l,
                }
            }
        }
        _ => return false,
    }
    true
}
