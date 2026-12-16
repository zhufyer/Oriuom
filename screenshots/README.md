# Screenshots by engine version

Every image here was produced by the Alnilam engine itself (no browser involved):
`oriuom-shell <url> out.png --width 1280`. Images are cropped to the top 1600 px
and colour-quantized to keep the repository small; full-length renders are in
`v0.3.0/full/` (downscaled to 640 px wide).

Rendered on 2026-12-16 from the live sites. Pages change over time, so a re-render
may look different. Third-party page content belongs to its owners (see
[`../THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md)).

## v0.5.0 — Sprint 5 (CSS Grid, streaming, sticky & stacking, presentational attributes)

Rendered on 2026-12-17. Side-by-side v0.4.0 / v0.5.0 pairs are in [`v0.5.0/compare/`](v0.5.0/compare/).

| Page | Preview | What changed since v0.4.0 | Notes |
|---|---|---|---|
| [rust-lang.org](https://www.rust-lang.org) | [<img src="v0.5.0/rust-lang.png" width="240">](v0.5.0/rust-lang.png) | Unchanged layout ([compare](v0.5.0/compare/rust-lang.png)) | Language `<select>` still shows as text |
| [en.wikipedia — Rust](https://en.wikipedia.org/wiki/Rust_(programming_language)) | [<img src="v0.5.0/en-wikipedia.png" width="240">](v0.5.0/en-wikipedia.png) | **Vector 2022 grid layout**: title above the article, infobox beside the text ([compare](v0.5.0/compare/en-wikipedia.png)) | |
| [fa.wikipedia — Rust article](https://fa.wikipedia.org/wiki/%D8%B1%D8%A7%D8%B3%D8%AA_(%D8%B2%D8%A8%D8%A7%D9%86_%D8%A8%D8%B1%D9%86%D8%A7%D9%85%D9%87%E2%80%8C%D9%86%D9%88%DB%8C%D8%B3%DB%8C)) | [<img src="v0.5.0/fa-wikipedia.png" width="240">](v0.5.0/fa-wikipedia.png) | Same grid page layout, right-to-left ([compare](v0.5.0/compare/fa-wikipedia.png)) | |
| [python.org](https://www.python.org) | [<img src="v0.5.0/python.png" width="240">](v0.5.0/python.png) | **News and event dates no longer overlap their titles** ([compare](v0.5.0/compare/python.png)) | Search field and "Socialize" menu still drawn open (needs JavaScript) |
| [Hacker News](https://news.ycombinator.com) | [<img src="v0.5.0/hacker-news.png" width="240">](v0.5.0/hacker-news.png) | **Orange header bar** and beige story table from `bgcolor`/`width`/`cellpadding`; list no longer centred (quirks-mode table `text-align`) ([compare](v0.5.0/compare/hacker-news.png)) | Story rows a little taller than in Chrome; table not centred inside `<center>` |
| [MDN — grid-template-columns](https://developer.mozilla.org/en-US/docs/Web/CSS/grid-template-columns) | [<img src="v0.5.0/mdn.png" width="240">](v0.5.0/mdn.png) | **Three-column grid layout** (sidebar, article, table of contents) from named grid lines and `display: contents` | The interactive "Try it" example is a web component (needs JavaScript) |
| [examples/grid.html](../examples/grid.html) | [<img src="v0.5.0/grid-demo.png" width="240">](v0.5.0/grid-demo.png) | Grid areas, `repeat(auto-fill, minmax())`, spans, negative lines, `place-items` | Local demo page |
| [examples/sticky.html](../examples/sticky.html) | [<img src="v0.5.0/sticky-demo.png" width="240">](v0.5.0/sticky-demo.png) | `position: sticky` header and sidebar, `z-index`, `opacity` stacking contexts, `transform`, fixed footer. Left: `--scroll-y 0`, right: `--scroll-y 700` (viewport 900×600) | Local demo page |

## v0.4.0 — Sprint 4 (SVG & WebP, positioning & z-index, ::before/::after, italics)

| Site | Preview | What changed since v0.3.0 | Notes |
|---|---|---|---|
| [rust-lang.org](https://www.rust-lang.org) | [<img src="v0.4.0/rust-lang.png" width="240">](v0.4.0/rust-lang.png) | **SVG logo and the four domain icons are drawn** (inline `<svg>` and `<img src=*.svg>`) | Language `<select>` still shows as text |
| [en.wikipedia — Rust](https://en.wikipedia.org/wiki/Rust_(programming_language)) | [<img src="v0.4.0/en-wikipedia.png" width="240">](v0.4.0/en-wikipedia.png) | Wikipedia **SVG wordmark**, *italic* hatnote and terms, `[ edit ]` brackets from `::before`/`::after`, infobox kept above the positioned page container | |
| [fa.wikipedia — main page](https://fa.wikipedia.org/) | [<img src="v0.4.0/fa-wikipedia-main.png" width="240">](v0.4.0/fa-wikipedia-main.png) | Small SVG icons in the portal boxes now appear | |
| [fa.wikipedia — «راست»](https://fa.wikipedia.org/wiki/%D8%B1%D8%A7%D8%B3%D8%AA_(%D8%B2%D8%A8%D8%A7%D9%86_%D8%A8%D8%B1%D9%86%D8%A7%D9%85%D9%87%E2%80%8C%D9%86%D9%88%DB%8C%D8%B3%DB%8C)) | [<img src="v0.4.0/fa-wikipedia.png" width="240">](v0.4.0/fa-wikipedia.png) | Wordmark and SVG icons; generated content | |
| [python.org](https://www.python.org) | [<img src="v0.4.0/python.png" width="240">](v0.4.0/python.png) | SVG logo; header boxes positioned against their real containing block | **Partial**: news dates still overlap titles |
| [gnu.org](https://www.gnu.org) | [<img src="v0.4.0/gnu.png" width="240">](v0.4.0/gnu.png) | Persian RTL page as before, with SVG/WebP images where used | |
| [lite.cnn.com](https://lite.cnn.com) | [<img src="v0.4.0/lite-cnn.png" width="240">](v0.4.0/lite-cnn.png) | Unchanged (already correct) | |
| [Hacker News](https://news.ycombinator.com) | [<img src="v0.4.0/hacker-news.png" width="240">](v0.4.0/hacker-news.png) | SVG "Y" logo | Orange header bar still missing (table sizing) |
| [info.cern.ch](http://info.cern.ch) | [<img src="v0.4.0/info-cern.png" width="240">](v0.4.0/info-cern.png) | Unchanged | |
| [example.com](https://example.com) | [<img src="v0.4.0/example.png" width="240">](v0.4.0/example.png) | Unchanged | |

## v0.3.0 — Sprint 3 (networking, external CSS, flexbox, tables, floats)

| Site | Preview | What works | Notes |
|---|---|---|---|
| [fa.wikipedia — «راست (زبان برنامه‌نویسی)»](https://fa.wikipedia.org/wiki/%D8%B1%D8%A7%D8%B3%D8%AA_(%D8%B2%D8%A8%D8%A7%D9%86_%D8%A8%D8%B1%D9%86%D8%A7%D9%85%D9%87%E2%80%8C%D9%86%D9%88%DB%8C%D8%B3%DB%8C)) | [<img src="v0.3.0/fa-wikipedia.png" width="240">](v0.3.0/fa-wikipedia.png) | Full RTL layout, Persian shaping, external Wikipedia CSS, infobox table with the Rust logo, floated images (Tux), links, superscript references, Persian digits | Some infobox labels wrap tightly; [full page](v0.3.0/full/fa-wikipedia-full.png) |
| [fa.wikipedia — main page](https://fa.wikipedia.org/) | [<img src="v0.3.0/fa-wikipedia-main.png" width="240">](v0.3.0/fa-wikipedia-main.png) | Two-column RTL portal boxes, coloured headers, photos, lists with markers | Calligraphic welcome banner and photos render; a few small icons (SVG) are missing and one box header overlaps its text |
| [en.wikipedia — Rust (programming language)](https://en.wikipedia.org/wiki/Rust_(programming_language)) | [<img src="v0.3.0/en-wikipedia.png" width="240">](v0.3.0/en-wikipedia.png) | Article text, hatnote, floated infobox with logo and photo, headings, links, references | Close to the real layout; page is 30,590 px tall, [first 12,000 px](v0.3.0/full/en-wikipedia-full.png) |
| [rust-lang.org](https://www.rust-lang.org) | [<img src="v0.3.0/rust-lang.png" width="240">](v0.3.0/rust-lang.png) | Hero, coloured flexbox sections, card grid, buttons, headings | SVG logo not drawn; the language `<select>` shows as plain text; web fonts fall back to DejaVu |
| [MDN — HTML](https://developer.mozilla.org/en-US/docs/Web/HTML) | [<img src="v0.3.0/mdn-html.png" width="240">](v0.3.0/mdn-html.png) | Article content, headings, inline `<code>`, link lists | Header/sidebar flattened into plain links (needs Grid and JS) |
| [gnu.org](https://www.gnu.org) | [<img src="v0.3.0/gnu.png" width="240">](v0.3.0/gnu.png) | Served in **Persian** by the site's language negotiation: RTL layout, Persian text, images, boxed sections | Good real-world RTL test; one banner shows a literal `&ldquo;` entity |
| [lite.cnn.com](https://lite.cnn.com) | [<img src="v0.3.0/lite-cnn.png" width="240">](v0.3.0/lite-cnn.png) | Clean text-only news list, links, headings | Renders essentially as intended |
| [Hacker News](https://news.ycombinator.com) | [<img src="v0.3.0/hacker-news.png" width="240">](v0.3.0/hacker-news.png) | Story list, ranks, links, metadata lines (table layout) | Orange header bar missing and the table is centred; known table-sizing gap |
| [info.cern.ch](http://info.cern.ch) | [<img src="v0.3.0/info-cern.png" width="240">](v0.3.0/info-cern.png) | The first website: heading, list, links | Fetched over plain HTTP; the HTTPS certificate of this site had expired at render time and Alnilam correctly refused it |
| [example.com](https://example.com) | [<img src="v0.3.0/example.png" width="240">](v0.3.0/example.png) | `light-dark()` background, `vh` padding, centred text | Matches the reference rendering |
| [python.org](https://www.python.org) | [<img src="v0.3.0/python.png" width="240">](v0.3.0/python.png) | Content blocks, text, links | **Partial**: header and menu overlap (absolute positioning approximated, SVG logo missing) |

**Tried and dropped:** github.com/servo/servo (page came out blank: content relies
on layout features we don't support yet; first attempt also hit an HTTP 502),
w3.org (navigation menus expanded into a long unstyled list: needs Grid and hidden
menus via JS), text.npr.org (server answered HTTP 403 to our client).

## v0.2.0 — Sprint 2 (Persian shaping, RTL, bidi, inline-block, images)

| Page | Preview | What works | Notes |
|---|---|---|---|
| `examples/rtl.html` | [<img src="v0.2.0/rtl.png" width="240">](v0.2.0/rtl.png) | Persian shaping with Vazirmatn, RTL, bidi, inline-block buttons, attribute & structural selectors, PNG images, `@media` | Local test page |
| `examples/hello.html` | [<img src="v0.2.0/hello.png" width="240">](v0.2.0/hello.png) | Same page as v0.1, re-rendered with the shaping text stack | |
| fa.wikipedia «راست» **without CSS** | [<img src="v0.2.0/fa-wikipedia-no-css.png" width="240">](v0.2.0/fa-wikipedia-no-css.png) | Real Persian article body rendered with only the built-in user-agent stylesheet | v0.2 had no networking or external CSS |

## v0.1.0 — Sprint 1 (first complete pipeline)

| Page | Preview | What works | Notes |
|---|---|---|---|
| `examples/hello.html` | [<img src="v0.1.0/hello.png" width="240">](v0.1.0/hello.png) | HTML parse → DOM → cascade → block layout → line breaking → parallel raster → PNG | The very first Alnilam render |
