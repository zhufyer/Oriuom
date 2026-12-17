# Changelog

All notable changes to Oriuom and the Alnilam engine. Versions follow
[Semantic Versioning](https://semver.org/); while the version is `0.x`, any release
may contain breaking changes.

## [Unreleased] — Sprint 6 (in progress, branch `sprint-6`)

### Added
- **JavaScript**: pages' `<script>`s now run inside the engine on [Boa](https://boajs.dev), an
  ECMAScript engine written in Rust (new `alnilam-js` crate). Inline and `src` classic scripts run
  in document order before styling; the DOM stays in Alnilam's arena and JS reaches it through a
  small native surface plus a JS prelude: `Node`/`Element`/`Text`/`Document`, traversal and
  mutation (`append`, `insertBefore`, `remove`, `cloneNode`, `replaceChildren`…),
  `querySelector(All)`/`matches`/`closest` on Alnilam's own selector matcher, `innerHTML`/
  `outerHTML`/`insertAdjacentHTML`, attributes, `classList`, `style`, `dataset`, events with
  capture and bubbling, `DOMContentLoaded`/`load`, `setTimeout`/`setInterval`/
  `requestAnimationFrame`/`queueMicrotask` on a bounded virtual-time loop, `console`,
  `localStorage`. `Engine::scripting` turns it off; `LoadStats` reports scripts run and console
  output, and errors land in `stats.errors`. Example: `examples/scripting.html`
  (`screenshots/v0.6.0/scripting.png`).
- **2-D transforms are drawn in full**: `rotate()`, `skew()`, `skewX()`, `skewY()` and the general
  `matrix()` now paint (previously only translate/scale did). Transforms compose as a full affine
  matrix about the 50% 50% origin; a rotated/skewed stacking context is rasterized offscreen and
  resampled with bilinear filtering (antialiased edges, nested opacity and clips work inside).
  Angles accept `deg`, `rad`, `grad`, `turn`. Example: `examples/transforms.html`
  (`screenshots/v0.6.0/transforms.png`).
- **`<center>` / `text-align: -webkit-center`** now centres block-level children (tables, divs)
  that have no `auto` horizontal margins, as WebKit/Blink do; `align=center` on `div`, `p`,
  headings and table cells maps to it. Hacker News' 85%-wide main table is now centred
  (`screenshots/v0.6.0/hn-center.png`).

- **CSS background images and gradients**: `background-image: url()` (PNG, JPEG, WebP, SVG,
  including `data:` URLs) and `linear-gradient()` / `repeating-linear-gradient()` (angles, `to`
  sides and corners, positioned stops, premultiplied interpolation, legacy `-webkit-` syntax);
  `background-repeat` (`repeat`, `no-repeat`, `repeat-x`, `repeat-y`; `space`/`round` repeat),
  `background-position` (keywords, px, %, edge offsets such as `right 10px top`),
  `background-size` (`auto`, `cover`, `contain`, px, %), and the `background` shorthand with
  `position / size`. Stylesheet URLs resolve against the stylesheet; images referenced from
  inline `style` attributes are queued by the preload scanner and the streaming parser, others
  go through the shared fetch cache and are decoded in parallel. Painted with a tiled sampler
  (bilinear, wrapping on repeated axes) under the border box, positioned on the padding box.
  Example: `examples/backgrounds.html` (`screenshots/v0.6.0/backgrounds.png`).
- **Multiple background layers**: `background-image`, `-repeat`, `-position` (and `-position-x/-y`)
  and `-size` take comma-separated lists, as does the `background` shorthand (the color goes in the
  final layer). Layers are painted back to front, the first listed on top, over
  `background-color`; shorter lists repeat to the number of images. A list naming an image the
  engine cannot paint is ignored as a whole, keeping the cascaded value as a fallback.
- **`radial-gradient()` / `repeating-radial-gradient()`**: `circle` / `ellipse`, the size keywords
  `closest-side`, `farthest-side`, `closest-corner`, `farthest-corner` (default), explicit radii
  (a length for a circle, two length-percentages for an ellipse), `at <position>`, and the legacy
  `-webkit-radial-gradient(<position>, <shape> <size>, …)` syntax (`cover` / `contain`).
- **`conic-gradient()` / `repeating-conic-gradient()`** with `from <angle>`, `at <position>` and
  angle or percentage stops.
- **Root background propagation of images**: the background layers of the root element (or of
  `<body>` when the root has no background) now paint the whole canvas, positioned against the
  root element's box, as the color already did; that element no longer paints them again.
- `examples/transforms.html` gained nested rotate-in-rotate and skew-in-rotate cases.

- **Ancestor transforms compose into a rotated/skewed descendant**: a matrix-transformed box
  inside another is drawn with the combined `outer · inner` matrix (the outer group is split
  around it in paint order), so content is resampled once instead of once per level; a rotated
  box inside a `scale()`d ancestor now gets `S·L·S⁻¹` and a scaled translation (non-uniform scales
  were wrong before), and sticky/relative/translate offsets of ancestors move its origin.

### Fixed
- **Hacker News story rows no longer carry extra vertical space** (story pitch ~66 px → ~35 px,
  close to Chrome): a block inside inline content (HN's vote arrow `<div>` inside `<a>`) now sits
  in an anonymous block of its own height, without empty line boxes above and below it; a table
  row's own `height` is honoured as a minimum (HN's `<tr class="spacer" style="height:5px">`);
  and a shrink-to-fit table's max-content width now adds up its columns instead of taking the
  widest row, so subtext lines no longer wrap (`screenshots/v0.6.0/hn-rows.png`).

## [0.5.0] — unreleased · Sprint 5 — "modern layout"

Engine **Alnilam 0.5.0**, browser **Oriuom 0.5.0**. Sprint complete on branch `sprint-5`
(98 tests); not yet merged or released.

### Added
- **CSS Grid Layout** (`display: grid | inline-grid`):
  - tracks: lengths, percentages, `fr`, `auto`, `min-content`, `max-content`, `minmax()`,
    `fit-content()`, `repeat(N | auto-fill | auto-fit, …)` (empty auto-fit tracks collapse);
    implicit tracks from `grid-auto-rows` / `grid-auto-columns`
  - placement: line numbers (negative from the end), `span N`, named areas
    (`grid-template-areas` + `grid-area: name`), **named lines** (`[content-start] … [content-end]`,
    with `grid-area: content` resolving to them), `grid-row` / `grid-column` / `grid-area` shorthands
  - auto-placement with `grid-auto-flow: row | column [dense]` (sparse and dense)
  - track sizing: intrinsic contributions of single- and multi-span items, growth limits,
    maximizing, `fr` expansion for definite and indefinite sizes, stretching of `auto` tracks
  - `gap` / `row-gap` / `column-gap`, `justify-content` / `align-content`, `justify-items` /
    `justify-self`, `align-items` / `align-self`, `place-*` shorthands, auto margins, RTL
  - `grid-template` / `grid` shorthands (explicit and `auto-flow` forms)
- **`display: contents`**: the element generates no box; flex and grid containers adopt its
  children as items (MDN's page layout relies on it).
- **Streaming parse** (default for network pages): the HTML is charset-decoded and parsed
  *while it downloads* through an incremental HTML tokenizer (`alnilam_html::StreamTokenizer`),
  an incremental DOM builder (`alnilam_dom::StreamParser`) and streamed, incrementally
  content-decoded HTTP bodies (`Client::get_streaming`). Every `<link rel=stylesheet>` and `<img>`
  is queued to fetch workers the moment its tag is parsed, and stylesheets are parsed on the worker
  as soon as they arrive. The encoding is decided from the BOM, the `Content-Type` charset or a
  `<meta charset>` prescan of the first 1024 bytes (`alnilam_net::detect_html_encoding`).
  `oriuom-shell --no-stream` restores the download-then-parse path for comparison; the shell
  reports when the first subresource was requested, when the HTML finished and how many
  subresources still had to be fetched after the parse (`LoadStats::late_fetches`).

- **HTML presentational attributes** as zero-specificity hints between the UA sheet and author
  CSS: `bgcolor`, `width`, `height`, `align` (tables, cells, rows, blocks), `valign` (a row's
  value reaches its cells), `cellpadding`, `cellspacing`, `border`, `<font color>`. In quirks mode
  tables no longer inherit `text-align`. Hacker News now shows its orange header bar and a
  left-aligned story list.

- **`position: sticky`**, for real: the box is offset to stay inside the sticky view rectangle
  (the nearest scroll container's padding box, or the viewport at the render's scroll offset)
  inset by `top`/`right`/`bottom`/`left`, and never leaves its containing block. Its subtree
  moves with it.
- **Stacking contexts** for `opacity < 1`, `transform`, `position: fixed | sticky` and positioned
  boxes with an integer `z-index`, with CSS 2.1 Appendix E paint order inside each context.
  Positioned `z-index: auto` boxes are no longer treated as contexts: their descendants'
  `z-index` takes part in the enclosing context. Absolutely positioned boxes whose containing
  block lies outside an `opacity`/`transform` ancestor still paint inside that ancestor's context.
- **Group opacity**: `opacity` between 0 and 1 composites the whole subtree once
  (`DisplayItem::PushOpacity` / `PopOpacity`), so overlapping children do not show through each other.
- **`transform`**: `translate*`, `scale*` and axis-aligned `matrix()` are drawn (origin at the
  centre of the border box, percentages of the element's own size, functions composed in order);
  `rotate`/`skew`/3-D functions are parsed and still create a stacking context and containing
  block, but are not drawn yet. Transformed elements contain absolutely positioned and fixed descendants.
- `position: fixed` boxes are placed against the viewport (`Engine::viewport_height`) at
  `Engine::scroll_y`, so `bottom: 0` bars sit at the bottom of the screen instead of the page.
- `oriuom-shell --scroll-y N` renders only the viewport, scrolled down by N pixels;
  `alnilam_layout::layout_in_viewport` / `Viewport`, `Engine::raster_viewport`.
- `examples/sticky.html`: sticky header and sidebar, z-index, opacity groups, transforms, fixed footer.

### Fixed
- python.org: news and event dates no longer overlap their titles. An absolutely positioned
  box placed just before an inline-block was captured by the inline-block's isolated layout
  and positioned against the wrong containing block; regression test added.
- Absolutely positioned boxes with a shrink-to-fit width (e.g. `left: 50%; transform:
  translate(-50%, -50%)` centring) were as narrow as their padding: their own text was skipped
  as "out of flow" because text nodes share their parent's style.
- The preload scanner (and the streaming parser) now request the same `srcset` candidate the
  image pass loads; before, pages with `srcset` images fetched each of them twice
  (English Wikipedia: subresource time 2.4 s → 1.7 s).

### Changed
- `justify-content` / `align-content` now keep `normal`/`stretch` distinct from `start`
  (`Justify::Stretch`); flexbox treats it as `start` as before.
- Screenshots: `screenshots/v0.5.0/` now covers rust-lang.org, English and Persian Wikipedia,
  python.org, MDN, Hacker News and the grid demo, with v0.4.0 / v0.5.0 pairs in `compare/`.
- The README and the website are English-only; the Persian README moved to `docs/README.fa.md`.

## [0.4.0] — 2026-12-16 · Sprint 4 — "pictures, layers and decorations"

Engine **Alnilam 0.4.0**, browser **Oriuom 0.4.0**.

### Added
- **SVG**: `<img src=*.svg>` and inline `<svg>` rasterized with resvg/usvg + tiny-skia
  (no text, no external resources) at 2× density; SVG attribute/element casing restored
  after HTML parsing (`viewBox`, `linearGradient` …).
- **WebP** decoding (lossy and lossless, with alpha) via `image-webp`.
- **`srcset` / `sizes`** selection (`x` and `w` descriptors, `max-width`/`min-width` conditions).
- **Positioning**: absolute boxes use the nearest positioned ancestor's padding box as
  containing block; `fixed` uses the viewport; `right`/`bottom` and percentage insets.
- **`z-index` and stacking order**: positioned boxes paint after in-flow content, negative
  `z-index` below it, ordered by `z-index` then tree order; overflow clips are respected.
- **`::before` / `::after`** with `content` strings, quotes and CSS escapes (`"\201C"`);
  icon-font private-use glyphs are skipped.
- **Italic**: `font-style: italic|oblique` and UA italics (`em`, `i`, `cite` …), drawn as a
  synthetic 12° oblique with sub-pixel shear.

### Fixed
- Floats inside a positioned container stay in its layer (Wikipedia infobox).

### Not done this sprint
- CSS Grid, streaming parse (moved to Sprint 5).

## [0.3.0] — 2026-12-16 · Sprint 3 — "the engine goes online"

First public, source-available release. Engine **Alnilam 0.3.0**, browser **Oriuom 0.3.0**.

### Added
- **Networking (`alnilam-net`)**: own HTTP/1.1 client over TLS (rustls, ring,
  webpki roots), redirects, chunked transfer, gzip/deflate/brotli decoding,
  in-memory cache, charset detection (`encoding_rs`), `HTTP(S)_PROXY`/`NO_PROXY` support.
- **Load pages from the web**: `oriuom-shell` accepts `http(s)://` URLs directly.
- **External CSS** via `<link rel=stylesheet>` and `@import`, plus `@supports`,
  `var()` custom properties and `calc()`.
- **Network images** (PNG/JPEG) fetched in parallel.
- **Preload scanner**: stylesheets and images are discovered and requested while parsing.
- **Lists**: `list-style` markers (disc, circle, square, decimal and more), nested lists.
- **Flexbox (basic)**: row/column, wrap, `justify-content`, `align-items`, `gap`, `flex-grow/shrink/basis`.
- **Tables**: auto table layout, `colspan`, borders, cell padding.
- **Floats**: left/right floats with text wrapping and `clear`.
- `white-space`, `vertical-align`, sibling combinators (`+`, `~`), `:not()`, `:is()`,
  structural pseudo-classes; paired-bracket handling in bidi.
- `--max-height` cap for very tall pages (default 30000px, max 60000px).
- Branding (`brand/`), user guides, screenshots gallery, GitHub Pages site.

### Changed
- **Performance**: rule index + ancestor Bloom filter in the cascade; Latin benchmark
  style ~40ms → ~21ms, layout ~48ms → ~25–28ms, display list ~11ms → ~3.5ms.
- **License changed from MPL-2.0 to PolyForm Noncommercial 1.0.0** (source-available;
  commercial use requires a separate license — see `COMMERCIAL.md`).

### Quality
- 63 tests passing (62 unit tests + html5lib tokenizer harness with 2,488 cases),
  `rustfmt` and `clippy -D warnings` clean, `forbid(unsafe_code)` in every crate.

### Known limitations
- No JavaScript, no interactive window yet (renders pages to PNG images).
- No SVG, WebP/AVIF/GIF, `srcset`, `background-image`; no CSS Grid; approximate
  `position: absolute`; no `z-index`/stacking contexts; no `::before`/`::after`; no web fonts.

## [0.2.0] · Sprint 2 — Persian text, inline layout and images

### Added
- **Persian/Arabic text shaping** with rustybuzz (`alnilam-text`): joined letters,
  ZWNJ (half-space), ligatures, kerning. **Vazirmatn** font embedded; automatic
  per-word fallback (DejaVu for Latin, Vazirmatn for Arabic script).
- **RTL & bidi**: Unicode Bidirectional Algorithm (UAX #9) with per-line reordering,
  `direction: rtl`, `dir="rtl"`, `text-align: start/end`.
- **`inline-block`** with shrink-to-fit width; inline padding/border/background across lines.
- **Selectors**: `:hover`, `:first-child`, `:last-child`, `:only-child`, `:nth-child()`,
  `:root`, all attribute selectors.
- **`@media`** queries (width/height, `prefers-color-scheme`, `not`/`only`/`and`).
- Margin collapsing (parent–child), min/max width/height, percentage widths.
- **Images**: PNG and JPEG decoding in parallel (`alnilam-image`), `data:` URLs, intrinsic sizing.
- **html5lib-tests** tokenizer harness (59% pass, ratcheted baseline).
- **CI** on GitHub Actions: fmt, clippy, tests on Linux/macOS/Windows, sample renders.
- Shell flags `--dark`, `--hover ID`, `--height`. 43 tests passing.

## [0.1.0] · Sprint 1 — first complete pipeline

### Added
- Engine named **Alnilam**; crates renamed to `alnilam-*`.
- Streaming HTML tokenizer (state machine) and tree builder with implied tags.
- Arena-based DOM.
- CSS parser: type/class/id/descendant/child selectors, specificity, `!important`,
  shorthands, colors, units.
- Style: full cascade (UA < author < inline < important), inheritance, em/rem/%.
- Layout: block flow, auto margins, margin collapsing, line breaking, `text-align`.
- Paint: display list, parallel banded software rasterizer, real fonts, PNG output.
- 19 unit tests.

---

# تغییرات (فارسی)

## [0.3.0] — ۲۵ آذر ۱۴۰۵ · اسپرینت ۳ — «موتور آنلاین می‌شود»
نخستین انتشار عمومی (کد در دسترس). موتور **Alnilam 0.3.0** و مرورگر **Oriuom 0.3.0**.
- **شبکه**: کلاینت HTTP/1.1 اختصاصی روی TLS (rustls)، redirect، chunked، فشرده‌سازی gzip/deflate/brotli، کش حافظه، تشخیص charset، پشتیبانی از پروکسی.
- بارگذاری مستقیم صفحات از اینترنت با `oriuom-shell`.
- **CSS خارجی** (`<link>` و `@import`)، `@supports`، `var()` و `calc()`.
- **تصاویر شبکه‌ای** (PNG/JPEG) به‌صورت موازی؛ **preload scanner** برای کشف زودهنگام منابع.
- **فهرست‌ها** با مارکر، **Flexbox پایه**، **جدول‌ها**، **float** با پیچش متن.
- **کارایی**: style لاتین از ~۴۰ به ~۲۱ میلی‌ثانیه و layout از ~۴۸ به ~۲۵–۲۸ میلی‌ثانیه.
- **تغییر مجوز** از MPL-2.0 به PolyForm Noncommercial 1.0.0 (استفاده‌ی تجاری فقط با مجوز جداگانه).
- ۶۳ تست سبز. محدودیت‌ها: هنوز جاوااسکریپت و پنجره‌ی تعاملی ندارد؛ SVG، Grid و فونت‌های وب پشتیبانی نمی‌شوند.

## [0.2.0] · اسپرینت ۲ — متن فارسی، inline و تصاویر
- **شکل‌دهی متن فارسی** با rustybuzz، اتصال حروف، نیم‌فاصله؛ فونت **وزیرمتن** جاسازی‌شده.
- **راست‌به‌چپ و bidi** (الگوریتم دوجهتی یونیکد)، `direction: rtl`.
- `inline-block`، selectorهای جدید (`:hover`، `:nth-child` و صفت‌ها)، `@media`.
- تصاویر PNG/JPEG، آزمون‌های html5lib، **CI** روی لینوکس/مک/ویندوز. ۴۳ تست سبز.

## [0.1.0] · اسپرینت ۱ — نخستین پایپ‌لاین کامل
- نام‌گذاری موتور: **Alnilam**.
- توکنایزر و پارسر HTML، DOM آرنایی، پارسر CSS، cascade و ارث‌بری.
- layout بلوکی و شکستن خط، display list و rasterizer موازی، خروجی PNG. ۱۹ تست سبز.

[0.3.0]: https://github.com/zhufyer/Oriuom/releases/tag/v0.3.0
