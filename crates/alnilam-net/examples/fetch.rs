//! `cargo run -p alnilam-net --example fetch -- URL…` — fetch URLs and print a summary.
fn main() {
    let c = alnilam_net::Client::new();
    for u in std::env::args().skip(1) {
        match c.get(&u) {
            Ok(r) => {
                let (text, enc) = r.html_text();
                println!(
                    "{} → {} {} · {} wire / {} decoded bytes · {} · enc {} · {} redirects · {:?} · {} chars",
                    u,
                    r.url,
                    r.status,
                    r.wire_bytes,
                    r.body.len(),
                    r.header("content-encoding").unwrap_or("identity"),
                    enc,
                    r.redirects,
                    r.elapsed,
                    text.chars().count()
                );
            }
            Err(e) => println!("{u} → error: {e}"),
        }
    }
}
