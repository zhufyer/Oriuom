//! CSS Grid Layout (level 1 subset).
//!
//! * explicit tracks from `grid-template-columns` / `grid-template-rows`: lengths, percentages,
//!   `fr`, `auto`, `min-content`, `max-content`, `minmax()`, `fit-content()`, `repeat(N | auto-fill |
//!   auto-fit, …)`; implicit tracks from `grid-auto-columns` / `grid-auto-rows`
//! * `grid-template-areas` with `grid-area: name`, line numbers (negative from the end), `span N`
//! * auto-placement (`grid-auto-flow: row | column [dense]`) per §8.5, sparse and dense
//! * track sizing per §11 (simplified): intrinsic contributions of single- and multi-span items,
//!   growth limits, maximizing, `fr` expansion (definite and indefinite), stretching `auto` tracks
//! * `gap`, `justify-content` / `align-content` distribution, `justify-items` / `justify-self`,
//!   `align-items` / `align-self` (stretch / start / center / end), auto margins, RTL column order
//!
//! * named lines (`[content-start] 1fr [content-end]`), including `grid-area: content` resolving to
//!   `content-start` / `content-end` lines
//!
//! Not yet: line names inside `repeat()`, `subgrid`, baseline alignment, negative implicit tracks.

use alnilam_style::{Breadth, GridContainer, GridLine, RepeatCount, TrackItem, TrackSize};

use super::*;

/// A grid item: an element child or an anonymous run of text.
struct GItem {
    node: NodeId,
    anon: Option<Vec<NodeId>>,
    order: i32,
    /// Resolved area as 0-based track indices, end exclusive.
    row: (usize, usize),
    col: (usize, usize),
}

/// Placement of an item on one axis before auto-placement.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Span {
    Definite(usize, usize),
    Auto(usize),
}

/// Explicit tracks of one axis after `repeat()` expansion.
struct Tracks {
    sizes: Vec<TrackSize>,
    /// Track range produced by `repeat(auto-fit, …)`: empty tracks in it collapse.
    auto_fit: Option<(usize, usize)>,
    /// Names of each explicit grid line (index = line number - 1).
    names: Vec<Vec<Box<str>>>,
}

/// An item's contribution to the track sizing of one axis.
struct Contribution {
    span: (usize, usize),
    min: f32,
    max: f32,
}

const MAX_TRACKS: usize = 1000;

/// Fixed size of a track for `repeat(auto-fill)` counting (§7.2.3.2), if it has one.
fn fixed_track(t: &TrackSize, base: Option<f32>) -> Option<f32> {
    let fixed = |b: Breadth| match b {
        Breadth::Fixed(d) => match (d, base) {
            (alnilam_style::Dim::Px(v), _) => Some(v),
            (d, Some(b)) => Some(d.resolve(b)),
            _ => None,
        },
        _ => None,
    };
    match (fixed(t.max), fixed(t.min)) {
        (Some(mx), Some(mn)) => Some(mx.max(mn)),
        (Some(v), None) | (None, Some(v)) => Some(v),
        (None, None) => None,
    }
}

/// Expand a track list; `avail` is the definite content size of the axis (for auto repeats).
fn expand(list: &[TrackItem], avail: Option<f32>, gap: f32) -> Tracks {
    let mut sizes = Vec::new();
    let mut auto_fit = None;
    // space taken by the non-auto-repeat tracks
    let (mut other, mut other_n) = (0.0f32, 0usize);
    for it in list {
        match it {
            TrackItem::Single(t) => {
                other += fixed_track(t, avail).unwrap_or(0.0);
                other_n += 1;
            }
            TrackItem::Repeat(RepeatCount::Count(k), ts) => {
                other += ts.iter().map(|t| fixed_track(t, avail).unwrap_or(0.0)).sum::<f32>() * *k as f32;
                other_n += ts.len() * *k as usize;
            }
            TrackItem::Repeat(..) | TrackItem::Names(_) => {}
        }
    }
    let mut names: Vec<Vec<Box<str>>> = Vec::new();
    for it in list {
        match it {
            TrackItem::Names(n) => {
                let line = sizes.len();
                if names.len() <= line {
                    names.resize(line + 1, Vec::new());
                }
                names[line].extend(n.iter().cloned());
            }
            TrackItem::Single(t) => sizes.push(*t),
            TrackItem::Repeat(RepeatCount::Count(k), ts) => {
                for _ in 0..*k {
                    if sizes.len() + ts.len() > MAX_TRACKS {
                        break;
                    }
                    sizes.extend_from_slice(ts);
                }
            }
            TrackItem::Repeat(kind, ts) => {
                let one: f32 = ts.iter().map(|t| fixed_track(t, avail).unwrap_or(0.0)).sum();
                let mut k = 1usize;
                if let Some(avail) = avail {
                    if one > 0.0 {
                        // largest k ≥ 1 such that every track and gap fits
                        let fits = |k: usize| {
                            let n = other_n + k * ts.len();
                            other + one * k as f32 + gap * n.saturating_sub(1) as f32 <= avail + 0.01
                        };
                        while k * ts.len() < MAX_TRACKS && fits(k + 1) {
                            k += 1;
                        }
                    }
                }
                let start = sizes.len();
                for _ in 0..k {
                    sizes.extend_from_slice(ts);
                }
                if *kind == RepeatCount::AutoFit {
                    auto_fit = Some((start, sizes.len()));
                }
            }
        }
    }
    sizes.truncate(MAX_TRACKS);
    names.truncate(MAX_TRACKS + 1);
    Tracks { sizes, auto_fit, names }
}

/// Resolve one axis of an item's placement against the explicit grid (§8.3).
fn resolve_span(start: &GridLine, end: &GridLine, explicit: usize, areas: &[alnilam_style::GridArea], names: &[Vec<Box<str>>], rows: bool) -> Span {
    let lines = explicit as i64 + 1;
    let named = |n: &str| names.iter().position(|l| l.iter().any(|x| &**x == n));
    let line = |l: &GridLine, is_end: bool| -> Option<usize> {
        match l {
            GridLine::Line(n) if *n > 0 => Some((*n - 1) as usize),
            GridLine::Line(n) => Some((lines + *n as i64).max(0) as usize),
            GridLine::Name(name) => {
                let edge = |a: &alnilam_style::GridArea, end: bool| {
                    let (s, e) = if rows { (a.row_start, a.row_end) } else { (a.col_start, a.col_end) };
                    if end {
                        e as usize
                    } else {
                        s as usize
                    }
                };
                // 1. a named area (its implicit `name-start` / `name-end` lines)
                if let Some(a) = areas.iter().find(|a| *a.name == **name) {
                    return Some(edge(a, is_end));
                }
                if let Some(b) = name.strip_suffix("-start") {
                    if let Some(a) = areas.iter().find(|a| &*a.name == b) {
                        return Some(edge(a, false));
                    }
                }
                if let Some(b) = name.strip_suffix("-end") {
                    if let Some(a) = areas.iter().find(|a| &*a.name == b) {
                        return Some(edge(a, true));
                    }
                }
                // 2. explicit lines named `name-start` / `name-end`, then `name` itself (§8.3.1)
                let side = if is_end { format!("{name}-end") } else { format!("{name}-start") };
                // 3. no such line: every implicit line is assumed to carry the name, so this is the
                //    first line after the explicit grid
                named(&side).or_else(|| named(name)).or(Some(lines as usize))
            }
            _ => None,
        }
    };
    let span_of = |l: &GridLine| if let GridLine::Span(k) = l { Some(*k as usize) } else { None };
    match (line(start, false), line(end, true)) {
        (Some(s), Some(e)) => {
            let (s, e) = if e < s { (e, s) } else { (s, e) };
            Span::Definite(s, if e == s { s + 1 } else { e })
        }
        (Some(s), None) => Span::Definite(s, s + span_of(end).unwrap_or(1)),
        (None, Some(e)) => {
            let k = span_of(start).unwrap_or(1);
            let e = e.max(1);
            Span::Definite(e.saturating_sub(k), e)
        }
        (None, None) => Span::Auto(span_of(start).or_else(|| span_of(end)).unwrap_or(1).clamp(1, MAX_TRACKS)),
    }
}

/// Occupancy matrix: `major` grows (rows for row flow), `minor` is fixed.
struct Occupancy {
    minor: usize,
    cells: Vec<bool>,
}

impl Occupancy {
    fn free(&self, maj: (usize, usize), min: (usize, usize)) -> bool {
        if min.1 > self.minor {
            return false;
        }
        for r in maj.0..maj.1 {
            for c in min.0..min.1 {
                if self.cells.get(r * self.minor + c).copied().unwrap_or(false) {
                    return false;
                }
            }
        }
        true
    }
    fn mark(&mut self, maj: (usize, usize), min: (usize, usize)) {
        let need = maj.1.min(MAX_TRACKS * 4) * self.minor;
        if self.cells.len() < need {
            self.cells.resize(need, false);
        }
        for r in maj.0..maj.1.min(MAX_TRACKS * 4) {
            for c in min.0..min.1.min(self.minor) {
                self.cells[r * self.minor + c] = true;
            }
        }
    }
}

/// A placed area in (major, minor) track ranges.
type Spot = ((usize, usize), (usize, usize));

/// Grid item placement (§8.5). Returns the number of (rows, columns).
fn place(items: &mut [GItem], specs: &[(Span, Span)], g: &GridContainer, explicit: (usize, usize)) -> (usize, usize) {
    let flow_col = g.flow_column;
    // work in (major, minor) coordinates: rows/columns for row flow, swapped for column flow
    let sw = |p: (Span, Span)| if flow_col { (p.1, p.0) } else { p };
    let (exp_major, exp_minor) = if flow_col { (explicit.1, explicit.0) } else { explicit };
    let mut minor = exp_minor.max(1);
    for &p in specs {
        let (_, mi) = sw(p);
        minor = minor.max(match mi {
            Span::Definite(_, e) => e,
            Span::Auto(k) => k,
        });
    }
    let minor = minor.min(MAX_TRACKS);
    let mut occ = Occupancy { minor, cells: Vec::new() };
    let mut major = exp_major;
    let mut placed: Vec<Option<Spot>> = vec![None; items.len()];
    // 1. fully definite items
    for (i, &p) in specs.iter().enumerate() {
        if let (Span::Definite(a, b), Span::Definite(c, d)) = sw(p) {
            let (c, d) = (c.min(minor - 1), d.min(minor));
            occ.mark((a, b), (c, d));
            placed[i] = Some(((a, b), (c, d)));
        }
    }
    // 2. items locked to a major track
    for (i, &p) in specs.iter().enumerate() {
        if let (Span::Definite(a, b), Span::Auto(k)) = sw(p) {
            let k = k.min(minor);
            let c = (0..=minor - k).find(|&c| occ.free((a, b), (c, c + k))).unwrap_or(0);
            occ.mark((a, b), (c, c + k));
            placed[i] = Some(((a, b), (c, c + k)));
        }
    }
    // 3. the rest, with the auto-placement cursor
    let (mut cur_maj, mut cur_min) = (0usize, 0usize);
    for (i, &p) in specs.iter().enumerate() {
        if placed[i].is_some() {
            continue;
        }
        let (ma, mi) = sw(p);
        let ma_span = match ma {
            Span::Auto(k) => k,
            Span::Definite(a, b) => b - a,
        };
        if g.dense {
            cur_maj = 0;
            cur_min = 0;
        }
        let spot = match mi {
            Span::Definite(c, d) => {
                let (c, d) = (c.min(minor - 1), d.min(minor));
                if !g.dense && c < cur_min {
                    cur_maj += 1;
                }
                let mut r = cur_maj;
                while !occ.free((r, r + ma_span), (c, d)) && r < MAX_TRACKS * 4 {
                    r += 1;
                }
                cur_min = d;
                ((r, r + ma_span), (c, d))
            }
            Span::Auto(k) => {
                let k = k.min(minor);
                let mut r = cur_maj;
                let mut c = cur_min;
                loop {
                    if c + k > minor {
                        r += 1;
                        c = 0;
                        continue;
                    }
                    if occ.free((r, r + ma_span), (c, c + k)) || r >= MAX_TRACKS * 4 {
                        break;
                    }
                    c += 1;
                }
                cur_min = c + k;
                ((r, r + ma_span), (c, c + k))
            }
        };
        cur_maj = spot.0 .0;
        occ.mark(spot.0, spot.1);
        placed[i] = Some(spot);
    }
    for (it, p) in items.iter_mut().zip(placed) {
        let (ma, mi) = p.unwrap_or(((0, 1), (0, 1)));
        major = major.max(ma.1);
        if flow_col {
            it.col = ma;
            it.row = mi;
        } else {
            it.row = ma;
            it.col = mi;
        }
    }
    if flow_col {
        (minor, major)
    } else {
        (major, minor)
    }
}

/// All tracks of an axis: explicit ones, then implicit ones cycling through `auto`.
fn all_tracks(explicit: &[TrackSize], auto: &[TrackSize], count: usize) -> Vec<TrackSize> {
    let mut v: Vec<TrackSize> = explicit.iter().take(count).copied().collect();
    let mut k = 0;
    while v.len() < count {
        v.push(auto.get(k % auto.len().max(1)).copied().unwrap_or(TrackSize::AUTO));
        k += 1;
    }
    v
}

/// Track sizing algorithm (§11.4–11.8, simplified) for one axis.
///
/// `avail`: definite free space of the axis (content size), `None` = indefinite (max-content sizing).
fn size_tracks(tracks: &[TrackSize], collapsed: &[bool], avail: Option<f32>, gap: f32, items: &[Contribution], stretch: bool) -> Vec<f32> {
    let n = tracks.len();
    let resolve = |b: Breadth| match b {
        Breadth::Fixed(d) => match (d.px(), avail) {
            (Some(v), _) => Some(v),
            (None, Some(a)) => Some(d.resolve(a)),
            // a percentage against an indefinite size behaves as auto
            (None, None) => None,
        },
        _ => None,
    };
    let mut base = vec![0.0f32; n];
    let mut limit = vec![f32::INFINITY; n];
    let mut intrinsic_min = vec![false; n];
    let mut intrinsic_max = vec![false; n];
    let live = |i: usize| !collapsed.get(i).copied().unwrap_or(false);
    // collapsed (empty auto-fit) tracks take no part in fr distribution
    let flex: Vec<Option<f32>> = tracks.iter().enumerate().map(|(i, t)| t.flex().filter(|_| live(i))).collect();
    for (i, t) in tracks.iter().enumerate() {
        match resolve(t.min) {
            Some(v) => base[i] = v.max(0.0),
            None => intrinsic_min[i] = !matches!(t.min, Breadth::Fr(_)),
        }
        match (t.max, resolve(t.max)) {
            (Breadth::Fr(_), _) => {}
            (_, Some(v)) => limit[i] = v.max(0.0),
            _ => {
                intrinsic_max[i] = true;
                limit[i] = 0.0;
            }
        }
    }
    let gaps_in = |s: usize, e: usize| gap * (s..e).filter(|&i| live(i)).count().saturating_sub(1) as f32;
    let fit = |i: usize, v: f32| match tracks[i].fit_content.map(|d| d.resolve(avail.unwrap_or(0.0))) {
        Some(f) => v.min(f),
        None => v,
    };
    // single-span items
    for it in items.iter().filter(|it| it.span.1 - it.span.0 == 1) {
        let i = it.span.0;
        if i >= n {
            continue;
        }
        if intrinsic_min[i] {
            let c = if tracks[i].min == Breadth::MaxContent { it.max } else { it.min };
            base[i] = base[i].max(fit(i, c));
        }
        if intrinsic_max[i] {
            let c = if tracks[i].max == Breadth::MinContent { it.min } else { it.max };
            limit[i] = limit[i].max(fit(i, c));
        }
    }
    // multi-span items, smallest spans first; items crossing a flexible track are handled by the fr step
    let mut multi: Vec<&Contribution> = items.iter().filter(|it| it.span.1 - it.span.0 > 1 && it.span.1 <= n).collect();
    multi.sort_by_key(|it| it.span.1 - it.span.0);
    for it in &multi {
        let (s, e) = it.span;
        let crosses_flex = (s..e).any(|i| flex[i].is_some());
        let g = gaps_in(s, e);
        let targets: Vec<usize> = (s..e).filter(|&i| intrinsic_min[i] && (!crosses_flex || flex[i].is_some())).collect();
        if !targets.is_empty() {
            let have: f32 = (s..e).map(|i| base[i]).sum::<f32>() + g;
            let extra = it.min - have;
            if extra > 0.0 {
                let share = extra / targets.len() as f32;
                for &i in &targets {
                    base[i] += share;
                }
            }
        }
        if !crosses_flex {
            let targets: Vec<usize> = (s..e).filter(|&i| intrinsic_max[i]).collect();
            if !targets.is_empty() {
                let have: f32 = (s..e).map(|i| limit[i].max(base[i])).sum::<f32>() + g;
                let extra = it.max - have;
                if extra > 0.0 {
                    let share = extra / targets.len() as f32;
                    for &i in &targets {
                        limit[i] = limit[i].max(base[i]) + share;
                    }
                }
            }
        }
    }
    for i in 0..n {
        if !live(i) {
            base[i] = 0.0;
            limit[i] = 0.0;
        }
        if limit[i] < base[i] {
            limit[i] = base[i];
        }
    }
    let total_gaps = gaps_in(0, n);
    // maximize non-flexible tracks up to their growth limits
    match avail {
        Some(a) => {
            let mut free = a - total_gaps - base.iter().sum::<f32>();
            // water-filling: share equally, capped by each limit
            for _ in 0..n.max(1) {
                if free <= 0.01 {
                    break;
                }
                let open: Vec<usize> = (0..n).filter(|&i| flex[i].is_none() && live(i) && base[i] + 0.01 < limit[i]).collect();
                if open.is_empty() {
                    break;
                }
                let share = free / open.len() as f32;
                for i in open {
                    let add = share.min(limit[i] - base[i]);
                    base[i] += add;
                    free -= add;
                }
            }
        }
        None => {
            for i in 0..n {
                if flex[i].is_none() && limit[i].is_finite() {
                    base[i] = limit[i];
                }
            }
        }
    }
    // expand flexible tracks
    if flex.iter().any(Option::is_some) {
        let fr = match avail {
            Some(a) => {
                let mut inflexible = vec![false; n];
                let mut fr = 0.0;
                for _ in 0..n.max(1) {
                    let used: f32 = (0..n).filter(|&i| flex[i].is_none() || inflexible[i]).map(|i| base[i]).sum();
                    let factors: f32 = (0..n).filter(|&i| !inflexible[i]).filter_map(|i| flex[i]).sum();
                    let left = (a - total_gaps - used).max(0.0);
                    fr = left / factors.max(1.0);
                    let mut changed = false;
                    for i in 0..n {
                        if let Some(f) = flex[i] {
                            if !inflexible[i] && f * fr < base[i] {
                                inflexible[i] = true;
                                changed = true;
                            }
                        }
                    }
                    if !changed {
                        break;
                    }
                }
                fr
            }
            None => {
                let mut fr = 0.0f32;
                for i in 0..n {
                    if let Some(f) = flex[i] {
                        fr = fr.max(if f > 1.0 { base[i] / f } else { base[i] });
                    }
                }
                for it in items {
                    let (s, e) = it.span;
                    if e > n || !(s..e).any(|i| flex[i].is_some()) {
                        continue;
                    }
                    let fixed: f32 = (s..e).filter(|&i| flex[i].is_none()).map(|i| base[i]).sum::<f32>() + gaps_in(s, e);
                    let factors: f32 = (s..e).filter_map(|i| flex[i]).sum();
                    fr = fr.max((it.max - fixed).max(0.0) / factors.max(1.0));
                }
                fr
            }
        };
        for i in 0..n {
            if let Some(f) = flex[i] {
                base[i] = base[i].max(f * fr);
            }
        }
    } else if stretch {
        // stretch `auto` tracks over the remaining space (§11.8)
        if let Some(a) = avail {
            let free = a - total_gaps - base.iter().sum::<f32>();
            let autos: Vec<usize> = (0..n).filter(|&i| tracks[i].max == Breadth::Auto && live(i)).collect();
            if free > 0.0 && !autos.is_empty() {
                let share = free / autos.len() as f32;
                for i in autos {
                    base[i] += share;
                }
            }
        }
    }
    for (i, b) in base.iter_mut().enumerate() {
        if !live(i) {
            *b = 0.0;
        }
    }
    base
}

/// Track offsets (start edge of each track) with `content` distribution of the free space.
fn offsets(sizes: &[f32], collapsed: &[bool], gap: f32, avail: Option<f32>, content: Justify) -> (Vec<f32>, f32) {
    let n = sizes.len();
    let live: Vec<usize> = (0..n).filter(|&i| !collapsed.get(i).copied().unwrap_or(false)).collect();
    let used: f32 = sizes.iter().sum::<f32>() + gap * live.len().saturating_sub(1) as f32;
    let free = avail.map(|a| (a - used).max(0.0)).unwrap_or(0.0);
    let k = live.len().max(1) as f32;
    let (lead, between) = match content {
        Justify::Start | Justify::Stretch => (0.0, 0.0),
        Justify::End => (free, 0.0),
        Justify::Center => (free / 2.0, 0.0),
        Justify::SpaceBetween if k > 1.0 => (0.0, free / (k - 1.0)),
        Justify::SpaceBetween => (0.0, 0.0),
        Justify::SpaceAround => (free / k / 2.0, free / k),
        Justify::SpaceEvenly => (free / (k + 1.0), free / (k + 1.0)),
    };
    let mut offs = Vec::with_capacity(n + 1);
    let mut pos = lead;
    let mut seen_live = false;
    for (i, size) in sizes.iter().enumerate() {
        let is_live = !collapsed.get(i).copied().unwrap_or(false);
        if is_live && seen_live {
            pos += gap + between;
        }
        offs.push(pos);
        pos += size;
        seen_live |= is_live;
    }
    offs.push(pos);
    (offs, pos)
}

impl<'a> Ctx<'a> {
    /// Grid items of `n` in order-modified document order, plus out-of-flow children.
    fn grid_items(&self, n: NodeId) -> (Vec<GItem>, Vec<NodeId>) {
        let doc = self.doc;
        let kids = self.flat_children(n);
        let mut items = Vec::new();
        let mut abs = Vec::new();
        let mut i = 0;
        while i < kids.len() {
            let c = kids[i];
            let Some(cs) = self.style(c) else {
                i += 1;
                continue;
            };
            match &doc.get(c).data {
                NodeData::Text(_) => {
                    // contiguous text → one anonymous item (whitespace-only runs are dropped)
                    let start = i;
                    let mut has_text = false;
                    while i < kids.len() {
                        match &doc.get(kids[i]).data {
                            NodeData::Text(t) => has_text |= !t.trim().is_empty(),
                            NodeData::Comment(_) => {}
                            _ => break,
                        }
                        i += 1;
                    }
                    if has_text {
                        items.push(GItem {
                            node: c,
                            anon: Some(kids[start..i].to_vec()),
                            order: 0,
                            row: (0, 1),
                            col: (0, 1),
                        });
                    }
                    continue;
                }
                NodeData::Comment(_) => {}
                _ if cs.display == Display::None => {}
                _ if cs.out_of_flow() => abs.push(c),
                _ => items.push(GItem {
                    node: c,
                    anon: None,
                    order: cs.order,
                    row: (0, 1),
                    col: (0, 1),
                }),
            }
            i += 1;
        }
        items.sort_by_key(|it| it.order);
        (items, abs)
    }

    /// Place the items of grid container `n`; returns (columns, rows, auto-fit info).
    fn grid_setup(&self, n: NodeId, s: &ComputedStyle, items: &mut [GItem], avail_w: Option<f32>) -> (Vec<TrackSize>, Vec<bool>, Vec<TrackSize>, Vec<bool>) {
        let empty = GridContainer::default();
        let g = s.grid.as_deref().unwrap_or(&empty);
        let cols = expand(&g.columns, avail_w, s.column_gap);
        let rows = expand(&g.rows, Self::spec_content_h(s), s.row_gap);
        let explicit = (rows.sizes.len().max(g.area_rows as usize), cols.sizes.len().max(g.area_cols as usize));
        let auto = alnilam_style::GridPlacement::default();
        let specs: Vec<(Span, Span)> = items
            .iter()
            .map(|it| {
                let p = if it.anon.is_some() {
                    &auto
                } else {
                    self.style(it.node).and_then(|cs| cs.grid_item.as_deref()).unwrap_or(&auto)
                };
                (
                    resolve_span(&p.row_start, &p.row_end, explicit.0, &g.areas, &rows.names, true),
                    resolve_span(&p.col_start, &p.col_end, explicit.1, &g.areas, &cols.names, false),
                )
            })
            .collect();
        let _ = n;
        let (nrows, ncols) = place(items, &specs, g, explicit);
        let explicit_cols: Vec<TrackSize> = if cols.sizes.len() < explicit.1 {
            all_tracks(&cols.sizes, &[TrackSize::AUTO], explicit.1)
        } else {
            cols.sizes.clone()
        };
        let explicit_rows: Vec<TrackSize> = if rows.sizes.len() < explicit.0 {
            all_tracks(&rows.sizes, &[TrackSize::AUTO], explicit.0)
        } else {
            rows.sizes.clone()
        };
        let col_tracks = all_tracks(&explicit_cols, &g.auto_columns, ncols.max(explicit_cols.len()));
        let row_tracks = all_tracks(&explicit_rows, &g.auto_rows, nrows.max(explicit_rows.len()));
        let collapse = |range: Option<(usize, usize)>, count: usize, cols: bool| -> Vec<bool> {
            let mut v = vec![false; count];
            if let Some((a, b)) = range {
                for (k, slot) in v.iter_mut().enumerate().take(b.min(count)).skip(a) {
                    *slot = !items.iter().any(|it| {
                        let (s, e) = if cols { it.col } else { it.row };
                        s <= k && k < e
                    });
                }
            }
            v
        };
        let col_collapsed = collapse(cols.auto_fit, col_tracks.len(), true);
        let row_collapsed = collapse(rows.auto_fit, row_tracks.len(), false);
        (col_tracks, col_collapsed, row_tracks, row_collapsed)
    }

    /// Min-content inline size of a subtree (narrowest width without overflow). Includes margins.
    pub(super) fn min_content(&self, n: NodeId) -> f32 {
        let Some(s) = self.style(n) else { return 0.0 };
        if s.display == Display::None {
            return 0.0;
        }
        match &self.doc.get(n).data {
            NodeData::Text(t) => {
                if !s.white_space.wraps() {
                    return self.max_content(n);
                }
                t.split_whitespace()
                    .map(|w| {
                        self.fm
                            .advance_styled(w, s.font_size, s.bold, s.monospace, w.chars().any(alnilam_text::is_rtl_char))
                    })
                    .fold(0.0, f32::max)
            }
            NodeData::Element(_) => {
                if !s.white_space.wraps() {
                    return self.max_content(n);
                }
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
                let inner = if s.display.is_grid() {
                    self.grid_min_content(n, s)
                } else {
                    self.doc
                        .get(n)
                        .children
                        .iter()
                        .filter(|&&c| self.style(c).is_some_and(|cs| !cs.out_of_flow()))
                        .map(|&c| self.min_content(c))
                        .fold(0.0, f32::max)
                };
                let inner = if s.display != Display::Inline {
                    Self::clamp_w(s, inner, inner)
                } else {
                    inner
                };
                inner + extra + margins
            }
            _ => 0.0,
        }
    }

    /// Column contributions (min-content, max-content) of the items.
    fn column_contributions(&self, items: &[GItem]) -> Vec<Contribution> {
        items
            .iter()
            .map(|it| {
                let (min, max) = match &it.anon {
                    Some(run) => (
                        run.iter().map(|&k| self.min_content(k)).fold(0.0, f32::max),
                        run.iter().map(|&k| self.max_content(k)).sum(),
                    ),
                    None => {
                        let cs = self.style(it.node);
                        let max = self.max_content(it.node);
                        // automatic minimum size is 0 for scroll containers
                        let min = match cs {
                            Some(cs) if cs.overflow_hidden && cs.width.is_none() => cs.min_width.and_then(|d| d.px()).unwrap_or(0.0),
                            _ => self.min_content(it.node),
                        };
                        (min.min(max), max)
                    }
                };
                Contribution { span: it.col, min, max }
            })
            .collect()
    }

    /// Max-content width of a grid container's content box.
    pub(super) fn grid_max_content(&self, n: NodeId, s: &ComputedStyle) -> f32 {
        let (mut items, _) = self.grid_items(n);
        let (cols, collapsed, _, _) = self.grid_setup(n, s, &mut items, None);
        let contrib = self.column_contributions(&items);
        let sizes = size_tracks(&cols, &collapsed, None, s.column_gap, &contrib, false);
        let live = collapsed.iter().filter(|c| !**c).count();
        sizes.iter().sum::<f32>() + s.column_gap * live.saturating_sub(1) as f32
    }

    /// Min-content width of a grid container's content box (fixed tracks plus min-content items).
    fn grid_min_content(&self, n: NodeId, s: &ComputedStyle) -> f32 {
        let (mut items, _) = self.grid_items(n);
        let (cols, collapsed, _, _) = self.grid_setup(n, s, &mut items, None);
        let contrib: Vec<Contribution> = self
            .column_contributions(&items)
            .into_iter()
            .map(|c| Contribution { max: c.min, ..c })
            .collect();
        let sizes = size_tracks(&cols, &collapsed, None, s.column_gap, &contrib, false);
        let live = collapsed.iter().filter(|c| !**c).count();
        sizes.iter().sum::<f32>() + s.column_gap * live.saturating_sub(1) as f32
    }

    /// Grid formatting context. Returns the content height used.
    pub(super) fn grid(&mut self, n: NodeId, s: &'a ComputedStyle, cx: f32, cy: f32, cw: f32) -> f32 {
        let (mut items, abs) = self.grid_items(n);
        for c in abs {
            self.abs_queue.push((c, cx, cy, cw));
        }
        let (col_tracks, col_collapsed, row_tracks, row_collapsed) = self.grid_setup(n, s, &mut items, Some(cw));
        let rtl = s.direction == Direction::Rtl;
        // --- columns
        let contrib = self.column_contributions(&items);
        let col_sizes = size_tracks(
            &col_tracks,
            &col_collapsed,
            Some(cw),
            s.column_gap,
            &contrib,
            s.justify_content == Justify::Stretch,
        );
        let (col_offs, _) = offsets(&col_sizes, &col_collapsed, s.column_gap, Some(cw), s.justify_content);
        let area_w = |it: &GItem| {
            let (a, b) = (it.col.0.min(col_sizes.len()), it.col.1.min(col_sizes.len()));
            if b == 0 || a >= b {
                return 0.0;
            }
            col_offs[b - 1] + col_sizes[b - 1] - col_offs[a]
        };
        // --- lay out every item in its column area (at the origin), measuring its height
        struct Laid {
            frags: Vec<Fragment>,
            /// border-box width and outer height
            w: f32,
            h: f32,
            margin: [f32; 4],
        }
        let mut laid: Vec<Laid> = Vec::with_capacity(items.len());
        for it in &items {
            let aw = area_w(it);
            let saved = std::mem::take(&mut self.out);
            // abs boxes queued by the enclosing inline content stay with it (not this isolated subtree)
            let outer_abs_queue = std::mem::take(&mut self.abs_queue);
            self.iso += 1;
            let (w, h, margin) = match &it.anon {
                Some(run) => {
                    let run = run.clone();
                    // anonymous items take `justify-items`; non-stretch alignment shrinks them to fit
                    let w = if s.justify_items == Align::Stretch {
                        aw
                    } else {
                        run.iter().map(|&k| self.max_content(k)).sum::<f32>().min(aw)
                    };
                    let h = self.inline_run(&run, 0.0, 0.0, w, s);
                    (w, h, [0.0; 4])
                }
                None => match self.style(it.node) {
                    Some(cs) => {
                        let m = cs.margin;
                        let (ml, mr, mt, mb) = (nz(m[3]), nz(m[1]), nz(m[0]), nz(m[2]));
                        let extra = cs.h_extra();
                        let justify = cs.justify_self.unwrap_or(s.justify_items);
                        let img = self.is_img(it.node);
                        let avail = (aw - ml - mr).max(0.0);
                        let border_w = if img {
                            self.replaced_size(it.node, cs, aw).0 + extra
                        } else {
                            match Self::spec_content_w(cs, aw) {
                                Some(w) => Self::clamp_w(cs, w, aw) + extra,
                                None if justify == Align::Stretch && !m[1].is_nan() && !m[3].is_nan() => Self::clamp_w(cs, avail - extra, aw) + extra,
                                None => {
                                    let mc = self.max_content(it.node) - ml - mr;
                                    Self::clamp_w(cs, mc.min(avail) - extra, aw) + extra
                                }
                            }
                        };
                        let r = self.block(it.node, 0.0, mt, aw, Some(border_w), true);
                        (border_w, mt + r.border_h + mb, m)
                    }
                    None => (0.0, 0.0, [0.0; 4]),
                },
            };
            self.flush_abs_queue();
            self.flush_isolated();
            self.iso -= 1;
            self.abs_queue.extend(outer_abs_queue);
            let frags = std::mem::replace(&mut self.out, saved);
            laid.push(Laid { frags, w, h, margin });
        }
        // --- rows
        let definite_h = Self::spec_content_h(s).map(|h| Self::clamp_h(s, h));
        let row_contrib: Vec<Contribution> = items
            .iter()
            .zip(&laid)
            .map(|(it, l)| Contribution {
                span: it.row,
                min: l.h,
                max: l.h,
            })
            .collect();
        let row_sizes = size_tracks(
            &row_tracks,
            &row_collapsed,
            definite_h,
            s.row_gap,
            &row_contrib,
            s.align_content == Justify::Stretch,
        );
        let (row_offs, rows_end) = offsets(&row_sizes, &row_collapsed, s.row_gap, definite_h, s.align_content);
        // --- position items in their areas
        for (it, l) in items.iter().zip(laid) {
            let (r0, r1) = (it.row.0.min(row_sizes.len()), it.row.1.min(row_sizes.len()));
            let (area_y, area_h) = if r1 > r0 {
                (row_offs[r0], row_offs[r1 - 1] + row_sizes[r1 - 1] - row_offs[r0])
            } else {
                (0.0, 0.0)
            };
            let aw = area_w(it);
            let c0 = it.col.0.min(col_offs.len().saturating_sub(1));
            let start_off = col_offs.get(c0).copied().unwrap_or(0.0);
            let area_left = if rtl { cw - start_off - aw } else { start_off };
            let st = if it.anon.is_some() { None } else { self.style(it.node) };
            let m = l.margin;
            let (ml, mr, mt, mb) = (nz(m[3]), nz(m[1]), nz(m[0]), nz(m[2]));
            // inline axis
            let free_x = aw - l.w - ml - mr;
            let justify = st.and_then(|cs| cs.justify_self).unwrap_or(s.justify_items);
            let dx = if m[1].is_nan() && m[3].is_nan() {
                free_x.max(0.0) / 2.0
            } else if m[3].is_nan() {
                free_x.max(0.0)
            } else if m[1].is_nan() {
                0.0
            } else {
                match (justify, rtl) {
                    (Align::Center, _) => free_x / 2.0,
                    (Align::End, false) | (Align::Start | Align::Stretch | Align::Baseline, true) => free_x,
                    _ => 0.0,
                }
            };
            // block axis
            let align = st.and_then(|cs| cs.align_self).unwrap_or(s.align_items);
            let auto_h = st.is_some_and(|cs| cs.height.is_none()) && !self.is_img(it.node);
            let free_y = area_h - l.h;
            let dy = if m[0].is_nan() && m[2].is_nan() {
                free_y.max(0.0) / 2.0
            } else if m[0].is_nan() {
                free_y.max(0.0)
            } else {
                match align {
                    Align::Center => free_y / 2.0,
                    Align::End => free_y,
                    _ => 0.0,
                }
            };
            let mut frags = l.frags;
            if align == Align::Stretch && auto_h && !m[0].is_nan() && !m[2].is_nan() {
                if let Some(Fragment::Box { border_box, node, .. }) = frags.first_mut() {
                    if *node == it.node {
                        border_box.h = (area_h - mt - mb).max(border_box.h);
                    }
                }
            }
            let (tx, ty) = (cx + area_left + dx, cy + area_y + dy);
            // anonymous runs were laid out at x = 0; element boxes at x = 0 with their margin outside
            let tx = if it.anon.is_some() { tx } else { tx + ml };
            for f in &mut frags {
                f.translate(tx, ty);
            }
            self.out.extend(frags);
        }
        self.flush_abs_queue();
        definite_h.map_or(rows_end, |h| h.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alnilam_style::{author_sheets, StyleEngine};

    fn run(html: &str, vw: f32) -> LayoutResult {
        let d = Document::parse(html);
        let mut e = StyleEngine::default();
        for s in author_sheets(&d) {
            e.add_sheet(s);
        }
        let m = e.compute(&d);
        layout(&d, &m, vw, &ApproxMetrics)
    }

    /// Border boxes of the elements with an `id`, by id.
    fn by_id(html: &str, vw: f32) -> HashMap<String, Rect> {
        let d = Document::parse(html);
        let mut e = StyleEngine::default();
        for s in author_sheets(&d) {
            e.add_sheet(s);
        }
        let m = e.compute(&d);
        let r = layout(&d, &m, vw, &ApproxMetrics);
        r.fragments
            .iter()
            .filter_map(|f| match f {
                Fragment::Box { node, border_box, .. } => Some((d.element(*node)?.id()?.to_owned(), *border_box)),
                _ => None,
            })
            .collect()
    }

    fn xywh(r: &Rect) -> (f32, f32, f32, f32) {
        let k = |v: f32| (v * 100.0).round() / 100.0;
        (k(r.x), k(r.y), k(r.w), k(r.h))
    }

    const BODY: &str = "<style>body{margin:0} i{display:block}</style>";

    #[test]
    fn fixed_fr_and_gap() {
        let b = by_id(
            &format!(
                "{BODY}<div id=g style='display:grid;grid-template-columns:100px 1fr 2fr;gap:10px 20px'>\
                 <i id=a style='height:30px'></i><i id=b></i><i id=c style='height:10px'></i><i id=d style='height:5px'></i></div>"
            ),
            460.0,
        );
        // 460 - 100 - 2*20 = 320 → 1fr = 106.67, 2fr = 213.33
        assert_eq!(xywh(&b["a"]), (0.0, 0.0, 100.0, 30.0));
        assert_eq!(xywh(&b["b"]), (120.0, 0.0, 106.67, 30.0), "stretched to the row height");
        assert_eq!(xywh(&b["c"]), (246.67, 0.0, 213.33, 10.0), "a definite height is not stretched");
        assert_eq!(xywh(&b["d"]), (0.0, 40.0, 100.0, 5.0), "auto-placed on the next row after row-gap");
        assert_eq!(b["g"].h, 45.0);
    }

    #[test]
    fn line_placement_spans_and_negative_lines() {
        let b = by_id(
            &format!(
                "{BODY}<div style='display:grid;grid-template-columns:repeat(4, 50px);grid-auto-rows:20px'>\
                 <i id=full style='grid-column:1 / -1'></i>\
                 <i id=two style='grid-column:span 2'></i>\
                 <i id=last style='grid-column-start:-2'></i>\
                 <i id=tall style='grid-row:2 / span 2;grid-column:3'></i>\
                 <i id=next></i></div>"
            ),
            400.0,
        );
        assert_eq!(xywh(&b["full"]), (0.0, 0.0, 200.0, 20.0));
        assert_eq!(xywh(&b["two"]), (0.0, 20.0, 100.0, 20.0));
        assert_eq!(xywh(&b["last"]), (150.0, 20.0, 50.0, 20.0));
        assert_eq!(xywh(&b["tall"]), (100.0, 20.0, 50.0, 40.0), "definite row and column, spanning two rows");
        assert_eq!(xywh(&b["next"]), (0.0, 40.0, 50.0, 20.0), "auto item skips occupied cells");
    }

    #[test]
    fn auto_fill_and_auto_fit() {
        let html = |kind: &str| {
            format!("{BODY}<div style='display:grid;grid-template-columns:repeat({kind}, minmax(100px, 1fr));gap:10px'><i id=a style='height:5px'></i><i id=b style='height:5px'></i></div>")
        };
        // 350px: 3 tracks of (350 - 20) / 3 = 110
        let b = by_id(&html("auto-fill"), 350.0);
        assert_eq!(xywh(&b["a"]), (0.0, 0.0, 110.0, 5.0));
        assert_eq!(xywh(&b["b"]), (120.0, 0.0, 110.0, 5.0));
        // auto-fit: the empty third track collapses, the two items share the width
        let b = by_id(&html("auto-fit"), 350.0);
        assert_eq!(xywh(&b["a"]), (0.0, 0.0, 170.0, 5.0));
        assert_eq!(xywh(&b["b"]), (180.0, 0.0, 170.0, 5.0));
        // narrow container: one column, items stack
        let b = by_id(&html("auto-fill"), 150.0);
        assert_eq!(xywh(&b["b"]), (0.0, 15.0, 150.0, 5.0));
    }

    #[test]
    fn template_areas() {
        let b = by_id(
            &format!(
                "{BODY}<div style='display:grid;grid-template-columns:120px 1fr;grid-template-rows:40px auto 30px;\
                 grid-template-areas:\"head head\" \"side main\" \". foot\"'>\
                 <i id=main style='grid-area:main;height:100px'></i><i id=head style='grid-area:head'></i>\
                 <i id=side style='grid-area:side'></i><i id=foot style='grid-area:foot'></i></div>"
            ),
            500.0,
        );
        assert_eq!(xywh(&b["head"]), (0.0, 0.0, 500.0, 40.0));
        assert_eq!(xywh(&b["side"]), (0.0, 40.0, 120.0, 100.0));
        assert_eq!(xywh(&b["main"]), (120.0, 40.0, 380.0, 100.0));
        assert_eq!(xywh(&b["foot"]), (120.0, 140.0, 380.0, 30.0));
    }

    #[test]
    fn dense_and_column_flow() {
        let html = |flow: &str| {
            format!(
                "{BODY}<div style='display:grid;grid-template-columns:repeat(3, 10px);grid-auto-rows:10px;grid-auto-flow:{flow}'>\
                 <i id=a></i><i id=b style='grid-column:span 3'></i><i id=c></i></div>"
            )
        };
        let b = by_id(&html("row"), 100.0);
        assert_eq!((b["b"].y, b["c"].x, b["c"].y), (10.0, 0.0, 20.0), "sparse: c goes after b");
        let b = by_id(&html("row dense"), 100.0);
        assert_eq!((b["b"].y, b["c"].x, b["c"].y), (10.0, 10.0, 0.0), "dense: c back-fills the first row");
        let b = by_id(
            &format!(
                "{BODY}<div style='display:grid;grid-template-rows:repeat(2, 10px);grid-auto-columns:30px;grid-auto-flow:column'>\
                 <i id=a></i><i id=b></i><i id=c></i></div>"
            ),
            100.0,
        );
        assert_eq!(xywh(&b["b"]), (0.0, 10.0, 30.0, 10.0));
        assert_eq!(xywh(&b["c"]), (30.0, 0.0, 30.0, 10.0), "column flow fills columns first");
    }

    #[test]
    fn intrinsic_tracks_and_text() {
        // auto column fits its content; 1fr takes the rest
        let r = run(
            &format!("{BODY}<div style='display:grid;grid-template-columns:auto 1fr;column-gap:4px'><b>Label</b><span>value text</span></div>"),
            300.0,
        );
        let t: Vec<(String, f32)> = r
            .fragments
            .iter()
            .filter_map(|f| {
                if let Fragment::Text { text, x, .. } = f {
                    Some((text.to_string(), *x))
                } else {
                    None
                }
            })
            .collect();
        let label_w = 5.0 * 16.0 * 0.56;
        let value_x = t.iter().find(|(s, _)| s.starts_with("value")).map(|v| v.1).unwrap_or(-1.0);
        assert!((value_x - (label_w + 4.0)).abs() < 0.01, "value starts after the auto column: {value_x}");
        // min-content / max-content / fit-content
        let b = by_id(
            &format!(
                "{BODY}<div style='display:grid;grid-template-columns:min-content max-content fit-content(50px) 1fr'>\
                 <i id=a>aa bbbb</i><i id=b>aa bbbb</i><i id=c>aa bbbb cc</i><i id=d></i></div>"
            ),
            400.0,
        );
        let ch = 16.0 * 0.52;
        assert!((b["a"].w - 4.0 * ch).abs() < 0.01, "min-content = longest word");
        assert!((b["b"].w - 7.0 * ch).abs() < 0.01, "max-content = whole line");
        assert!((b["c"].w - 50.0).abs() < 0.01, "fit-content clamps to its limit");
        assert!((b["d"].x + b["d"].w - 400.0).abs() < 0.01);
    }

    #[test]
    fn alignment_rtl_and_definite_height() {
        let b = by_id(
            &format!(
                "{BODY}<div dir=rtl style='display:grid;grid-template-columns:100px 100px;grid-template-rows:50px;justify-items:center;align-items:end'>\
                 <i id=a style='width:20px;height:10px'></i><i id=b style='width:30px;height:10px;justify-self:start;align-self:center'></i></div>"
            ),
            300.0,
        );
        // RTL: column 1 is at the right edge of the 300px container's start (x 200..300)
        assert_eq!(xywh(&b["a"]), (240.0, 40.0, 20.0, 10.0), "centered horizontally, at the bottom");
        assert_eq!(xywh(&b["b"]), (170.0, 20.0, 30.0, 10.0), "start = right edge in RTL; centered vertically");
        // justify-content: center with fixed tracks; height distributes with align-content
        let b = by_id(
            &format!(
                "{BODY}<div id=g style='display:grid;grid-template-columns:50px 50px;justify-content:space-between;height:100px;align-content:center'>\
                 <i id=a style='height:20px'></i><i id=b style='height:20px'></i></div>"
            ),
            300.0,
        );
        assert_eq!((b["a"].x, b["b"].x), (0.0, 250.0));
        assert_eq!((b["a"].y, b["g"].h), (40.0, 100.0));
    }

    #[test]
    fn auto_margins_percentages_and_inline_grid() {
        let b = by_id(
            &format!(
                "{BODY}<div style='display:grid;grid-template-columns:25% 75%'><i id=a style='width:20px;height:4px;margin:0 auto'></i><i id=b style='height:4px'></i></div>\
                 <span id=ig style='display:inline-grid;grid-template-columns:30px 40px;column-gap:5px'><i style='height:3px'></i><i></i></span>"
            ),
            400.0,
        );
        assert_eq!(xywh(&b["a"]), (40.0, 0.0, 20.0, 4.0), "auto margins center the item in its area");
        assert_eq!((b["b"].x, b["b"].w), (100.0, 300.0));
        assert_eq!(b["ig"].w, 75.0, "inline-grid shrinks to its tracks");
    }

    #[test]
    fn named_lines_mdn_layout() {
        // the shape of MDN's two-sidebar layout: areas resolved through `*-start` / `*-end` line names
        let b = by_id(
            &format!(
                "{BODY}<style>.l{{display:grid;justify-content:space-between;grid-template-columns:\
                 [full-start left-sidebar-start] minmax(200px,1fr) [left-sidebar-end] 20px [content-start] minmax(0,600px) [content-end] 20px [right-sidebar-start] minmax(200px,1fr) [full-end right-sidebar-end]}}\
                 .l>i{{height:10px}}</style><div class=l><i id=c style='grid-area:content'></i><i id=l style='grid-area:left-sidebar'></i>\
                 <i id=r style='grid-area:right-sidebar'></i><i id=f style='grid-column:full-start / full-end'></i></div>"
            ),
            1280.0,
        );
        // 1280 - 600 - 40 = 640 → sidebars 320 each
        // there are no row names, so `grid-area: <name>` rows resolve to the first implicit line (row 2);
        // the auto-placed full-width item takes the free first row
        assert_eq!(xywh(&b["l"]), (0.0, 10.0, 320.0, 10.0));
        assert_eq!(xywh(&b["c"]), (340.0, 10.0, 600.0, 10.0));
        assert_eq!(xywh(&b["r"]), (960.0, 10.0, 320.0, 10.0));
        assert_eq!(xywh(&b["f"]), (0.0, 0.0, 1280.0, 10.0));
    }

    #[test]
    fn display_contents_children_become_items() {
        let b = by_id(
            &format!(
                "{BODY}<div style='display:grid;grid-template-columns:50px 1fr;grid-template-areas:\"side head\" \"side body\"'>\
                 <i id=s style='grid-area:side;height:40px'></i>\
                 <main id=m style='display:contents;padding:9px;background:red'><i id=h style='grid-area:head;height:10px'></i><i id=b style='grid-area:body;height:10px'></i></main></div>"
            ),
            200.0,
        );
        assert_eq!(xywh(&b["h"]), (50.0, 0.0, 150.0, 10.0));
        // the spanning sidebar's extra 20px is shared by both auto rows
        assert_eq!(xywh(&b["b"]), (50.0, 20.0, 150.0, 10.0));
        assert!(!b.contains_key("m"), "display: contents generates no box");
    }

    #[test]
    fn style_track_parsing() {
        use alnilam_style::{Breadth, Dim, RepeatCount, TrackItem};
        let d = Document::parse(
            "<style>div{display:grid;grid-template-columns:[full-start] minmax(0, 1fr) repeat(auto-fill, minmax(10em, 1fr)) fit-content(20%) [full-end];grid-area:2 / 1 / span 2}</style><div></div>",
        );
        let mut e = StyleEngine::default();
        for s in author_sheets(&d) {
            e.add_sheet(s);
        }
        let m = e.compute(&d);
        let s = m.get(d.find("div").unwrap_or(Document::ROOT)).cloned().unwrap_or_else(ComputedStyle::initial);
        assert_eq!(s.display, Display::Grid);
        let g = s.grid.as_deref().cloned().unwrap_or_default();
        assert_eq!(g.columns.len(), 5, "names, three tracks, names: {:?}", g.columns);
        assert_eq!(g.columns[0], TrackItem::Names(vec!["full-start".into()]));
        match &g.columns[2] {
            TrackItem::Repeat(RepeatCount::AutoFill, t) => assert_eq!((t[0].min, t[0].max), (Breadth::Fixed(Dim::Px(160.0)), Breadth::Fr(1.0))),
            other => panic!("unexpected {other:?}"),
        }
        let p = s.grid_item.as_deref().cloned().unwrap_or_default();
        assert_eq!(
            (p.row_start, p.col_start, p.row_end, p.col_end),
            (GridLine::Line(2), GridLine::Line(1), GridLine::Span(2), GridLine::Auto)
        );
    }
}
