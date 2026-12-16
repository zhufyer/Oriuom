# Oriuom User Guide (plain English)

*For version 0.3.0. No engineering background needed.*
[فارسی](USER-GUIDE.md)

## What is Oriuom? What is Alnilam?

**Oriuom** is a new web browser being built from scratch.
**Alnilam** is its *engine*: the part that reads a web page (HTML and CSS) and
turns it into the picture you see on screen. Chrome has Blink, Safari has WebKit;
Oriuom has Alnilam.

The names come from the night sky: Orion is a famous constellation, and Alnilam is
the bright star in the middle of Orion's belt.

## Why is it different?

- **Light:** it is designed to use as little memory and battery as possible, so it
  stays usable on older laptops and with many tabs.
- **Fast:** the work of drawing a page is split across all your processor cores.
  On Wikipedia test pages, the engine's own work takes well under a fifth of a
  second; most of the waiting is the network.
- **Persian and right-to-left text are first-class:** joined Persian letters,
  half-spaces (نیم‌فاصله), mixed Persian/English sentences and right-to-left layout
  were built in from the start, not patched on later. The Persian font Vazirmatn
  comes built in.
- **Safer by design:** it is written in **Rust**, a programming language that
  prevents a whole family of memory bugs that cause many security problems in
  browsers. Every part of the engine forbids "unsafe" code.
- **Independent:** it is not a copy of Chrome or Firefox.

## Honest status: what 0.3.0 can and can't do

Version 0.3.0 is an **early engine preview**, not a browser you can use every day yet.

It **can**:
- download a real web page from the internet (including its styles and images),
- lay it out, including Persian right-to-left pages, tables, lists and simple flexible layouts,
- save the result as an **image (PNG)**.

It **can't yet**:
- open a window you can click and scroll (coming next),
- run JavaScript (so interactive sites, logins and web apps don't work),
- show SVG images, some newer image formats (WebP, AVIF, GIF), CSS Grid layouts or custom web fonts.

See real results in the [screenshots gallery](../screenshots/README.md).

## How to try it

There are no ready-made downloads yet, so you build it once from the source code.
It takes about 5 to 10 minutes.

**1. Install Rust** (free, one time) from <https://rustup.rs> and follow the instructions.

**2. Get the code**: download the ZIP from <https://github.com/zhufyer/Oriuom>
(green "Code" button → "Download ZIP") and unzip it, or use git:

```bash
git clone https://github.com/zhufyer/Oriuom.git
cd Oriuom
```

**3. Build it** (one time):

```bash
cargo build --release
```

**4. Render a page to an image:**

```bash
# a website
cargo run --release -p oriuom-shell -- https://example.com example.png --width 1280

# Persian Wikipedia
cargo run --release -p oriuom-shell -- https://fa.wikipedia.org/ fa.png --width 1280

# the included Persian demo page, in dark mode
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900 --dark
```

Open the PNG file that appears in the folder with any image viewer.

Useful options:

| Option | What it does |
|---|---|
| `--width 1280` | Width of the "screen" in pixels |
| `--max-height 8000` | Stop the image after this many pixels (long pages) |
| `--dark` | Ask the page for its dark theme, if it has one |

Tip for Linux: for the nicest English text, install the DejaVu fonts
(`sudo apt install fonts-dejavu`). Without them Oriuom uses its built-in font.

## FAQ

**Can I use it as my daily browser?**
Not yet. Version 0.3.0 only turns pages into images. A real window comes in the next phase.

**Is it free?**
Yes, for personal, educational and other non-commercial use. Companies that want to
use it commercially need a separate license ([COMMERCIAL.md](../COMMERCIAL.md)).

**Is it open source?**
The code is public and you can read, build and change it, but the license
(PolyForm Noncommercial) does not allow commercial use, so it is called
*source-available* rather than open source.

**Is it safe to try?**
Yes. It only downloads the page you give it and writes one image file. It doesn't
run any code from websites (no JavaScript yet).

**Why does a site look broken?**
The engine is young. Sites that rely on JavaScript, SVG graphics or CSS Grid will
look incomplete. Please report examples on GitHub; they help a lot.

**Does it collect my data?**
No. There is no telemetry and no account.

**Which systems does it work on?**
Linux, macOS and Windows (tested automatically on all three).

## Roadmap in simple words

1. ✅ **Draw simple pages** (0.1)
2. ✅ **Persian text and right-to-left** (0.2)
3. ✅ **Load real websites from the internet** (0.3, *you are here*)
4. ⏭ **A real window** you can scroll, drawing with the graphics card, modern layouts (Grid), SVG and more image types
5. **JavaScript**, so interactive sites and web apps work
6. **Security sandbox**: each site runs in its own protected box
7. **Video, audio and the full modern web**
8. **The Oriuom browser**: tabs, bookmarks, history, built-in tracker blocking, and sleeping tabs that save memory

Detailed technical plan: [docs/01-roadmap.md](01-roadmap.md).
