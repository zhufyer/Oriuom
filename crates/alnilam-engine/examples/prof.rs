//! Micro-profile of the latin bench: style, layout (font vs approx metrics), display list.
use std::time::Instant;
fn main() {
    let mut html = String::from("<!doctype html><style>.c{color:#333;padding:4px} div p{margin:4px 0} #h{font-size:2em}</style><h1 id=h>Bench</h1>");
    for i in 0..20_000 {
        html.push_str(&format!(
            "<div class=c><p>Item {i} with <b>bold</b> &amp; <a href='/x/{i}'>a link</a> and some more words to wrap.</p></div>"
        ));
    }
    let dom = alnilam_engine::Document::parse(&html);
    let mut eng = alnilam_style::StyleEngine::default();
    for s in alnilam_style::author_sheets(&dom) {
        eng.add_sheet(s);
    }
    for _ in 0..2 {
        let s = Instant::now();
        let st = eng.compute(&dom);
        println!("style {:?}", s.elapsed());
        let fonts = alnilam_engine::FontSet::system().expect("fonts");
        let s = Instant::now();
        let lr = alnilam_layout::layout(&dom, &st, 1024.0, &fonts);
        println!("layout(font) {:?} frags {}", s.elapsed(), lr.fragments.len());
        let s = Instant::now();
        let lr2 = alnilam_layout::layout(&dom, &st, 1024.0, &alnilam_layout::ApproxMetrics);
        println!("layout(approx) {:?} frags {}", s.elapsed(), lr2.fragments.len());
        let s = Instant::now();
        let dl = alnilam_paint::build_display_list(&lr.fragments);
        println!("display list {:?} {}", s.elapsed(), dl.len());
        let s = Instant::now();
        drop(lr);
        drop(lr2);
        drop(dl);
        drop(st);
        println!("drop {:?}", s.elapsed());
    }
}
