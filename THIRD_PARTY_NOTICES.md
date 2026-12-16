# Third-party notices

Oriuom / Alnilam itself is licensed under the PolyForm Noncommercial License 1.0.0
(see [LICENSE.md](LICENSE.md)). The following third-party materials keep their own
licenses, which are **not** changed by this project's license.

## Bundled in this repository

| Component | Where | License | Notes |
|---|---|---|---|
| **Vazirmatn** font (Regular, Bold) — © 2015 The Vazirmatn Project Authors | `assets/fonts/Vazirmatn-*.ttf` (embedded in the binary) | SIL Open Font License 1.1 — full text in [`assets/fonts/OFL.txt`](assets/fonts/OFL.txt) | <https://github.com/rastikerdar/vazirmatn> |
| **html5lib-tests** (tokenizer subset) — © 2006-2013 James Graham, Geoffrey Sneddon and contributors | `tests/html5lib/tokenizer/` | MIT — full text in [`tests/html5lib/tokenizer/LICENSE`](tests/html5lib/tokenizer/LICENSE) | Test data only; not part of the binary |

## Used at runtime but not bundled

| Component | License | Notes |
|---|---|---|
| **DejaVu Sans / DejaVu Sans Mono** fonts | Bitstream Vera / DejaVu free license (public-domain changes) | Read from the system (`/usr/share/fonts/...`) when present. Not redistributed by this project. |

## Rust crate dependencies

Fetched by Cargo at build time (see `Cargo.lock` for exact versions). All are under
permissive licenses (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 or similar),
including: `rustls`, `ring`, `webpki-roots` (CDLA-Permissive-2.0 / MPL-2.0 data),
`url`, `encoding_rs`, `flate2`, `miniz_oxide`, `brotli-decompressor`, `png`,
`jpeg-decoder`, `image-webp`, `resvg`, `usvg`, `tiny-skia`, `fontdue`, `rustybuzz`, `unicode-bidi`, `rayon`, `serde_json`.
Each crate's license is included in its source package on crates.io. To produce a
full list, run e.g. `cargo install cargo-about && cargo about generate about.hbs`
or `cargo tree --format "{p} {l}"`.

## Screenshots

Images in `screenshots/` show third-party websites rendered by Alnilam for the
purpose of demonstrating and testing the engine. The page content, names and logos
shown belong to their respective owners (Wikipedia/Wikimedia Foundation, CNN,
Rust Foundation, Y Combinator, Mozilla, GNU/FSF, CERN, Python Software
Foundation, IANA). They are not covered by this project's license. Wikipedia text is available under CC BY-SA 4.0
(<https://creativecommons.org/licenses/by-sa/4.0/>); the rendered pages are
<https://fa.wikipedia.org/wiki/راست_(زبان_برنامه‌نویسی)>, <https://fa.wikipedia.org/> and
<https://en.wikipedia.org/wiki/Rust_(programming_language)>.
