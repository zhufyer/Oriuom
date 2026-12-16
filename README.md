<p align="center">
  <img src="brand/oriuom-mark.svg" alt="Oriuom logo" width="112">
  &nbsp;&nbsp;
  <img src="brand/alnilam-icon.svg" alt="Alnilam logo" width="112">
</p>

<h1 align="center">Oriuom · Alnilam engine</h1>

<p align="center"><b>Light on the machine. Fast on the web.</b><br>
<span dir="rtl">سبک برای سیستم، سریع برای وب.</span></p>

<p align="center">
  <a href="CHANGELOG.md"><img alt="version" src="https://img.shields.io/badge/version-0.3.0-3D7BFF"></a>
  <a href="LICENSE.md"><img alt="license" src="https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-9F8BFF"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2021-orange?logo=rust">
  <img alt="status" src="https://img.shields.io/badge/status-engine%20preview-FFB547">
  <a href="https://zhufyer.github.io/Oriuom/"><img alt="website" src="https://img.shields.io/badge/site-zhufyer.github.io%2FOriuom-0B1026"></a>
</p>

<p align="center"><a href="#english">English</a> · <a href="#فارسی">فارسی</a> · <a href="https://zhufyer.github.io/Oriuom/">Website</a> · <a href="docs/USER-GUIDE.en.md">User guide</a></p>

---

## English

**Oriuom** is an independent web browser written from scratch in Rust.
**Alnilam**, named after the bright middle star of Orion's belt, is its rendering
engine: it downloads a page, parses HTML and CSS, lays it out and paints it, with
**Persian and right-to-left text as a first-class citizen** and a focus on
low memory use and speed.

> **Status: 0.3.0 is an early engine preview.** It renders real websites to PNG
> images. There is no JavaScript and no interactive window yet.

### Screenshots (rendered by Alnilam 0.3.0)

| Persian Wikipedia (RTL) | English Wikipedia | rust-lang.org |
|---|---|---|
| [<img src="screenshots/v0.3.0/fa-wikipedia.png" width="270">](screenshots/v0.3.0/fa-wikipedia.png) | [<img src="screenshots/v0.3.0/en-wikipedia.png" width="270">](screenshots/v0.3.0/en-wikipedia.png) | [<img src="screenshots/v0.3.0/rust-lang.png" width="270">](screenshots/v0.3.0/rust-lang.png) |

| fa.wikipedia main page | gnu.org (served in Persian) | Sprint 2 RTL demo (v0.2.0) |
|---|---|---|
| [<img src="screenshots/v0.3.0/fa-wikipedia-main.png" width="270">](screenshots/v0.3.0/fa-wikipedia-main.png) | [<img src="screenshots/v0.3.0/gnu.png" width="270">](screenshots/v0.3.0/gnu.png) | [<img src="screenshots/v0.2.0/rtl.png" width="270">](screenshots/v0.2.0/rtl.png) |

Full gallery by version, with honest notes on what works and what doesn't:
**[screenshots/](screenshots/README.md)**.

### Features (0.3.0)

- **Own network stack:** HTTP/1.1 over TLS 1.2/1.3 (rustls), redirects, chunked,
  gzip/deflate/brotli, in-memory cache, charset detection, proxy support.
- **HTML5** streaming tokenizer and tree builder, arena DOM, preload scanner.
- **CSS:** external stylesheets, `@import`, `@media`, `@supports`, custom properties
  (`var()`), `calc()`, rich selectors (`:is`, `:not`, `:nth-*`, sibling combinators, attributes).
- **Layout:** block, inline, inline-block, **flexbox (basic)**, **tables**, **floats**,
  lists with markers, `white-space`, `vertical-align`.
- **Persian & RTL:** rustybuzz shaping, ZWNJ, Unicode bidi (UAX #9), Persian list
  numbering, embedded **Vazirmatn** font.
- **Images:** PNG/JPEG, fetched and decoded in parallel.
- **Paint:** display list and a parallel software rasterizer to PNG.
- **Safety & quality:** `forbid(unsafe_code)` in every crate, 63 tests, clippy-clean, CI on Linux/macOS/Windows.

Not yet: JavaScript, interactive window, GPU rendering, SVG, WebP/AVIF/GIF,
CSS Grid, web fonts, `::before`/`::after`, z-index.

### Quick start

```bash
# 1. install Rust: https://rustup.rs
git clone https://github.com/zhufyer/Oriuom.git && cd Oriuom
cargo build --release

# 2. render pages to PNG
cargo run --release -p oriuom-shell -- https://example.com example.png --width 1280
cargo run --release -p oriuom-shell -- https://fa.wikipedia.org/ fa.png --width 1280 --max-height 8000
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900 --dark
cargo run --release -p oriuom-shell -- --bench      # engine benchmark
```

Flags: `--width`, `--height` (viewport for media/vh), `--max-height` (PNG cap,
default 30000, max 60000), `--dark`, `--hover ID`. `HTTPS_PROXY`/`HTTP_PROXY`/`NO_PROXY` are honoured.
Not a developer? Read the **[plain-language user guide](docs/USER-GUIDE.en.md)**.

### Roadmap

| Phase | | |
|---|---|---|
| 0.1 | ✅ | First pipeline: HTML → CSS → layout → paint |
| 0.2 | ✅ | Persian shaping, RTL/bidi, inline-block, selectors, `@media`, images, CI |
| 0.3 | ✅ | Networking + TLS, external CSS, network images, preload scanner, lists, flexbox, tables, floats, performance |
| next | ⏭ | GPU raster (wgpu), compositor thread, real window with scrolling, CSS Grid, positioning, SVG/WebP/GIF, web fonts, HTTP/2 |
| later | | JavaScript & DOM APIs → multi-process sandbox → full web platform → the Oriuom browser product |

Details: [docs/01-roadmap.md](docs/01-roadmap.md) · history: [CHANGELOG.md](CHANGELOG.md).

### Documentation

| | |
|---|---|
| [docs/USER-GUIDE.en.md](docs/USER-GUIDE.en.md) · [فارسی](docs/USER-GUIDE.md) | Plain-language guide for everyone |
| [docs/00-identity.md](docs/00-identity.md) · [brand/](brand/README.md) | Identity, principles, brand guide, logos |
| [docs/01-roadmap.md](docs/01-roadmap.md) | Phase-by-phase roadmap with exit criteria |
| [docs/02-architecture.md](docs/02-architecture.md) | Engine architecture and render pipeline |
| [docs/03-features.md](docs/03-features.md) | Feature matrix vs. Chrome / Safari / Firefox |
| [docs/04-performance-budget.md](docs/04-performance-budget.md) | RAM / CPU / GPU / load-time budgets |
| [docs/06-sprint-0.md](docs/06-sprint-0.md) | Sprint log with measurements |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to contribute (includes CLA) |

Technical docs in `docs/` are currently written in Persian.

### Code layout

```
crates/
  alnilam-base        core types, string interning, errors
  alnilam-net         HTTP/1.1 + TLS client, cache, charset, proxy
  alnilam-html        streaming HTML5 tokenizer and tree builder
  alnilam-dom         arena-based DOM
  alnilam-css         CSS parser, selectors, @media/@supports/@import, var(), calc()
  alnilam-text        fonts, shaping (rustybuzz), bidi, Persian/Latin fallback
  alnilam-image       PNG/JPEG decoding (parallel)
  alnilam-style       cascade with rule index and ancestor Bloom filter
  alnilam-layout      block / inline / flex / table / float
  alnilam-paint       display list and rasterization
  alnilam-compositor  layers and compositing (GPU, planned)
  alnilam-js          bridge to a JavaScript engine (planned)
  alnilam-engine      pipeline orchestration, resource loader, preload scanner
  oriuom-shell        headless driver (window coming next)
```

### License

**Source-available, not OSI "open source".** Oriuom and Alnilam are licensed under the
**[PolyForm Noncommercial License 1.0.0](LICENSE.md)**:

- ✅ Free for personal use, study, research, hobby projects, education and noncommercial organizations.
- ❌ **Commercial use is not permitted** without a separate paid license. See [COMMERCIAL.md](COMMERCIAL.md).

Third-party components keep their own licenses (Vazirmatn: SIL OFL 1.1; html5lib-tests: MIT); see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Copyright © 2026 [**zhufyer**](https://github.com/zhufyer). All rights reserved except as granted by the license.

---

<div dir="rtl">

## فارسی

**Oriuom (اوریوم)** یک مرورگر وب مستقل است که از صفر با زبان Rust نوشته می‌شود.
**Alnilam (النیلام)** — به نام ستاره‌ی درخشان وسط کمربند اوریون — موتور رندر آن است:
صفحه را دانلود می‌کند، HTML و CSS را تجزیه می‌کند، می‌چیند و رسم می‌کند؛ با
**پشتیبانی درجه‌یک از فارسی و راست‌به‌چپ** و تمرکز بر مصرف کم حافظه و سرعت.

> **وضعیت: نسخه‌ی ۰٫۳٫۰ پیش‌نمایش اولیه‌ی موتور است.** سایت‌های واقعی را به تصویر PNG تبدیل می‌کند.
> هنوز جاوااسکریپت و پنجره‌ی تعاملی ندارد.

### ویژگی‌ها (۰٫۳٫۰)

- **پشته‌ی شبکه‌ی اختصاصی:** HTTP/1.1 روی TLS (rustls)، redirect، فشرده‌سازی، کش، تشخیص charset، پروکسی
- **HTML5** و DOM آرنایی، preload scanner
- **CSS:** stylesheet خارجی، `@import`، `@media`، `@supports`، `var()`، `calc()` و selectorهای غنی
- **چیدمان:** block، inline، inline-block، **flexbox پایه**، **جدول**، **float**، فهرست با مارکر
- **فارسی و راست‌به‌چپ:** شکل‌دهی با rustybuzz، نیم‌فاصله، الگوریتم دوجهتی یونیکد، شماره‌گذاری فارسی فهرست‌ها، فونت **وزیرمتن** داخلی
- **تصاویر** PNG/JPEG با دریافت و decode موازی
- **امنیت و کیفیت:** `forbid(unsafe_code)` در همه‌ی crateها، ۶۳ تست سبز، CI روی لینوکس/مک/ویندوز

### شروع سریع

</div>

```bash
git clone https://github.com/zhufyer/Oriuom.git && cd Oriuom
cargo build --release
cargo run --release -p oriuom-shell -- https://fa.wikipedia.org/ fa.png --width 1280 --max-height 8000
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900 --hover btn
```

<div dir="rtl">

اگر برنامه‌نویس نیستید، **[راهنمای ساده‌ی کاربر](docs/USER-GUIDE.md)** را بخوانید.
گالری کامل تصاویر به تفکیک نسخه: **[screenshots/](screenshots/README.md)** · تاریخچه‌ی تغییرات: [CHANGELOG.md](CHANGELOG.md) · نقشه‌ی راه: [docs/01-roadmap.md](docs/01-roadmap.md)

### مجوز

این پروژه **source-available (کد در دسترس)** است، نه «متن‌باز» به تعریف OSI. مجوز:
**[PolyForm Noncommercial 1.0.0](LICENSE.md)**

- ✅ استفاده‌ی شخصی، آموزشی، پژوهشی و غیرتجاری رایگان است.
- ❌ **استفاده‌ی تجاری بدون مجوز جداگانه و پولی ممنوع است.** ([COMMERCIAL.md](COMMERCIAL.md))

حق نشر © ۲۰۲۶ [**zhufyer**](https://github.com/zhufyer). تمام حقوق محفوظ است، مگر آنچه مجوز اجازه داده است.

</div>
