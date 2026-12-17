//! Alnilam — the rendering engine behind the Oriuom browser.
//!
//! Pipeline: (network) → HTML → DOM → Style → Layout → Display List → Raster.
//! Each stage is timed so every change can be measured against the performance budget.
//!
//! Resource loading (`Engine::load_url`, and `Engine::load` for local files):
//! * **streaming** (default for URLs): the HTML is parsed *while it downloads*. Each body piece is
//!   charset-decoded and fed to an incremental tokenizer/tree builder; every `<link rel=stylesheet>`
//!   and `<img>` is queued to fetch workers the moment its tag is parsed, and stylesheets are parsed
//!   on the worker as soon as they arrive, so CSS download and parsing overlap the HTML download
//! * otherwise (local files, `streaming = false`) a **preload scanner** tokenizes the raw HTML for
//!   `<base>`, `<link rel=stylesheet>` and `<img>` and fetches them on worker threads while the DOM is built
//! * stylesheets are applied in document order together with `<style>` blocks; `@import` is followed
//!   (depth ≤ 4); `<link media>` is honoured
//! * images are fetched in parallel and decoded in parallel (rayon)
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use alnilam_css::MediaEnv;
use alnilam_css::{parse_media_query_list, parse_stylesheet, MediaQueryList, Stylesheet};
use alnilam_dom::StreamParser;
pub use alnilam_dom::{Document, NodeId};
pub use alnilam_layout::{ApproxMetrics, FontMetrics, Fragment, IntrinsicSizes};
use alnilam_net::{encoding_rs, BodySink};
pub use alnilam_net::{Client, Response, Url};
pub use alnilam_paint::{BgMap, BgPaint, Canvas, DisplayItem, FontSet, Image, ImageMap};
use alnilam_style::{style_text, StyleEngine, StyleMap};

pub const ENGINE_NAME: &str = "Alnilam";
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Hard ceiling for rasterized page height (memory safety: 900 × 60000 × 4 B ≈ 216 MB).
pub const MAX_CANVAS_HEIGHT: usize = 60_000;

#[derive(Debug, Default, Clone)]
pub struct Timings {
    /// Fetching the HTML document (network or disk).
    pub net_html: Duration,
    pub parse: Duration,
    /// Time spent waiting for subresources after parsing finished (fetches overlap the parse).
    pub net_resources: Duration,
    /// Parsing stylesheets (external + `<style>`).
    pub css: Duration,
    /// Parallel image decode.
    pub images: Duration,
    pub style: Duration,
    pub layout: Duration,
    pub display_list: Duration,
    pub raster: Duration,
    /// Running the page's scripts (Boa) and their timers.
    pub script: Duration,
    /// The document was parsed while downloading: `parse` overlaps `net_html` (and is inside it).
    pub streamed: bool,
}

impl Timings {
    /// Wall-clock total (overlapping streamed parse time is counted once).
    pub fn total(&self) -> Duration {
        let parse = if self.streamed { Duration::ZERO } else { self.parse };
        self.net_html + parse + self.net_resources + self.script + self.css + self.images + self.style + self.layout + self.display_list + self.raster
    }
}

/// What the loader fetched.
#[derive(Debug, Default, Clone)]
pub struct LoadStats {
    pub url: Option<String>,
    pub encoding: &'static str,
    pub html_bytes: usize,
    pub stylesheets: usize,
    pub css_bytes: usize,
    pub css_rules: usize,
    pub images_found: usize,
    pub images_loaded: usize,
    pub image_bytes: usize,
    /// Resources the preload scanner (or the streaming parser) discovered before the DOM was built.
    pub preloaded: usize,
    /// Streaming load: time from the request to the first subresource request, and to the last HTML byte.
    pub first_subresource_at: Option<Duration>,
    pub html_done_at: Option<Duration>,
    /// Body pieces the streamed HTML arrived in.
    pub html_chunks: usize,
    /// Subresources nobody had requested before the DOM was finished (fetched afterwards, on the
    /// critical path): stylesheets and images the scanner/streamer missed, and `@import`s.
    pub late_fetches: usize,
    pub errors: Vec<String>,
    /// Scripts executed, and what they printed to `console`.
    pub scripts: usize,
    pub console: Vec<String>,
}

pub struct Page {
    pub dom: Document,
    pub styles: StyleMap,
    pub fragments: Vec<Fragment>,
    pub display_list: Vec<DisplayItem>,
    pub images: ImageMap,
    pub content_height: f32,
    pub timings: Timings,
    pub stats: LoadStats,
}

pub struct Engine {
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// `prefers-color-scheme: dark`
    pub dark: bool,
    /// `id` of the element treated as hovered (`:hover` matches it and its ancestors).
    pub hover_id: Option<String>,
    /// Directory relative URLs of a local document resolve against.
    pub base_dir: Option<PathBuf>,
    pub fonts: Option<FontSet>,
    /// Network client (shared cache and connection pool).
    pub client: Arc<Client>,
    /// Load subresources (stylesheets, images). Off for headless tests.
    pub load_resources: bool,
    /// Parse network documents while they download (see the module docs). On by default.
    pub streaming: bool,
    /// Vertical scroll offset the page is laid out and rendered at (`position: fixed` / `sticky`).
    pub scroll_y: f32,
    /// Run `<script>`s (Boa) before styling. On by default.
    pub scripting: bool,
}

/// Subresources found by the preload scanner.
#[derive(Debug, Default)]
struct Discovered {
    base: Option<String>,
    styles: Vec<String>,
    images: Vec<String>,
}

/// The image URL an `<img>` will load: the `srcset` candidate for the viewport, else `src`.
/// The preload scanner, the streaming parser and the image pass must agree, or images are fetched twice.
fn img_source(srcset: Option<&str>, sizes: Option<&str>, src: Option<&str>, viewport_width: f32) -> Option<String> {
    let picked = srcset.and_then(|set| {
        let slot = alnilam_image::resolve_sizes(sizes.unwrap_or(""), viewport_width);
        alnilam_image::pick_srcset(set, slot, 1.0)
    });
    picked.or_else(|| src.map(str::to_owned)).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Preload scanner: a token-level pass over raw HTML that finds subresources without building a DOM.
fn preload_scan(html: &str, viewport_width: f32) -> Discovered {
    let mut d = Discovered::default();
    let mut in_template = 0;
    for tok in alnilam_html::Tokenizer::new(html) {
        match tok {
            alnilam_html::Token::StartTag { name, attrs, .. } => {
                let attr = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_owned());
                match name.as_str() {
                    "template" => in_template += 1,
                    _ if in_template > 0 => {}
                    "base" if d.base.is_none() => d.base = attr("href"),
                    "link" => {
                        if is_stylesheet_link(attr("rel").as_deref()) {
                            if let Some(h) = attr("href") {
                                d.styles.push(h);
                            }
                        }
                    }
                    "img" => {
                        let src = img_source(attr("srcset").as_deref(), attr("sizes").as_deref(), attr("src").as_deref(), viewport_width);
                        if let Some(s) = src.filter(|s| !s.starts_with("data:")) {
                            d.images.push(s);
                        }
                    }
                    _ => {
                        if let Some(u) = attr("style").as_deref().and_then(inline_bg_url).filter(|s| !s.starts_with("data:")) {
                            d.images.push(u);
                        }
                    }
                }
            }
            alnilam_html::Token::EndTag { name } if name == "template" => in_template = (in_template - 1).max(0),
            _ => {}
        }
    }
    d
}

/// The `url()` of a background image in an inline `style` attribute (found without a full parse).
fn inline_bg_url(style: &str) -> Option<String> {
    let lower = style.to_ascii_lowercase();
    let at = lower.find("background")?;
    let open = at + lower[at..].find("url(")?;
    let close = open + style[open..].find(')')?;
    alnilam_css::css_url(&style[open..=close]).map(str::to_owned)
}

/// Resolve the `url()`s of background images in `sheet` against the sheet's own URL, so the
/// loader can later resolve every image URL against the document alone.
fn absolutize_bg_urls(sheet: &mut Stylesheet, base: &Url) {
    for r in &mut sheet.rules {
        for d in &mut r.declarations {
            if d.name != "background-image" {
                continue;
            }
            for v in &mut d.value {
                if let alnilam_css::Value::Func(f) = v {
                    let abs = match alnilam_css::css_url(f) {
                        Some(u) if !u.starts_with("data:") => base.join(u).ok(),
                        _ => None,
                    };
                    if let Some(abs) = abs {
                        *f = format!("url(\"{abs}\")");
                    }
                }
            }
        }
    }
}

fn is_stylesheet_link(rel: Option<&str>) -> bool {
    rel.is_some_and(|r| {
        let r = r.to_ascii_lowercase();
        r.split_ascii_whitespace().any(|t| t == "stylesheet") && !r.split_ascii_whitespace().any(|t| t == "alternate")
    })
}

// ---------------------------------------------------------------- streaming load

/// A subresource fetched by the streaming loader's workers.
struct Prefetched {
    resp: Arc<Response>,
    /// Stylesheets are parsed on the worker as soon as they arrive (overlapping the HTML download).
    sheet: Option<Stylesheet>,
}

/// Fetch workers of a streaming load.
const STREAM_WORKERS: usize = 8;

/// What a fetch worker should do with a URL.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Css,
    Image,
}

/// Receives the HTML body while it downloads: decodes it, feeds the incremental parser and queues
/// every stylesheet and image the parser meets for immediate fetching.
struct Streamer<'q> {
    parser: StreamParser,
    /// Decided once the head (Content-Type) and enough of the body (BOM / `<meta charset>`) are known.
    decoder: Option<encoding_rs::Decoder>,
    encoding: &'static str,
    content_type: Option<String>,
    held: Vec<u8>,
    text: String,
    url: Option<Url>,
    /// `<base href>` once seen (only the first counts, and only before any resource URL is resolved).
    base: Option<Url>,
    base_fixed: bool,
    queue: &'q std::sync::mpsc::Sender<(Url, Kind)>,
    seen: std::collections::HashSet<String>,
    in_template: u32,
    load_resources: bool,
    /// For picking `srcset` candidates (must match the image pass).
    viewport_width: f32,
    pub parse_time: Duration,
    pub bytes: usize,
    pub chunks: usize,
    pub discovered: usize,
    pub started: Instant,
    /// Time from the request until the first subresource was queued.
    pub first_queued: Option<Duration>,
}

/// Bytes to wait for before trusting the `<meta charset>` prescan (HTML spec: 1024).
const PRESCAN_BYTES: usize = 1024;

impl<'q> Streamer<'q> {
    fn new(queue: &'q std::sync::mpsc::Sender<(Url, Kind)>, load_resources: bool, viewport_width: f32) -> Self {
        Streamer {
            parser: StreamParser::new(),
            decoder: None,
            encoding: "UTF-8",
            content_type: None,
            held: Vec::new(),
            text: String::new(),
            url: None,
            base: None,
            base_fixed: false,
            queue,
            seen: Default::default(),
            in_template: 0,
            load_resources,
            viewport_width,
            parse_time: Duration::ZERO,
            bytes: 0,
            chunks: 0,
            discovered: 0,
            started: Instant::now(),
            first_queued: None,
        }
    }

    /// Feed decoded text to the parser, queueing discovered resources.
    fn parse(&mut self, last: bool) {
        let t = Instant::now();
        let text = std::mem::take(&mut self.text);
        let Streamer {
            parser,
            url,
            base,
            base_fixed,
            queue,
            seen,
            in_template,
            load_resources,
            viewport_width,
            discovered,
            started,
            first_queued,
            ..
        } = self;
        let mut hook = |name: &str, attrs: &[(String, String)]| {
            let attr = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim());
            match name {
                "template" => *in_template += 1,
                _ if *in_template > 0 => {}
                "base" if !*base_fixed => {
                    *base_fixed = true;
                    if let (Some(u), Some(h)) = (url.as_ref(), attr("href")) {
                        *base = u.join(h).ok();
                    }
                }
                _ if *load_resources => {
                    let (kind, href) = if name == "link" {
                        if !is_stylesheet_link(attr("rel")) {
                            return;
                        }
                        (Kind::Css, attr("href").map(str::to_owned))
                    } else if name == "img" {
                        (Kind::Image, img_source(attr("srcset"), attr("sizes"), attr("src"), *viewport_width))
                    } else if let Some(u) = attr("style").and_then(inline_bg_url) {
                        (Kind::Image, Some(u))
                    } else {
                        return;
                    };
                    let Some(href) = href.filter(|h| !h.is_empty() && !h.starts_with("data:")) else {
                        return;
                    };
                    *base_fixed = true;
                    let Some(b) = base.as_ref().or(url.as_ref()) else { return };
                    let Ok(abs) = b.join(&href) else { return };
                    if abs.scheme() == "data" || !seen.insert(abs.to_string()) {
                        return;
                    }
                    *discovered += 1;
                    first_queued.get_or_insert_with(|| started.elapsed());
                    let _ = queue.send((abs, kind));
                }
                _ => {}
            }
        };
        if !text.is_empty() {
            parser.feed(&text, &mut hook);
        }
        let _ = last;
        self.parse_time += t.elapsed();
    }

    fn decode(&mut self, bytes: &[u8], last: bool) {
        if let Some(d) = self.decoder.as_mut() {
            let need = d.max_utf8_buffer_length(bytes.len()).unwrap_or(bytes.len() * 3 + 16);
            self.text.reserve(need);
            let (_, _, _) = d.decode_to_string(bytes, &mut self.text, last);
            self.parse(last);
        }
    }

    fn pick_decoder(&mut self) {
        let enc = alnilam_net::detect_html_encoding(&self.held, self.content_type.as_deref());
        self.encoding = enc.name();
        // the BOM, if any, is removed by the decoder
        self.decoder = Some(enc.new_decoder());
        let held = std::mem::take(&mut self.held);
        self.decode(&held, false);
    }

    /// End of the body: flush everything and return the finished document.
    fn finish(mut self) -> (Document, StreamStats) {
        if self.decoder.is_none() {
            self.pick_decoder();
        }
        self.decode(&[], true);
        let t = Instant::now();
        let mut noop = |_: &str, _: &[(String, String)]| {};
        let dom = self.parser.finish(&mut noop);
        self.parse_time += t.elapsed();
        let stats = StreamStats {
            parse_time: self.parse_time,
            bytes: self.bytes,
            chunks: self.chunks,
            discovered: self.discovered,
            first_queued: self.first_queued,
            encoding: self.encoding,
            base: self.base,
        };
        (dom, stats)
    }
}

impl BodySink for Streamer<'_> {
    fn head(&mut self, url: &Url, _status: u16, headers: &[(String, String)]) {
        self.url = Some(url.clone());
        self.content_type = headers.iter().find(|(k, _)| k == "content-type").map(|(_, v)| v.clone());
    }

    fn data(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len();
        self.chunks += 1;
        if self.decoder.is_some() {
            self.decode(bytes, false);
            return;
        }
        self.held.extend_from_slice(bytes);
        let charset_known = self.content_type.as_deref().and_then(alnilam_net::charset_param).is_some();
        if charset_known || self.held.len() >= PRESCAN_BYTES {
            self.pick_decoder();
        }
    }
}

/// Outcome of a streamed parse.
struct StreamStats {
    parse_time: Duration,
    bytes: usize,
    chunks: usize,
    discovered: usize,
    first_queued: Option<Duration>,
    encoding: &'static str,
    base: Option<Url>,
}

/// Fetched subresource bodies by absolute URL.
type Fetched = HashMap<String, Arc<Response>>;

impl Engine {
    pub fn new(viewport_width: f32) -> Self {
        Engine {
            viewport_width,
            viewport_height: 768.0,
            dark: false,
            hover_id: None,
            base_dir: None,
            fonts: FontSet::system().ok(),
            client: Arc::new(Client::new()),
            load_resources: true,
            streaming: true,
            scroll_y: 0.0,
            scripting: true,
        }
    }

    /// Engine without fonts (greeked text) — deterministic and fast for tests.
    pub fn headless(viewport_width: f32) -> Self {
        Engine {
            fonts: None,
            ..Self::new(viewport_width)
        }
    }

    fn media_env(&self) -> MediaEnv {
        MediaEnv {
            width: self.viewport_width,
            height: self.viewport_height,
            dark: self.dark,
        }
    }

    /// Fetch a page over the network (or `file://`) and run the whole pipeline up to the display list.
    pub fn load_url(&self, url: &str) -> Result<Page, String> {
        if self.streaming {
            return self.load_url_streaming(url);
        }
        let s = Instant::now();
        let resp = self.client.get(url).map_err(|e| format!("{url}: {e}"))?;
        if !resp.is_success() {
            return Err(format!("{url}: HTTP {}", resp.status));
        }
        let (html, encoding) = resp.html_text();
        let net = s.elapsed();
        let mut page = self.load_document(&html, Some(resp.url.clone()));
        page.timings.net_html = net;
        page.stats.url = Some(resp.url.to_string());
        page.stats.encoding = encoding;
        page.stats.html_bytes = resp.body.len();
        Ok(page)
    }

    /// Run the pipeline on an HTML string; relative URLs resolve against `base_dir` (local files).
    pub fn load(&self, html: &str) -> Page {
        let base = self.base_dir.as_deref().and_then(dir_url);
        self.load_document(html, base)
    }

    fn fetch_all(&self, urls: &[Url], workers: usize) -> Fetched {
        let mut out = Fetched::new();
        let todo: Vec<Url> = urls.iter().filter(|u| u.scheme() != "data").cloned().collect();
        for (u, r) in todo.iter().zip(self.client.fetch_many(&todo, workers)) {
            if let Ok(r) = r {
                out.insert(u.to_string(), r);
            }
        }
        out
    }

    fn load_document(&self, html: &str, base: Option<Url>) -> Page {
        let mut t = Timings::default();
        let mut stats = LoadStats {
            encoding: "UTF-8",
            html_bytes: html.len(),
            ..LoadStats::default()
        };
        let resolve_base = |b: &Option<Url>, d: &Discovered| -> Option<Url> {
            match (b, &d.base) {
                (Some(b), Some(h)) => b.join(h).ok().or_else(|| Some(b.clone())),
                (b, _) => b.clone(),
            }
        };

        // --- preload scanner + parse, overlapped
        let s = Instant::now();
        let (dom, fetched, base, parse_time) = if self.load_resources && base.is_some() {
            let found = preload_scan(html, self.viewport_width);
            let doc_base = resolve_base(&base, &found);
            let css_urls: Vec<Url> = found.styles.iter().filter_map(|h| doc_base.as_ref()?.join(h).ok()).collect();
            let img_urls: Vec<Url> = found.images.iter().filter_map(|h| doc_base.as_ref()?.join(h).ok()).collect();
            stats.preloaded = css_urls.len() + img_urls.len();
            std::thread::scope(|sc| {
                let css = sc.spawn(|| self.fetch_all(&css_urls, 6));
                let imgs = sc.spawn(|| self.fetch_all(&img_urls, 8));
                let ps = Instant::now();
                let dom = Document::parse(html);
                let parse_time = ps.elapsed();
                let mut fetched = css.join().unwrap_or_default();
                fetched.extend(imgs.join().unwrap_or_default());
                (dom, fetched, doc_base, parse_time)
            })
        } else {
            let ps = Instant::now();
            let dom = Document::parse(html);
            (dom, Fetched::new(), base, ps.elapsed())
        };
        t.parse = parse_time;
        t.net_resources = s.elapsed().saturating_sub(parse_time);
        self.build_page(dom, fetched, HashMap::new(), base, t, stats)
    }

    /// Streaming load (see the module docs): parse while downloading, fetch subresources the
    /// moment their tags are parsed, parse stylesheets on the fetch workers.
    fn load_url_streaming(&self, url: &str) -> Result<Page, String> {
        let u = Url::parse(url).map_err(|e| format!("{url}: {e}"))?;
        let start = Instant::now();
        let results: std::sync::Mutex<HashMap<String, Prefetched>> = std::sync::Mutex::default();
        let (tx, rx) = std::sync::mpsc::channel::<(Url, Kind)>();
        let rx = std::sync::Mutex::new(rx);
        let workers = if self.load_resources { STREAM_WORKERS } else { 0 };
        let (resp, dom, ss, html_done, wait) = std::thread::scope(|sc| {
            for _ in 0..workers {
                sc.spawn(|| loop {
                    let job = match rx.lock() {
                        Ok(r) => r.recv(),
                        Err(_) => break,
                    };
                    let Ok((u, kind)) = job else { break };
                    if let Ok(resp) = self.client.get_url(&u) {
                        let sheet = (kind == Kind::Css && resp.is_success()).then(|| parse_stylesheet(&resp.css_text()));
                        if let Ok(mut m) = results.lock() {
                            m.insert(u.to_string(), Prefetched { resp, sheet });
                        }
                    }
                });
            }
            let mut st = Streamer::new(&tx, self.load_resources, self.viewport_width);
            st.started = start;
            let resp = self.client.get_streaming(&u, &mut st);
            let html_done = start.elapsed();
            let (dom, ss) = st.finish();
            drop(tx); // workers drain the queue and exit; the scope joins them
            (resp, dom, ss, html_done, Instant::now())
        });
        let net_wait = wait.elapsed();
        let resp = resp.map_err(|e| format!("{url}: {e}"))?;
        if !resp.is_success() {
            return Err(format!("{url}: HTTP {}", resp.status));
        }
        let mut fetched = Fetched::new();
        let mut preparsed = HashMap::new();
        for (k, p) in results.into_inner().unwrap_or_default() {
            if let Some(sheet) = p.sheet {
                preparsed.insert(k.clone(), sheet);
            }
            fetched.insert(k, p.resp);
        }
        let t = Timings {
            net_html: html_done.saturating_sub(ss.parse_time),
            parse: ss.parse_time,
            net_resources: net_wait,
            streamed: true,
            ..Timings::default()
        };
        let stats = LoadStats {
            url: Some(resp.url.to_string()),
            encoding: ss.encoding,
            html_bytes: ss.bytes,
            preloaded: ss.discovered,
            first_subresource_at: ss.first_queued,
            html_done_at: Some(html_done),
            html_chunks: ss.chunks,
            ..LoadStats::default()
        };
        let base = ss.base.or_else(|| Some(resp.url.clone()));
        Ok(self.build_page(dom, fetched, preparsed, base, t, stats))
    }

    /// Everything after the DOM exists: stylesheets, images, style, layout, display list.
    /// Collect classic scripts (inline and `src`), run them with `alnilam-js`, return the new DOM.
    fn run_page_scripts(&self, dom: Document, base: Option<&Url>, stats: &mut LoadStats) -> Document {
        let mut scripts = Vec::new();
        for i in 0..dom.nodes.len() {
            let id = NodeId(i as u32);
            let Some(e) = dom.element(id) else { continue };
            if e.name != "script" || dom.get(id).parent.is_none() {
                continue;
            }
            let ty = e.attr("type").unwrap_or("").trim().to_ascii_lowercase();
            if !matches!(ty.as_str(), "" | "text/javascript" | "application/javascript" | "text/ecmascript") {
                continue;
            }
            if let Some(src) = e.attr("src") {
                let Some(u) = base.and_then(|b| b.join(src).ok()).or_else(|| Url::parse(src).ok()) else {
                    continue;
                };
                if !self.load_resources {
                    continue;
                }
                match self.client.get_url(&u) {
                    Ok(r) if r.is_success() => scripts.push(alnilam_js::Script {
                        source: r.css_text(),
                        origin: u.to_string(),
                    }),
                    Ok(r) => stats.errors.push(format!("script {u}: HTTP {}", r.status)),
                    Err(err) => stats.errors.push(format!("script {u}: {err}")),
                }
            } else {
                scripts.push(alnilam_js::Script {
                    source: style_text(&dom, id),
                    origin: format!("inline script #{}", scripts.len() + 1),
                });
            }
        }
        if scripts.is_empty() {
            return dom;
        }
        let (dom, report) = alnilam_js::run_scripts(dom, &scripts);
        stats.scripts = report.executed;
        stats.console = report.console;
        stats.errors.extend(report.errors.into_iter().map(|e| format!("js {e}")));
        dom
    }

    fn build_page(
        &self,
        mut dom: Document,
        mut fetched: Fetched,
        mut preparsed: HashMap<String, Stylesheet>,
        base: Option<Url>,
        mut t: Timings,
        mut stats: LoadStats,
    ) -> Page {
        // --- scripts: run in document order on the parsed tree, then style the result
        if self.scripting {
            let s = Instant::now();
            dom = self.run_page_scripts(dom, base.as_ref(), &mut stats);
            t.script = s.elapsed();
        }
        // --- stylesheets in document order
        let s = Instant::now();
        let mut sheets: Vec<Stylesheet> = Vec::new();
        let env = self.media_env();
        let mut css_net = Duration::ZERO;
        for i in 0..dom.nodes.len() {
            let id = NodeId(i as u32);
            let Some(e) = dom.element(id) else { continue };
            match e.name.as_str() {
                "style" => {
                    if e.attr("media").is_some_and(|m| !parse_media_query_list(m).matches(&env)) {
                        continue;
                    }
                    let text = style_text(&dom, id);
                    stats.css_bytes += text.len();
                    let sheet = parse_stylesheet(&text);
                    self.push_with_imports(sheet, base.as_ref(), None, 0, &mut sheets, &mut fetched, &mut stats, &mut css_net);
                }
                "link" if self.load_resources && is_stylesheet_link(e.attr("rel")) => {
                    let media = e.attr("media").map(parse_media_query_list);
                    if media.as_ref().is_some_and(|m| !m.matches(&env)) {
                        continue;
                    }
                    let Some(url) = e.attr("href").and_then(|h| base.as_ref()?.join(h.trim()).ok()) else {
                        continue;
                    };
                    if self.load_resources && !fetched.contains_key(url.as_str()) {
                        stats.late_fetches += 1;
                    }
                    let ns = Instant::now();
                    let resp = self.get_cached(&url, &mut fetched);
                    css_net += ns.elapsed();
                    match resp {
                        Some(r) if r.is_success() => {
                            stats.stylesheets += 1;
                            // parsed on a fetch worker during a streaming load
                            let sheet = match preparsed.remove(url.as_str()) {
                                Some(sheet) => {
                                    stats.css_bytes += r.body.len();
                                    sheet
                                }
                                None => {
                                    let text = r.css_text();
                                    stats.css_bytes += text.len();
                                    parse_stylesheet(&text)
                                }
                            };
                            self.push_with_imports(sheet, Some(&r.url), media, 0, &mut sheets, &mut fetched, &mut stats, &mut css_net);
                        }
                        Some(r) => stats.errors.push(format!("{url}: HTTP {}", r.status)),
                        None => stats.errors.push(format!("{url}: fetch failed")),
                    }
                }
                _ => {}
            }
        }
        stats.css_rules = sheets.iter().map(|s| s.rules.len()).sum();
        t.css = s.elapsed().saturating_sub(css_net);
        t.net_resources += css_net;

        // --- images: fetch what the scanner missed, then decode in parallel
        let s = Instant::now();
        let mut img_nodes: Vec<(NodeId, String)> = Vec::new();
        let mut inputs: Vec<(NodeId, Vec<u8>)> = Vec::new();
        for i in 0..dom.nodes.len() {
            let id = NodeId(i as u32);
            let Some(e) = dom.element(id) else { continue };
            if e.name == "svg" {
                // inline <svg>: serialize the outermost one and rasterize it like an image
                if !has_ancestor(&dom, id, "svg") {
                    stats.images_found += 1;
                    inputs.push((id, svg_markup(&dom, id).into_bytes()));
                }
                continue;
            }
            if e.name != "img" {
                continue;
            }
            let Some(src) = img_source(e.attr("srcset"), e.attr("sizes"), e.attr("src"), self.viewport_width) else {
                continue;
            };
            stats.images_found += 1;
            img_nodes.push((id, src));
        }
        let mut missing: Vec<Url> = Vec::new();
        let mut resolved: Vec<(NodeId, Option<Url>, String)> = Vec::new();
        for (id, src) in img_nodes {
            if src.starts_with("data:") {
                if let Some(b) = alnilam_image::data_url_bytes(&src) {
                    inputs.push((id, b));
                }
                continue;
            }
            let url = match &base {
                Some(b) => b.join(&src).ok(),
                None => None,
            };
            if let Some(u) = &url {
                if self.load_resources && !fetched.contains_key(u.as_str()) {
                    missing.push(u.clone());
                }
            }
            resolved.push((id, url, src));
        }
        let net_s = Instant::now();
        if !missing.is_empty() {
            missing.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            missing.dedup();
            stats.late_fetches += missing.len();
            fetched.extend(self.fetch_all(&missing, 8));
        }
        let img_net = net_s.elapsed();
        let mut names: HashMap<NodeId, String> = HashMap::new();
        for (id, url, src) in resolved {
            let bytes = match &url {
                Some(u) => match fetched.get(u.as_str()) {
                    Some(r) if r.is_success() => Some(r.body.clone()),
                    Some(r) => {
                        stats.errors.push(format!("image {u}: HTTP {}", r.status));
                        None
                    }
                    None => {
                        if self.load_resources {
                            stats.errors.push(format!("image {u}: fetch failed"));
                        }
                        None
                    }
                },
                None => fetch_local(&src, self.base_dir.as_deref()),
            };
            names.insert(id, src);
            if let Some(b) = bytes {
                stats.image_bytes += b.len();
                inputs.push((id, b));
            }
        }
        let mut images = ImageMap::new();
        let mut intrinsic = IntrinsicSizes::new();
        for (id, r) in alnilam_image::decode_batch(inputs) {
            match r {
                Ok(d) => {
                    intrinsic.insert(id, d.intrinsic);
                    images.insert(id, Arc::new(d.image));
                }
                Err(e) => stats
                    .errors
                    .push(format!("image {}: {e:?}", names.get(&id).map(String::as_str).unwrap_or("data:"))),
            }
        }
        stats.images_loaded = images.len();
        t.images = s.elapsed().saturating_sub(img_net);
        t.net_resources += img_net;

        // --- style
        let s = Instant::now();
        let mut eng = StyleEngine::default();
        eng.media = env;
        if let Some(hid) = &self.hover_id {
            eng.hover = (0..dom.nodes.len() as u32)
                .map(NodeId)
                .find(|&n| dom.element(n).and_then(|e| e.id()) == Some(hid.as_str()));
        }
        for sheet in sheets {
            eng.add_sheet(sheet);
        }
        eng.generate_pseudo(&mut dom);
        let styles = eng.compute(&dom);
        alnilam_style::fill_generated_content(&mut dom, &styles);
        t.style = s.elapsed();

        // --- background images: fetched (or taken from the preload / stream cache) and decoded in parallel
        let s = Instant::now();
        let (backgrounds, bg_net) = self.load_backgrounds(&dom, &styles, base.as_ref(), &mut fetched, &mut stats);
        t.images += s.elapsed().saturating_sub(bg_net);
        t.net_resources += bg_net;

        // --- layout
        let s = Instant::now();
        let fm: &dyn FontMetrics = match &self.fonts {
            Some(f) => f,
            None => &ApproxMetrics,
        };
        let vp = alnilam_layout::Viewport {
            width: self.viewport_width,
            height: self.viewport_height,
            scroll_y: self.scroll_y.max(0.0),
        };
        let mut lr = alnilam_layout::layout_in_viewport(&dom, &styles, &vp, fm, &intrinsic);
        t.layout = s.elapsed();

        let s = Instant::now();
        let mut backgrounds = backgrounds;
        let canvas_items = self.propagate_root_background(&dom, &styles, &mut lr, &mut backgrounds);
        let mut display_list = alnilam_paint::build_display_list_full(&lr.fragments, &images, &backgrounds);
        if !canvas_items.is_empty() {
            display_list.splice(0..0, canvas_items);
        }
        t.display_list = s.elapsed();

        Page {
            dom,
            styles,
            fragments: lr.fragments,
            display_list,
            images,
            content_height: lr.content_height,
            timings: t,
            stats,
        }
    }

    /// Background layers of rendered elements, with their `url()` images fetched and decoded.
    /// Returns the map and the time spent waiting on the network.
    fn load_backgrounds(&self, dom: &Document, styles: &StyleMap, base: Option<&Url>, fetched: &mut Fetched, stats: &mut LoadStats) -> (BgMap, Duration) {
        let mut out = BgMap::new();
        // element → image key (absolute URL, or the source text for data:/local images)
        // per element: its layers (top first), each with its image key
        let mut wants: Vec<(NodeId, Vec<KeyedLayer>)> = Vec::new();
        let mut sources: HashMap<String, Option<Url>> = HashMap::new();
        for i in 0..dom.nodes.len() {
            let id = NodeId(i as u32);
            let Some(st) = styles.get(id) else { continue };
            let Some(bg) = st.bg.as_ref().filter(|_| st.paints()) else { continue };
            let mut layers = Vec::new();
            for layer in bg.layers() {
                let key = match &layer.image {
                    Some(alnilam_css::BgImage::Url(u)) => {
                        let abs = if u.starts_with("data:") { None } else { base.and_then(|b| b.join(u).ok()) };
                        let key = abs.as_ref().map_or_else(|| u.clone(), |a| a.to_string());
                        sources.entry(key.clone()).or_insert(abs);
                        Some(key)
                    }
                    _ => None,
                };
                layers.push((layer, key));
            }
            if !layers.is_empty() {
                wants.push((id, layers));
            }
        }
        if wants.is_empty() {
            return (out, Duration::ZERO);
        }
        stats.images_found += sources.len();
        let mut missing: Vec<Url> = sources
            .values()
            .flatten()
            .filter(|u| self.load_resources && !fetched.contains_key(u.as_str()))
            .cloned()
            .collect();
        let net_s = Instant::now();
        if !missing.is_empty() {
            missing.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            stats.late_fetches += missing.len();
            fetched.extend(self.fetch_all(&missing, 8));
        }
        let net = net_s.elapsed();
        let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
        for (key, url) in &sources {
            let bytes = match url {
                Some(u) => match fetched.get(u.as_str()) {
                    Some(r) if r.is_success() => Some(r.body.clone()),
                    Some(r) => {
                        stats.errors.push(format!("background {u}: HTTP {}", r.status));
                        None
                    }
                    None => None,
                },
                None if key.starts_with("data:") => alnilam_image::data_url_bytes(key),
                None => fetch_local(key, self.base_dir.as_deref()),
            };
            if let Some(b) = bytes {
                stats.image_bytes += b.len();
                inputs.push((key.clone(), b));
            }
        }
        let mut decoded: HashMap<String, (Arc<Image>, f32, f32)> = HashMap::new();
        for (key, r) in alnilam_image::decode_batch(inputs) {
            match r {
                Ok(d) => {
                    decoded.insert(key, (Arc::new(d.image), d.intrinsic.0, d.intrinsic.1));
                }
                Err(e) => stats
                    .errors
                    .push(format!("background {}: {e:?}", if key.starts_with("data:") { "data:" } else { &key })),
            }
        }
        stats.images_loaded += decoded.len();
        for (id, layers) in wants {
            let paints: Vec<BgPaint> = layers
                .into_iter()
                .filter_map(|(spec, key)| {
                    let image = match key {
                        Some(k) => Some(decoded.get(&k)?.clone()),
                        None => None,
                    };
                    Some(BgPaint { spec, image })
                })
                .collect();
            if !paints.is_empty() {
                out.insert(id, paints);
            }
        }
        (out, net)
    }

    /// The root element's background images paint the whole canvas (CSS Backgrounds 3 §2.11.2):
    /// takes the layers of the element the canvas background comes from out of `backgrounds`,
    /// clears that element's own box color (the canvas paints it) and returns the canvas items.
    fn propagate_root_background(&self, dom: &Document, styles: &StyleMap, lr: &mut alnilam_layout::LayoutResult, backgrounds: &mut BgMap) -> Vec<DisplayItem> {
        let Some(src) = root_background_node(dom, styles) else { return Vec::new() };
        let Some(layers) = backgrounds.remove(&src) else { return Vec::new() };
        let root = dom.find("html");
        let mut root_box = None;
        for f in &mut lr.fragments {
            if let Fragment::Box {
                node,
                border_box,
                background,
                border,
                ..
            } = f
            {
                if *node == src {
                    *background = alnilam_css::Color::TRANSPARENT;
                }
                if Some(*node) == root && root_box.is_none() {
                    root_box = Some((*border_box, *border));
                }
            }
        }
        let height = lr.content_height.max(self.viewport_height);
        let canvas = alnilam_layout::Rect {
            x: 0.0,
            y: 0.0,
            w: self.viewport_width,
            h: height,
        };
        // an undecorated root has no box fragment: it spans the canvas
        let (bb, border) = root_box.unwrap_or((canvas, [0.0; 4]));
        alnilam_paint::canvas_background_items(&canvas, &bb, &border, &layers)
    }

    fn get_cached(&self, url: &Url, fetched: &mut Fetched) -> Option<Arc<Response>> {
        if let Some(r) = fetched.get(url.as_str()) {
            return Some(Arc::clone(r));
        }
        let r = self.client.get_url(url).ok()?;
        fetched.insert(url.to_string(), Arc::clone(&r));
        Some(r)
    }

    /// Append `sheet` after the sheets it `@import`s (fetched recursively, depth ≤ 4).
    #[allow(clippy::too_many_arguments)]
    fn push_with_imports(
        &self,
        mut sheet: Stylesheet,
        base: Option<&Url>,
        media: Option<MediaQueryList>,
        depth: u32,
        out: &mut Vec<Stylesheet>,
        fetched: &mut Fetched,
        stats: &mut LoadStats,
        css_net: &mut Duration,
    ) {
        if self.load_resources && depth < 4 {
            let imports = std::mem::take(&mut sheet.imports);
            let urls: Vec<(Url, Option<MediaQueryList>)> = imports.into_iter().filter_map(|(u, m)| Some((base?.join(&u).ok()?, m))).collect();
            let ns = Instant::now();
            let todo: Vec<Url> = urls.iter().map(|u| u.0.clone()).filter(|u| !fetched.contains_key(u.as_str())).collect();
            stats.late_fetches += todo.len();
            fetched.extend(self.fetch_all(&todo, 6));
            *css_net += ns.elapsed();
            for (u, m) in urls {
                let env = self.media_env();
                if m.as_ref().is_some_and(|m| !m.matches(&env)) {
                    continue;
                }
                let Some(r) = fetched.get(u.as_str()).cloned() else {
                    stats.errors.push(format!("{u}: @import failed"));
                    continue;
                };
                if !r.is_success() {
                    continue;
                }
                let text = r.css_text();
                stats.css_bytes += text.len();
                stats.stylesheets += 1;
                let child = parse_stylesheet(&text);
                let m = merge_media(media.clone(), m);
                self.push_with_imports(child, Some(&r.url), m, depth + 1, out, fetched, stats, css_net);
            }
        }
        if let Some(b) = base {
            absolutize_bg_urls(&mut sheet, b);
        }
        if let Some(m) = media {
            for r in &mut sheet.rules {
                r.media = Some(match r.media.take() {
                    None => m.clone(),
                    Some(inner) => {
                        let mut q = m.0.clone();
                        // conjunction approximation: both lists must match → keep the inner list and the outer
                        for (a, b) in q.iter_mut().zip(inner.0.iter()) {
                            a.features.extend(b.features.iter().cloned());
                        }
                        MediaQueryList(q)
                    }
                });
            }
        }
        out.push(sheet);
    }

    /// Rasterize a page into a canvas (height clamped to `max_h`, and to [`MAX_CANVAS_HEIGHT`]).
    pub fn raster(&self, page: &mut Page, max_h: usize) -> Canvas {
        let s = Instant::now();
        let h = (page.content_height.ceil() as usize).clamp(1, max_h.clamp(1, MAX_CANVAS_HEIGHT));
        // canvas background: the root / body background propagates to the whole canvas (CSS 2.1 §14.2)
        let bg = canvas_background(page).unwrap_or(alnilam_css::Color::WHITE);
        let mut c = Canvas::new(self.viewport_width as usize, h, bg);
        c.paint(&page.display_list, self.fonts.as_ref());
        page.timings.raster = s.elapsed();
        c
    }

    /// Rasterize only what the viewport shows at [`Engine::scroll_y`] (like a screen, not a full-page capture).
    pub fn raster_viewport(&self, page: &mut Page) -> Canvas {
        let s = Instant::now();
        let h = (self.viewport_height.ceil() as usize).clamp(1, MAX_CANVAS_HEIGHT);
        let bg = canvas_background(page).unwrap_or(alnilam_css::Color::WHITE);
        let mut c = Canvas::new(self.viewport_width as usize, h, bg);
        let dy = -self.scroll_y.max(0.0);
        let dl: Vec<DisplayItem> = page.display_list.iter().map(|d| d.translated(0.0, dy)).collect();
        c.paint(&dl, self.fonts.as_ref());
        page.timings.raster = s.elapsed();
        c
    }
}

/// Decode HTML bytes from disk (BOM / `<meta charset>` / UTF-8).
pub fn decode_html(bytes: &[u8]) -> String {
    alnilam_net::decode_html(bytes, None).0
}

fn merge_media(a: Option<MediaQueryList>, b: Option<MediaQueryList>) -> Option<MediaQueryList> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(mut a), Some(b)) => {
            for (x, y) in a.0.iter_mut().zip(b.0.iter()) {
                x.features.extend(y.features.iter().cloned());
            }
            Some(a)
        }
    }
}

fn dir_url(dir: &Path) -> Option<Url> {
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(dir)
    };
    Url::from_directory_path(abs).ok()
}

/// The element whose background becomes the canvas background: the root, or `<body>` when the
/// root has neither a background color nor a background image (CSS Backgrounds 3 §2.11.2).
fn root_background_node(dom: &Document, styles: &StyleMap) -> Option<NodeId> {
    ["html", "body"].iter().find_map(|t| {
        let n = dom.find(t)?;
        let s = styles.get(n)?;
        (s.background.a > 0 || s.has_bg_image()).then_some(n)
    })
}

/// A background layer with the key of its `url()` image, if any.
type KeyedLayer = (alnilam_css::BgLayer, Option<String>);

fn canvas_background(page: &Page) -> Option<alnilam_css::Color> {
    root_background_node(&page.dom, &page.styles)
        .and_then(|n| page.styles.get(n))
        .map(|s| s.background)
        .filter(|c| c.a > 0)
}

/// Resolve an image URL to bytes without a base URL: `data:` URLs and local paths.
fn fetch_local(src: &str, base: Option<&Path>) -> Option<Vec<u8>> {
    if src.starts_with("data:") {
        return alnilam_image::data_url_bytes(src);
    }
    if src.contains("://") && !src.starts_with("file://") {
        return None;
    }
    let path = src.strip_prefix("file://").unwrap_or(src);
    let p = Path::new(path);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.map(|b| b.join(p)).unwrap_or_else(|| p.to_path_buf())
    };
    std::fs::read(full).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_background_image_paints_the_canvas() {
        let mut e = Engine::headless(100.0);
        e.viewport_height = 50.0;
        // body's gradient propagates (html has no background): it covers the canvas outside the
        // body box too, and the body box does not paint it again
        let mut p = e.load("<body style='margin:10px;height:40px;background:#00f linear-gradient(red, red) no-repeat 0 0 / 30px 20px'>");
        let c = e.raster(&mut p, 50);
        let px = |x: usize, y: usize| c.pixels[(y * c.width + x) * 4..(y * c.width + x) * 4 + 3].to_vec();
        assert_eq!(px(1, 1), vec![255, 0, 0], "positioned against the root box, painted over the canvas");
        assert_eq!(px(95, 40), vec![0, 0, 255], "canvas color from body");
        assert_eq!(px(20, 15), vec![255, 0, 0], "the body box does not repaint its color over the canvas image");
        assert_eq!(px(50, 30), vec![0, 0, 255]);
        // html's own background wins over body's
        let mut p =
            e.load("<html style='height:60px;background:radial-gradient(circle, lime 0, lime 100%)'><body style='background:red;height:10px;margin:0'>");
        let c = e.raster(&mut p, 50);
        let px = |x: usize, y: usize| c.pixels[(y * c.width + x) * 4..(y * c.width + x) * 4 + 3].to_vec();
        assert_eq!(px(50, 40), vec![0, 255, 0]);
        assert_eq!(px(50, 5), vec![255, 0, 0], "body paints its own box");
    }

    #[test]
    fn background_images_from_inline_and_sheet() {
        // 1x1 blue PNG as background-image (data: URL), and a gradient through the shorthand
        let png = alnilam_paint::encode_png(1, 1, &[0, 0, 255, 255]);
        let b64 = alnilam_net::base64_encode(&png);
        let e = Engine::headless(100.0);
        let mut p = e.load(&format!(
            "<style>.g{{background:linear-gradient(red,red) no-repeat 0 0 / 10px 5px}}</style>\
             <body style='margin:0'><div style=\"height:20px;background:url('data:image/png;base64,{b64}') repeat-x\"></div>\
             <div class=g style='height:20px'></div>"
        ));
        assert!(p.display_list.iter().any(|d| matches!(d, DisplayItem::Pattern { .. })));
        assert!(p
            .display_list
            .iter()
            .any(|d| matches!(d, DisplayItem::Gradient { tile, .. } if tile.w == 10.0 && tile.h == 5.0)));
        let c = e.raster(&mut p, 100);
        let at = |x: usize, y: usize| c.pixels[(y * 100 + x) * 4..(y * 100 + x) * 4 + 3].to_vec();
        assert_eq!(at(50, 0), vec![0, 0, 255], "repeat-x: the 1x1 image fills the first row");
        assert_eq!(at(50, 10), vec![255, 255, 255], "…and only that row");
        assert_eq!(at(3, 22), vec![255, 0, 0], "gradient tile");
        assert_eq!(at(30, 22), vec![255, 255, 255], "no-repeat");
        // stylesheet URLs resolve against the sheet, inline ones are found by the preload scanner
        let mut sheet = parse_stylesheet(".a{background:url(../i/x.png)}");
        absolutize_bg_urls(&mut sheet, &Url::parse("https://h.test/css/s.css").expect("url"));
        assert!(sheet.rules[0]
            .declarations
            .iter()
            .any(|d| matches!(&d.value[0], alnilam_css::Value::Func(f) if f.contains("https://h.test/i/x.png"))));
        let d = preload_scan("<div style=\"color:red; background-image: url( 'bg.png' )\"></div>", 100.0);
        assert_eq!(d.images, vec!["bg.png".to_owned()]);
    }

    #[test]
    fn images_decoded_and_drawn() {
        // 1x1 red PNG as data: URL, stretched to 20x10
        let png = alnilam_paint::encode_png(1, 1, &[255, 0, 0, 255]);
        let b64 = alnilam_net::base64_encode(&png);
        let e = Engine::headless(100.0);
        let mut p = e.load(&format!(
            "<body style='margin:0'><img width=20 height=10 src='data:image/png;base64,{b64}'><img src='missing.png'>"
        ));
        assert_eq!(p.images.len(), 1);
        assert!(p
            .display_list
            .iter()
            .any(|d| matches!(d, DisplayItem::Image { rect, .. } if rect.w == 20.0 && rect.h == 10.0)));
        let c = e.raster(&mut p, 100);
        // image sits on the baseline of the line's strut, so sample its middle
        let i = (8 * 100 + 5) * 4;
        assert_eq!(&c.pixels[i..i + 3], &[255, 0, 0]);
    }

    #[test]
    fn dark_media_sets_canvas() {
        let mut e = Engine::headless(300.0);
        e.dark = true;
        let html = "<style>@media (prefers-color-scheme: dark){body{background:#000}}</style><p>x";
        let mut p = e.load(html);
        let c = e.raster(&mut p, 100);
        assert_eq!(&c.pixels[0..3], &[0, 0, 0]);
    }

    #[test]
    fn end_to_end() {
        let e = Engine::headless(400.0);
        let mut p = e.load("<h1 style='background:#3D7BFF'>Alnilam</h1><p>fast</p>");
        assert!(p.display_list.iter().any(|d| matches!(d, DisplayItem::Solid { .. })));
        let c = e.raster(&mut p, 2000);
        assert!(c.height > 50);
    }

    /// A page whose HTML arrives slowly: the stylesheet in its head must be requested (and parsed)
    /// before the HTML has finished downloading, and the result must match a non-streamed load.
    #[test]
    fn streaming_fetches_css_before_html_finishes() {
        use std::io::{BufRead, BufReader, Write};
        use std::sync::{Arc, Mutex};
        let l = match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(_) => return, // no loopback networking in this environment
        };
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        let css_at: Arc<Mutex<Option<Instant>>> = Arc::default();
        let html_end: Arc<Mutex<Option<Instant>>> = Arc::default();
        let (c2, h2) = (Arc::clone(&css_at), Arc::clone(&html_end));
        std::thread::spawn(move || {
            for s in l.incoming().take(6).flatten() {
                let (c3, h3) = (Arc::clone(&c2), Arc::clone(&h2));
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s);
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                        loop {
                            let mut h = String::new();
                            if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                                break;
                            }
                        }
                        let w = r.get_mut();
                        if path == "/s.css" {
                            if let Ok(mut c) = c3.lock() {
                                c.get_or_insert_with(Instant::now);
                            }
                            let body = "p { color: #00ff00 } h1 { font-size: 40px }";
                            let _ = write!(w, "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        } else {
                            let head = "<!doctype html><html><head><link rel=stylesheet href=/s.css><title>t</title></head><body><h1>Slow</h1>";
                            let tail = format!("{}<p>done</p></body></html>", "<p>filler text</p>".repeat(200));
                            let _ = write!(
                                w,
                                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n"
                            );
                            let _ = write!(w, "{:x}\r\n{head}\r\n", head.len());
                            let _ = w.flush();
                            std::thread::sleep(Duration::from_millis(400));
                            let _ = write!(w, "{:x}\r\n{tail}\r\n0\r\n\r\n", tail.len());
                            let _ = w.flush();
                            if let Ok(mut h) = h3.lock() {
                                h.get_or_insert_with(Instant::now);
                            }
                        }
                    }
                });
            }
        });
        let mut e = Engine::headless(400.0);
        e.client = Arc::new(Client::with_options(alnilam_net::ClientOptions {
            use_env_proxy: false,
            cache: false,
            ..alnilam_net::ClientOptions::default()
        }));
        let url = format!("http://127.0.0.1:{port}/");
        let p = match e.load_url(&url) {
            Ok(p) => p,
            Err(err) => panic!("streamed load failed: {err}"),
        };
        let css = css_at.lock().ok().and_then(|c| *c);
        let html = html_end.lock().ok().and_then(|h| *h);
        assert!(
            matches!((css, html), (Some(c), Some(h)) if c < h),
            "stylesheet requested before the HTML finished"
        );
        assert!(p.timings.streamed);
        assert_eq!(p.stats.preloaded, 1);
        assert_eq!(p.stats.late_fetches, 0, "nothing fetched after the parse");
        assert!(matches!((p.stats.first_subresource_at, p.stats.html_done_at), (Some(f), Some(d)) if f + Duration::from_millis(200) < d));
        let s = |t: &str| p.dom.find(t).and_then(|n| p.styles.get(n)).cloned();
        assert_eq!(s("h1").map(|s| s.font_size), Some(40.0), "pre-parsed stylesheet applied");
        assert_eq!(s("p").map(|s| s.color), Some(alnilam_css::Color::rgb(0, 255, 0)));
        // same document through the buffered path
        e.streaming = false;
        let q = e.load_url(&url).unwrap_or_else(|err| panic!("buffered load failed: {err}"));
        assert_eq!(q.dom.dump(), p.dom.dump(), "streamed DOM equals the buffered DOM");
        assert_eq!(q.fragments.len(), p.fragments.len());
    }

    #[test]
    fn preload_scanner_finds_resources() {
        let d = preload_scan(
            r#"<base href="https://x.test/a/"><link rel="stylesheet" href="s.css"><link rel="alternate stylesheet" href="alt.css"><link rel=icon href=i.ico><template><img src=t.png></template><img src="p.png"><img src="data:image/png;base64,AA"><img src="s.png" srcset="w400.png 400w, w1200.png 1200w" sizes="100vw">"#,
            1000.0,
        );
        assert_eq!(d.base.as_deref(), Some("https://x.test/a/"));
        assert_eq!(d.styles, vec!["s.css".to_owned()]);
        // the srcset candidate the image pass will load, not `src` (else it is fetched twice)
        assert_eq!(d.images, vec!["p.png".to_owned(), "w1200.png".to_owned()]);
    }

    #[test]
    fn local_page_with_external_css_import_and_base() {
        // a page on disk with <link>, @import and an image — loaded through file:// URLs
        let dir = std::env::temp_dir().join(format!("alnilam-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("css"));
        let png = alnilam_paint::encode_png(2, 2, &[0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255]);
        let ok = std::fs::write(dir.join("css/base.css"), "@import url(more.css); p { color: #ff0000 }").is_ok()
            && std::fs::write(dir.join("css/more.css"), "h1 { font-size: 40px } p { margin: 0 }").is_ok()
            && std::fs::write(dir.join("blue.png"), &png).is_ok();
        assert!(ok);
        let mut e = Engine::headless(300.0);
        e.base_dir = Some(dir.clone());
        let p =
            e.load(r#"<link rel=stylesheet href="css/base.css"><link rel=stylesheet media=print href="css/more.css"><h1>T</h1><p>x</p><img src="blue.png">"#);
        let s = |t: &str| p.dom.find(t).and_then(|n| p.styles.get(n)).cloned();
        assert_eq!(s("h1").map(|s| s.font_size), Some(40.0), "@import applied");
        assert_eq!(s("p").map(|s| s.color), Some(alnilam_css::Color::rgb(255, 0, 0)));
        assert_eq!(p.stats.stylesheets, 2, "print sheet skipped");
        assert_eq!(p.images.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn has_ancestor(dom: &Document, id: NodeId, tag: &str) -> bool {
    let mut cur = dom.get(id).parent;
    while let Some(p) = cur {
        if dom.tag(p) == Some(tag) {
            return true;
        }
        cur = dom.get(p).parent;
    }
    false
}

/// SVG names the HTML parser lower-cased, restored to their case-sensitive SVG spelling.
const SVG_CASE: &[&str] = &[
    "viewBox",
    "preserveAspectRatio",
    "gradientUnits",
    "gradientTransform",
    "patternUnits",
    "patternContentUnits",
    "patternTransform",
    "clipPathUnits",
    "maskUnits",
    "maskContentUnits",
    "stdDeviation",
    "markerWidth",
    "markerHeight",
    "refX",
    "refY",
    "linearGradient",
    "radialGradient",
    "clipPath",
    "textPath",
    "foreignObject",
    "feGaussianBlur",
    "feOffset",
    "feBlend",
    "feFlood",
    "feComposite",
    "feColorMatrix",
    "feMerge",
    "feMergeNode",
];

fn svg_case(name: &str) -> &str {
    SVG_CASE.iter().find(|c| c.eq_ignore_ascii_case(name)).copied().unwrap_or(name)
}

fn xml_escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// Serialize an inline `<svg>` subtree back to standalone XML for the SVG rasterizer.
pub fn svg_markup(dom: &Document, root: NodeId) -> String {
    fn walk(dom: &Document, n: NodeId, root: bool, out: &mut String) {
        match &dom.get(n).data {
            alnilam_dom::NodeData::Element(e) => {
                let name = svg_case(&e.name);
                out.push('<');
                out.push_str(name);
                if root && e.attr("xmlns").is_none() {
                    out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
                }
                for (k, v) in &e.attrs {
                    // namespaced attributes: keep xlink:href as plain href, drop the rest
                    let k = match k.as_str() {
                        "xlink:href" => "href",
                        k if k.contains(':') => continue,
                        k => svg_case(k),
                    };
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    xml_escape(v, out);
                    out.push('"');
                }
                out.push('>');
                for &c in &dom.get(n).children {
                    walk(dom, c, false, out);
                }
                out.push_str("</");
                out.push_str(name);
                out.push('>');
            }
            alnilam_dom::NodeData::Text(t) => xml_escape(t, out),
            _ => {}
        }
    }
    let mut out = String::new();
    walk(dom, root, true, &mut out);
    out
}

#[cfg(test)]
mod svg_tests {
    use super::*;

    #[test]
    fn inline_svg_round_trips_with_svg_casing() {
        let dom = Document::parse(r#"<p><svg viewBox="0 0 10 10" width="10" height="10"><linearGradient id="g"/><path d="M0 0h10v10z" fill="red"/></svg></p>"#);
        let svg = dom.find("svg").expect("svg element");
        let xml = svg_markup(&dom, svg);
        assert!(xml.contains("viewBox=\"0 0 10 10\""), "{xml}");
        assert!(xml.contains("<linearGradient id=\"g\"></linearGradient>"), "{xml}");
        assert!(xml.contains("xmlns=\"http://www.w3.org/2000/svg\""), "{xml}");
        let d = alnilam_image::decode_sized(xml.as_bytes()).expect("rasterizes");
        assert_eq!(d.intrinsic, (10.0, 10.0));
        assert_eq!(d.image.pixel(18, 4), [255, 0, 0, 255]);
    }
}
