use alnilam_engine::Engine;

#[test]
fn scripts_build_the_rendered_page() {
    let html = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/scripting.html")).unwrap();
    let page = Engine::headless(800.0).load(&html);
    assert_eq!(page.stats.scripts, 2);
    assert!(page.stats.errors.is_empty(), "{:?}", page.stats.errors);
    let mut title = String::new();
    page.dom.text_content(page.dom.find("h1").unwrap(), &mut title);
    assert!(title.contains('8'), "{title}");
    assert!(page.display_list.len() > 20);
}

#[test]
fn scripting_can_be_disabled() {
    let mut e = Engine::headless(400.0);
    e.scripting = false;
    let page = e.load("<p id=x>a</p><script>document.getElementById('x').textContent='b'</script>");
    let mut t = String::new();
    page.dom.text_content(page.dom.find("p").unwrap(), &mut t);
    assert_eq!(t.trim(), "a");
    assert_eq!(page.stats.scripts, 0);
}
