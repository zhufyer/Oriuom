//! Layout micro-benchmark: block-only vs. text-heavy paragraphs (ApproxMetrics, best of 5), plus type sizes.
use std::time::Instant;
fn run(label: &str, html: &str) {
    let dom = alnilam_engine::Document::parse(html);
    let mut eng = alnilam_style::StyleEngine::default();
    for s in alnilam_style::author_sheets(&dom) {
        eng.add_sheet(s);
    }
    let st = eng.compute(&dom);
    let mut best = f64::MAX;
    let mut n = 0;
    for _ in 0..5 {
        let s = Instant::now();
        let lr = alnilam_layout::layout(&dom, &st, 1024.0, &alnilam_layout::ApproxMetrics);
        best = best.min(s.elapsed().as_secs_f64() * 1e3);
        n = lr.fragments.len();
    }
    println!("{label}: layout {best:.1} ms, {n} frags");
}
fn main() {
    let head = "<!doctype html><style>.c{color:#333;padding:4px} div p{margin:4px 0}</style>";
    let mut a = String::from(head);
    let mut b = String::from(head);
    let mut c = String::from(head);
    let mut d = String::from(head);
    for i in 0..20_000 {
        a.push_str("<div class=c><p></p></div>");
        b.push_str("<div class=c><p>x</p></div>");
        c.push_str(&format!("<div class=c><p>Item {i} with bold and a link and some more words to wrap.</p></div>"));
        d.push_str(&format!(
            "<div class=c><p>Item {i} with <b>bold</b> &amp; <a href='/x/{i}'>a link</a> and some more words to wrap.</p></div>"
        ));
    }
    println!(
        "sizes: Fragment {} DisplayItem {} ComputedStyle {}",
        std::mem::size_of::<alnilam_layout::Fragment>(),
        std::mem::size_of::<alnilam_paint::DisplayItem>(),
        std::mem::size_of::<alnilam_style::ComputedStyle>()
    );
    run("blocks only", &a);
    run("one word", &b);
    run("13 words", &c);
    run("bench (b, a)", &d);
}
