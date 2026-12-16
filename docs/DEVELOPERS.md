# Oriuom for developers

*Technical notes for people who want to build, test or contribute to Oriuom and its
engine, Alnilam. Looking for the plain-language overview? See the [README](../README.md)
or the [website](https://zhufyer.github.io/Oriuom/).*

[فارسی ↓](#راهنمای-برنامه‌نویسان-فارسی)

**Oriuom** is an independent web browser written from scratch in **Rust**.
**Alnilam** is its rendering engine: it downloads a page, parses HTML and CSS, lays it out
and paints it, with Persian and right-to-left text as a first-class citizen and a focus on
low memory use and speed.

> **Status: 0.5.0 (in progress) is an early engine preview.** It renders real websites to PNG images.
> There is no JavaScript and no interactive window yet.

<p>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2021-orange?logo=rust">
  <img alt="status" src="https://img.shields.io/badge/status-engine%20preview-FFB547">
  <img alt="license" src="https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-9F8BFF">
</p>

## Features (0.5.0)

- **Own network stack:** HTTP/1.1 over TLS 1.2/1.3 (rustls), redirects, chunked,
  gzip/deflate/brotli, in-memory cache, charset detection, proxy support.
- **HTML5** streaming tokenizer and tree builder, arena DOM, preload scanner.
- **CSS:** external stylesheets, `@import`, `@media`, `@supports`, custom properties
  (`var()`), `calc()`, rich selectors (`:is`, `:not`, `:nth-*`, sibling combinators, attributes).
- **Layout:** block, inline, inline-block, **flexbox (basic)**, **CSS Grid** (tracks with
  `fr`/`minmax()`/`repeat(auto-fill|auto-fit)`, named areas and lines, auto-placement incl. `dense`,
  alignment), `display: contents`, **tables**, **floats**, lists with markers, `white-space`, `vertical-align`.
- **Persian & RTL:** rustybuzz shaping, ZWNJ, Unicode bidi (UAX #9), Persian list
  numbering, embedded **Vazirmatn** font.
- **Images:** PNG, JPEG, **WebP** and **SVG** (`<img>` and inline `<svg>`, via resvg), `srcset`/`sizes`; fetched and decoded in parallel.
- **Positioning:** relative/absolute/fixed (sticky as relative) with real containing blocks, `z-index` and stacking order.
- **Generated content:** `::before`/`::after` with `content` strings; italic text (synthetic oblique).
- **Paint:** display list and a parallel software rasterizer to PNG.
- **Performance:** styling, layout and painting use every CPU core; engine work for a full
  Wikipedia article is about 65–150 ms, the rest is network time.
- **Safety & quality:** `forbid(unsafe_code)` in every crate, 85 tests, html5lib conformance
  harness, benchmarks, clippy-clean, CI on Linux/macOS/Windows.

Not yet: JavaScript, interactive window, GPU rendering, AVIF/GIF, SVG text,
web fonts, `subgrid`.

## Build from source

There are no ready-made downloads yet. Building takes about 5 to 10 minutes the first time.

1. Install Rust (free, one time) from <https://rustup.rs>.
2. Get the code (or download the ZIP from GitHub: green **Code** button → **Download ZIP**):

```bash
git clone https://github.com/zhufyer/Oriuom.git && cd Oriuom
cargo build --release
```

3. Render pages to PNG:

```bash
cargo run --release -p oriuom-shell -- https://example.com example.png --width 1280
cargo run --release -p oriuom-shell -- https://fa.wikipedia.org/ fa.png --width 1280 --max-height 8000
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900 --dark
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900 --hover btn
cargo run --release -p oriuom-shell -- --bench      # engine benchmark
```

Open the PNG that appears in the folder with any image viewer.

| Flag | What it does |
|---|---|
| `--width 1280` | Viewport width in pixels |
| `--height N` | Viewport height (used for media queries and `vh`) |
| `--max-height 8000` | PNG height cap (default 30000, max 60000) |
| `--dark` | Request the page's dark theme (`prefers-color-scheme: dark`) |
| `--hover ID` | Render the element with this id in `:hover` state |

`HTTPS_PROXY` / `HTTP_PROXY` / `NO_PROXY` are honoured.

Linux tip: for the nicest Latin text install the DejaVu fonts (`sudo apt install fonts-dejavu`);
without them Oriuom falls back to its built-in font.

## Tests

```bash
cargo test --workspace --release
cargo test --release -p alnilam-html --test html5lib_tokenizer -- --nocapture   # conformance report
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings
```

## Technical roadmap

| Phase | | |
|---|---|---|
| 0.1 | ✅ | First pipeline: HTML → CSS → layout → paint |
| 0.2 | ✅ | Persian shaping, RTL/bidi, inline-block, selectors, `@media`, images, CI |
| 0.3 | ✅ | Networking + TLS, external CSS, network images, preload scanner, lists, flexbox, tables, floats, performance |
| 0.4 | ✅ | SVG & WebP, `srcset`, positioning with containing blocks, `z-index`, `::before`/`::after`, italics |
| 0.5 | 🚧 | CSS Grid, `display: contents`, streaming parse (in progress) |
| next | ⏭ | GPU raster (wgpu), compositor thread, real window with scrolling, GIF, web fonts, HTTP/2 |
| later | | JavaScript & DOM APIs → multi-process sandbox → full web platform → the Oriuom browser product |

Details: [01-roadmap.md](01-roadmap.md) · history: [CHANGELOG.md](../CHANGELOG.md).

## Code layout

```
crates/
  alnilam-base        core types, string interning, errors
  alnilam-net         HTTP/1.1 + TLS client, cache, charset, proxy
  alnilam-html        streaming HTML5 tokenizer and tree builder
  alnilam-dom         arena-based DOM
  alnilam-css         CSS parser, selectors, @media/@supports/@import, var(), calc()
  alnilam-text        fonts, shaping (rustybuzz), bidi, Persian/Latin fallback
  alnilam-image       PNG/JPEG/WebP/SVG decoding (parallel), srcset
  alnilam-style       cascade with rule index and ancestor Bloom filter
  alnilam-layout      block / inline / flex / table / float
  alnilam-paint       display list and rasterization
  alnilam-compositor  layers and compositing (GPU, planned)
  alnilam-js          bridge to a JavaScript engine (planned)
  alnilam-engine      pipeline orchestration, resource loader, preload scanner
  oriuom-shell        headless driver (window coming next)
```

## Documentation

| | |
|---|---|
| [00-identity.md](00-identity.md) · [brand/](../brand/README.md) | Identity, principles, brand guide, logos |
| [01-roadmap.md](01-roadmap.md) | Phase-by-phase roadmap with exit criteria |
| [02-architecture.md](02-architecture.md) | Engine architecture and render pipeline |
| [03-features.md](03-features.md) | Feature matrix vs. Chrome / Safari / Firefox |
| [04-performance-budget.md](04-performance-budget.md) | RAM / CPU / GPU / load-time budgets |
| [06-sprint-0.md](06-sprint-0.md) | Sprint log with measurements |
| [screenshots/](../screenshots/README.md) | Full gallery by version, with notes on what works |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | How to contribute (includes CLA) |

Technical docs in `docs/` are currently written in Persian.

## License

**Source-available, not OSI "open source".** Licensed under the
**[PolyForm Noncommercial License 1.0.0](../LICENSE.md)**: free for personal use, study,
research, hobby projects, education and noncommercial organizations; commercial use needs a
separate paid license ([COMMERCIAL.md](../COMMERCIAL.md)). Third-party components keep their
own licenses (Vazirmatn: SIL OFL 1.1; html5lib-tests: MIT); see
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

Copyright © 2026 [zhufyer](https://github.com/zhufyer).

---

<div dir="rtl">

## راهنمای برنامه‌نویسان (فارسی)

**Oriuom (اوریوم)** مرورگر وبی مستقل است که از صفر با زبان Rust نوشته می‌شود و
**Alnilam (النیلام)** موتور رندر آن است: صفحه را دانلود می‌کند، HTML و CSS را تجزیه می‌کند،
می‌چیند و رسم می‌کند؛ با پشتیبانی درجه‌یک از فارسی و راست‌به‌چپ.

> **وضعیت: نسخه‌ی ۰٫۴٫۰ پیش‌نمایش اولیه‌ی موتور است.** سایت‌های واقعی را به تصویر PNG تبدیل می‌کند؛ هنوز جاوااسکریپت و پنجره‌ی تعاملی ندارد.

### ویژگی‌های فنی (۰٫۴٫۰)

- **پشته‌ی شبکه‌ی اختصاصی:** HTTP/1.1 روی TLS (rustls)، redirect، فشرده‌سازی، کش، تشخیص charset، پروکسی
- **HTML5** و DOM آرنایی، preload scanner
- **CSS:** stylesheet خارجی، `@import`، `@media`، `@supports`، `var()`، `calc()` و selectorهای غنی
- **چیدمان:** block، inline، inline-block، flexbox پایه، جدول، float، فهرست با مارکر، positioning با containing block درست و `z-index`
- **تصاویر:** PNG، JPEG، WebP و SVG (هم `<img>` و هم `<svg>` درون صفحه)، انتخاب از `srcset`
- **محتوای تولیدی:** `::before`/`::after` با `content`، متن ایتالیک (oblique مصنوعی)
- **فارسی و راست‌به‌چپ:** شکل‌دهی با rustybuzz، نیم‌فاصله، الگوریتم دوجهتی یونیکد، شماره‌گذاری فارسی، فونت وزیرمتن داخلی
- **امنیت و کیفیت:** `forbid(unsafe_code)` در همه‌ی crateها، ۷۲ تست، CI روی لینوکس/مک/ویندوز

### ساختن از روی کد

۱. Rust را از <https://rustup.rs> نصب کنید. ۲. کد را بگیرید و بسازید. ۳. یک صفحه را به تصویر تبدیل کنید
(گزینه‌ها در جدول انگلیسی بالا آمده‌اند):

</div>

```bash
git clone https://github.com/zhufyer/Oriuom.git && cd Oriuom
cargo build --release
cargo run --release -p oriuom-shell -- https://fa.wikipedia.org/ fa.png --width 1280 --max-height 8000
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900 --dark
```

<div dir="rtl">

مستندات فنی: [نقشه‌ی راه](01-roadmap.md) · [معماری](02-architecture.md) · [ویژگی‌ها](03-features.md) ·
[بودجه‌ی کارایی](04-performance-budget.md) · [مشارکت](../CONTRIBUTING.md) · [تاریخچه](../CHANGELOG.md)

مجوز: [PolyForm Noncommercial 1.0.0](../LICENSE.md) — «کد در دسترس»، نه متن‌باز به تعریف OSI؛ استفاده‌ی تجاری نیازمند مجوز جداگانه است ([COMMERCIAL.md](../COMMERCIAL.md)).

</div>
