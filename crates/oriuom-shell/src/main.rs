//! Oriuom shell — headless driver for the Alnilam engine.
//!
//!   oriuom-shell <page.html | http(s)://…> [out.png] [--width 1024] [--height 768] [--max-height 30000]
//!                [--dark] [--hover ID] [--no-stream] [--scroll-y N]
//!   oriuom-shell --bench            (parser/pipeline throughput)
//!
//! `--height` is the viewport height (media queries, vh); the PNG covers the whole page up to
//! `--max-height` pixels (default 30000, hard limit 60000). Network pages are parsed while they
//! download; `--no-stream` restores the download-then-parse path (for comparison). `--scroll-y N`
//! renders just the viewport scrolled down by N pixels (fixed and sticky boxes placed for it).
#![forbid(unsafe_code)]

use alnilam_engine::{Engine, ENGINE_NAME, ENGINE_VERSION};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let width = flag_value(&args, "--width").and_then(|v| v.parse().ok()).unwrap_or(1024.0);
    println!("Oriuom · {ENGINE_NAME} {ENGINE_VERSION}");
    if args.iter().any(|a| a == "--bench") {
        bench(width);
        return ExitCode::SUCCESS;
    }
    // positional args are the ones not consumed by flags
    let mut positional = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--width" | "--height" | "--hover" | "--max-height" | "--scroll-y" => i += 2,
            a if a.starts_with("--") => i += 1,
            a => {
                positional.push(a.to_owned());
                i += 1;
            }
        }
    }
    let target = positional.first().cloned().unwrap_or_else(|| "examples/hello.html".into());
    let out = positional.get(1).filter(|a| a.ends_with(".png")).cloned().unwrap_or_else(|| "out.png".into());
    let max_h: usize = flag_value(&args, "--max-height").and_then(|v| v.parse().ok()).unwrap_or(30_000);

    let mut engine = Engine::new(width);
    engine.viewport_height = flag_value(&args, "--height").and_then(|v| v.parse().ok()).unwrap_or(768.0);
    engine.dark = args.iter().any(|a| a == "--dark");
    engine.hover_id = flag_value(&args, "--hover").map(str::to_owned);
    engine.streaming = !args.iter().any(|a| a == "--no-stream");
    let scroll: Option<f32> = flag_value(&args, "--scroll-y").and_then(|v| v.parse().ok());
    engine.scroll_y = scroll.unwrap_or(0.0);
    let is_url = target.starts_with("http://") || target.starts_with("https://") || target.starts_with("file://");
    let mut page = if is_url {
        match engine.load_url(&target) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("cannot load {target}: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        let s = Instant::now();
        let html = match std::fs::read(&target) {
            Ok(h) => alnilam_engine::decode_html(&h),
            Err(e) => {
                eprintln!("cannot read {target}: {e}");
                return ExitCode::FAILURE;
            }
        };
        engine.base_dir = Path::new(&target).parent().map(Path::to_path_buf);
        let read = s.elapsed();
        let mut p = engine.load(&html);
        p.timings.net_html = read;
        p
    };
    let canvas = if scroll.is_some() {
        engine.raster_viewport(&mut page)
    } else {
        engine.raster(&mut page, max_h)
    };
    if let Err(e) = std::fs::write(&out, canvas.encode_png()) {
        eprintln!("cannot write {out}: {e}");
        return ExitCode::FAILURE;
    }
    let t = &page.timings;
    let st = &page.stats;
    if let Some(u) = &st.url {
        println!("url {u} · {} bytes ({})", st.html_bytes, st.encoding);
    }
    println!(
        "nodes {} · fragments {} · display items {} · stylesheets {} ({} KB, {} rules) · images {}/{} ({} KB) · preloaded {}",
        page.dom.nodes.len(),
        page.fragments.len(),
        page.display_list.len(),
        st.stylesheets,
        st.css_bytes / 1024,
        st.css_rules,
        st.images_loaded,
        st.images_found,
        st.image_bytes / 1024,
        st.preloaded
    );
    if let (Some(first), Some(done)) = (st.first_subresource_at, st.html_done_at) {
        println!(
            "streamed: first subresource requested at {:.0} ms, HTML complete at {:.0} ms ({} pieces, {} late fetches)",
            first.as_secs_f64() * 1e3,
            done.as_secs_f64() * 1e3,
            st.html_chunks,
            st.late_fetches
        );
    }
    for e in st.errors.iter().take(12) {
        println!("  warning: {e}");
    }
    println!(
        "network html {:?} · parse {:?} · network subresources (after parse) {:?} · css {:?} · image decode {:?} · style {:?} · layout {:?} · display list {:?} · raster {:?} · total {:?}",
        t.net_html,
        t.parse,
        t.net_resources,
        t.css,
        t.images,
        t.style,
        t.layout,
        t.display_list,
        t.raster,
        t.total()
    );
    let fonts = engine.fonts.as_ref().map(|f| f.source).unwrap_or("none (greeked)");
    println!(
        "fonts: {fonts} · page height {:.0}px · wrote {out} ({}x{})",
        page.content_height, canvas.width, canvas.height
    );
    ExitCode::SUCCESS
}

fn bench(width: f32) {
    let mut html = String::from("<!doctype html><style>.c{color:#333;padding:4px} div p{margin:4px 0} #h{font-size:2em}</style><h1 id=h>Bench</h1>");
    for i in 0..20_000 {
        html.push_str(&format!(
            "<div class=c><p>Item {i} with <b>bold</b> &amp; <a href='/x/{i}'>a link</a> and some more words to wrap.</p></div>"
        ));
    }
    run_bench("latin", &html, width);
    // RTL/shaping bench: Persian text exercises rustybuzz + bidi on every word
    let mut fa =
        String::from("<!doctype html><html dir=rtl><style>.c{padding:4px} p{margin:4px 0} li:nth-child(odd){color:#335} a[href^='/x']{color:#36f}</style>");
    for i in 0..5_000 {
        fa.push_str(&format!(
            "<div class=c><p>مورد {i} با متن <b>پررنگ</b> و <a href='/x/{i}'>یک پیوند</a> و چند واژه‌ی دیگر برای شکستن خط، همراه با Rust.</p></div>"
        ));
    }
    run_bench("persian (shaped, bidi)", &fa, width);
}

fn run_bench(label: &str, html: &str, width: f32) {
    let mb = html.len() as f64 / 1e6;
    let s = Instant::now();
    let n = alnilam_engine::Document::parse(html).nodes.len();
    let dt = s.elapsed().as_secs_f64();
    println!("[{label}] parse: {mb:.1} MB, {n} nodes in {:.1} ms → {:.0} MB/s", dt * 1e3, mb / dt);
    let mut engine = Engine::new(width);
    engine.load_resources = false;
    // best of 3 to reduce noise on shared machines
    let mut best: Option<alnilam_engine::Timings> = None;
    let mut frags = 0;
    for _ in 0..3 {
        let page = engine.load(html);
        frags = page.fragments.len();
        let t = page.timings;
        best = Some(match best {
            None => t,
            Some(b) => alnilam_engine::Timings {
                parse: b.parse.min(t.parse),
                style: b.style.min(t.style),
                layout: b.layout.min(t.layout),
                display_list: b.display_list.min(t.display_list),
                ..b
            },
        });
    }
    if let Some(t) = best {
        println!(
            "[{label}] pipeline (best of 3): parse {:?} · style {:?} · layout {:?} · display list {:?} → {} fragments",
            t.parse, t.style, t.layout, t.display_list, frags
        );
    }
}
