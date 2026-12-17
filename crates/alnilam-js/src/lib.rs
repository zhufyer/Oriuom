//! پل به موتور JavaScript — Alnilam's script runtime.
//!
//! Scripts run on [Boa](https://boajs.dev), an ECMAScript engine written in Rust. The DOM stays
//! in Alnilam's arena (`alnilam_dom::Document`); JavaScript sees it through a small set of native
//! primitives (`__d_*`, node ids as numbers) and a JS prelude that builds the familiar
//! `Node` / `Element` / `Document` / `Event` objects on top of them. This keeps the native surface
//! tiny and auditable while the Web-facing API grows in plain JavaScript.
//!
//! Supported today: DOM traversal and mutation, `querySelector(All)` (Alnilam's own selector
//! matcher), `innerHTML` / `outerHTML`, `textContent`, attributes, `classList`, `style`,
//! `dataset`, events with capture/bubble, `DOMContentLoaded` / `load`, `setTimeout`,
//! `setInterval`, `queueMicrotask`, `requestAnimationFrame` and `console`.
#![forbid(unsafe_code)]

use std::cell::RefCell;

use alnilam_dom::{Document, ElementData, NodeData, NodeId};
use boa_engine::{Context, JsArgs, JsResult, JsString, JsValue, NativeFunction, Source};

/// موتور JS قابل تعویض (SpiderMonkey / V8 / Boa).
pub trait ScriptEngine {
    fn eval(&mut self, source: &str) -> Result<String, String>;
}

/// One script to run, in document order.
#[derive(Debug, Clone)]
pub struct Script {
    /// Source text.
    pub source: String,
    /// Where it came from (URL or `inline #n`), for error messages.
    pub origin: String,
}

/// What a run of the page's scripts produced besides the mutated DOM.
#[derive(Debug, Default, Clone)]
pub struct ScriptReport {
    /// `console.*` output, one line per call, prefixed with the level for warn/error.
    pub console: Vec<String>,
    /// Uncaught exceptions and syntax errors.
    pub errors: Vec<String>,
    /// Scripts that ran (successfully or not).
    pub executed: usize,
    /// Timer and animation-frame callbacks that ran.
    pub tasks: usize,
}

thread_local! {
    static DOM: RefCell<Option<Document>> = const { RefCell::new(None) };
    static CONSOLE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

const PRELUDE: &str = include_str!("prelude.js");
/// Upper bound on timer callbacks per page, so `setInterval` cannot hang a render.
const MAX_TASKS: usize = 10_000;

/// Run `scripts` against `doc` in order, fire `DOMContentLoaded` and `load`, drain the timer
/// queue (virtual time, bounded), and hand back the mutated document.
pub fn run_scripts(doc: Document, scripts: &[Script]) -> (Document, ScriptReport) {
    DOM.with(|d| *d.borrow_mut() = Some(doc));
    CONSOLE.with(|c| c.borrow_mut().clear());
    let mut report = ScriptReport::default();
    let mut ctx = Context::default();
    install(&mut ctx);
    if let Err(e) = ctx.eval(Source::from_bytes(PRELUDE)) {
        report.errors.push(format!("prelude: {e}"));
    }
    for s in scripts {
        report.executed += 1;
        if let Err(e) = ctx.eval(Source::from_bytes(s.source.as_bytes())) {
            report.errors.push(format!("{}: {e}", s.origin));
        }
        drain_jobs(&mut ctx, &mut report);
    }
    for step in ["__fireReady()", "__fireLoad()"] {
        if let Err(e) = ctx.eval(Source::from_bytes(step)) {
            report.errors.push(format!("{step}: {e}"));
        }
        drain_jobs(&mut ctx, &mut report);
    }
    for _ in 0..MAX_TASKS {
        match ctx.eval(Source::from_bytes("__runTask()")) {
            Ok(v) if v.as_boolean() == Some(true) => report.tasks += 1,
            Ok(_) => break,
            Err(e) => {
                report.tasks += 1;
                report.errors.push(format!("timer: {e}"));
            }
        }
        drain_jobs(&mut ctx, &mut report);
    }
    report.console = CONSOLE.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let doc = DOM.with(|d| d.borrow_mut().take()).unwrap_or_else(|| Document::parse(""));
    (doc, report)
}

fn drain_jobs(ctx: &mut Context, report: &mut ScriptReport) {
    if let Err(e) = ctx.run_jobs() {
        report.errors.push(format!("job: {e}"));
    }
}

/// A standalone JS context with `console` only (no DOM), for quick evaluation and tests.
pub struct BoaEngine {
    ctx: Context,
}

impl Default for BoaEngine {
    fn default() -> Self {
        let mut ctx = Context::default();
        install(&mut ctx);
        BoaEngine { ctx }
    }
}

impl ScriptEngine for BoaEngine {
    fn eval(&mut self, source: &str) -> Result<String, String> {
        let v = self.ctx.eval(Source::from_bytes(source.as_bytes())).map_err(|e| e.to_string())?;
        v.to_string(&mut self.ctx).map(|s| s.to_std_string_escaped()).map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------- native primitives

type Native = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;

fn install(ctx: &mut Context) {
    let fns: &[(&str, usize, Native)] = &[
        ("__console", 2, n_console),
        ("__d_kind", 1, n_kind),
        ("__d_tag", 1, n_tag),
        ("__d_parent", 1, n_parent),
        ("__d_children", 1, n_children),
        ("__d_attr", 2, n_attr),
        ("__d_attrs", 1, n_attrs),
        ("__d_set_attr", 3, n_set_attr),
        ("__d_rm_attr", 2, n_rm_attr),
        ("__d_text", 1, n_text),
        ("__d_set_text", 2, n_set_text),
        ("__d_data", 1, n_data),
        ("__d_set_data", 2, n_set_data),
        ("__d_create", 1, n_create),
        ("__d_create_text", 1, n_create_text),
        ("__d_create_comment", 1, n_create_comment),
        ("__d_insert", 3, n_insert),
        ("__d_remove", 1, n_remove),
        ("__d_query", 3, n_query),
        ("__d_matches", 2, n_matches),
        ("__d_html", 2, n_html),
        ("__d_set_html", 2, n_set_html),
        ("__d_clone", 2, n_clone),
    ];
    for (name, len, f) in fns {
        let _ = ctx.register_global_builtin_callable(JsString::from(*name), *len, NativeFunction::from_fn_ptr(*f));
    }
}

fn arg_str(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<String> {
    Ok(args.get_or_undefined(i).to_string(ctx)?.to_std_string_escaped())
}

fn arg_id(args: &[JsValue], i: usize, ctx: &mut Context) -> JsResult<Option<NodeId>> {
    let n = args.get_or_undefined(i).to_number(ctx)?;
    let ok = n >= 0.0 && n.fract() == 0.0 && DOM.with(|d| d.borrow().as_ref().is_some_and(|d| (n as usize) < d.nodes.len()));
    Ok(ok.then_some(NodeId(n as u32)))
}

fn s(v: &str) -> JsValue {
    JsValue::from(JsString::from(v))
}

fn num(id: Option<NodeId>) -> JsValue {
    JsValue::from(id.map_or(-1.0, |i| i.0 as f64))
}

fn with_dom<R>(f: impl FnOnce(&mut Document) -> R) -> Option<R> {
    DOM.with(|d| d.borrow_mut().as_mut().map(f))
}

fn n_console(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let level = arg_str(a, 0, ctx)?;
    let msg = arg_str(a, 1, ctx)?;
    let line = match level.as_str() {
        "log" | "info" | "debug" => msg,
        l => format!("[{l}] {msg}"),
    };
    CONSOLE.with(|c| c.borrow_mut().push(line));
    Ok(JsValue::undefined())
}

fn n_kind(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::from(0)) };
    let k = with_dom(|d| match d.get(id).data {
        NodeData::Element(_) => 1,
        NodeData::Text(_) => 3,
        NodeData::Comment(_) => 8,
        NodeData::Document => 9,
    });
    Ok(JsValue::from(k.unwrap_or(0)))
}

fn n_tag(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(s("")) };
    Ok(s(&with_dom(|d| d.tag(id).unwrap_or("").to_string()).unwrap_or_default()))
}

fn n_parent(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(num(None)) };
    Ok(num(with_dom(|d| d.get(id).parent).flatten()))
}

fn join_ids(ids: &[NodeId]) -> String {
    ids.iter().map(|i| i.0.to_string()).collect::<Vec<_>>().join(",")
}

fn n_children(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(s("")) };
    Ok(s(&with_dom(|d| join_ids(&d.get(id).children)).unwrap_or_default()))
}

fn elem_mut(d: &mut Document, id: NodeId) -> Option<&mut ElementData> {
    match &mut d.nodes[id.idx()].data {
        NodeData::Element(e) => Some(e),
        _ => None,
    }
}

fn n_attr(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::null()) };
    let k = arg_str(a, 1, ctx)?.to_ascii_lowercase();
    let v = with_dom(|d| d.element(id).and_then(|e| e.attr(&k)).map(str::to_string)).flatten();
    Ok(v.map_or(JsValue::null(), |v| s(&v)))
}

fn n_attrs(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(s("")) };
    let v = with_dom(|d| {
        d.element(id)
            .map(|e| e.attrs.iter().map(|(k, v)| format!("{k}\u{1}{v}")).collect::<Vec<_>>().join("\u{2}"))
    });
    Ok(s(&v.flatten().unwrap_or_default()))
}

fn n_set_attr(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::undefined()) };
    let k = arg_str(a, 1, ctx)?.to_ascii_lowercase();
    let v = arg_str(a, 2, ctx)?;
    with_dom(|d| {
        if let Some(e) = elem_mut(d, id) {
            match e.attrs.iter_mut().find(|(n, _)| *n == k) {
                Some(slot) => slot.1 = v,
                None => e.attrs.push((k, v)),
            }
        }
    });
    Ok(JsValue::undefined())
}

fn n_rm_attr(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::undefined()) };
    let k = arg_str(a, 1, ctx)?.to_ascii_lowercase();
    with_dom(|d| {
        if let Some(e) = elem_mut(d, id) {
            e.attrs.retain(|(n, _)| *n != k);
        }
    });
    Ok(JsValue::undefined())
}

fn n_text(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(s("")) };
    let t = with_dom(|d| {
        let mut out = String::new();
        d.text_content(id, &mut out);
        out
    });
    Ok(s(&t.unwrap_or_default()))
}

fn detach(d: &mut Document, id: NodeId) {
    if let Some(p) = d.nodes[id.idx()].parent.take() {
        d.nodes[p.idx()].children.retain(|&c| c != id);
    }
}

fn clear_children(d: &mut Document, id: NodeId) {
    for c in std::mem::take(&mut d.nodes[id.idx()].children) {
        d.nodes[c.idx()].parent = None;
    }
}

fn n_set_text(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::undefined()) };
    let t = arg_str(a, 1, ctx)?;
    with_dom(|d| match &mut d.nodes[id.idx()].data {
        NodeData::Text(x) | NodeData::Comment(x) => *x = t,
        _ => {
            clear_children(d, id);
            if !t.is_empty() {
                d.insert_child(id, usize::MAX, NodeData::Text(t));
            }
        }
    });
    Ok(JsValue::undefined())
}

fn n_data(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::null()) };
    let v = with_dom(|d| match &d.get(id).data {
        NodeData::Text(x) | NodeData::Comment(x) => Some(x.clone()),
        _ => None,
    });
    Ok(v.flatten().map_or(JsValue::null(), |v| s(&v)))
}

fn n_set_data(this: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    n_set_text(this, a, ctx)
}

/// New nodes are created detached: inserted under the root, then unlinked, so they get an id
/// but stay out of the tree until a script inserts them.
fn create(data: NodeData) -> Option<NodeId> {
    with_dom(|d| {
        let id = d.insert_child(Document::ROOT, usize::MAX, data);
        detach(d, id);
        id
    })
}

fn n_create(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let name = arg_str(a, 0, ctx)?.to_ascii_lowercase();
    Ok(num(create(NodeData::Element(ElementData { name, attrs: Vec::new() }))))
}

fn n_create_text(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let t = arg_str(a, 0, ctx)?;
    Ok(num(create(NodeData::Text(t))))
}

fn n_create_comment(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let t = arg_str(a, 0, ctx)?;
    Ok(num(create(NodeData::Comment(t))))
}

fn is_ancestor(d: &Document, a: NodeId, mut n: NodeId) -> bool {
    loop {
        if n == a {
            return true;
        }
        match d.get(n).parent {
            Some(p) => n = p,
            None => return false,
        }
    }
}

/// `__d_insert(parent, child, before)`: move `child` under `parent` before `before` (-1 = end).
fn n_insert(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let (Some(p), Some(c)) = (arg_id(a, 0, ctx)?, arg_id(a, 1, ctx)?) else {
        return Ok(JsValue::from(false));
    };
    let before = arg_id(a, 2, ctx)?;
    let ok = with_dom(|d| {
        if is_ancestor(d, c, p) {
            return false; // HierarchyRequestError
        }
        detach(d, c);
        let kids = &mut d.nodes[p.idx()].children;
        let at = before.and_then(|b| kids.iter().position(|&k| k == b)).unwrap_or(kids.len());
        kids.insert(at, c);
        d.nodes[c.idx()].parent = Some(p);
        true
    });
    Ok(JsValue::from(ok.unwrap_or(false)))
}

fn n_remove(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    if let Some(id) = arg_id(a, 0, ctx)? {
        with_dom(|d| detach(d, id));
    }
    Ok(JsValue::undefined())
}

fn parse_list(sel: &str) -> Vec<alnilam_css::Selector> {
    split_top_commas(sel).iter().filter_map(|s| alnilam_css::parse_selector(s)).collect()
}

fn split_top_commas(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, 0);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn descendants(d: &Document, root: NodeId, out: &mut Vec<NodeId>) {
    for &c in &d.get(root).children {
        out.push(c);
        descendants(d, c, out);
    }
}

fn n_query(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(root) = arg_id(a, 0, ctx)? else { return Ok(s("")) };
    let sels = parse_list(&arg_str(a, 1, ctx)?);
    let all = a.get_or_undefined(2).to_boolean();
    let r = with_dom(|d| {
        let mut nodes = Vec::new();
        descendants(d, root, &mut nodes);
        let mut hits = Vec::new();
        for id in nodes {
            if let Some(e) = d.element(id) {
                if sels.iter().any(|s| alnilam_style::matches(d, id, e, s)) {
                    hits.push(id);
                    if !all {
                        break;
                    }
                }
            }
        }
        join_ids(&hits)
    });
    Ok(s(&r.unwrap_or_default()))
}

fn n_matches(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::from(false)) };
    let sels = parse_list(&arg_str(a, 1, ctx)?);
    let r = with_dom(|d| d.element(id).is_some_and(|e| sels.iter().any(|s| alnilam_style::matches(d, id, e, s))));
    Ok(JsValue::from(r.unwrap_or(false)))
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr",
];
const RAW: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes", "plaintext"];

fn escape(t: &str, attr: bool, out: &mut String) {
    for ch in t.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '"' if attr => out.push_str("&quot;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

/// HTML fragment serialization (the algorithm behind `innerHTML` / `outerHTML`).
pub fn serialize(d: &Document, id: NodeId, outer: bool, out: &mut String) {
    let node = d.get(id);
    match &node.data {
        NodeData::Text(t) => {
            let raw = node.parent.and_then(|p| d.tag(p)).is_some_and(|t| RAW.contains(&t));
            if raw {
                out.push_str(t);
            } else {
                escape(t, false, out);
            }
        }
        NodeData::Comment(c) => {
            out.push_str("<!--");
            out.push_str(c);
            out.push_str("-->");
        }
        NodeData::Document => {
            for &c in &node.children {
                serialize(d, c, true, out);
            }
        }
        NodeData::Element(e) => {
            if outer {
                out.push('<');
                out.push_str(&e.name);
                for (k, v) in &e.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape(v, true, out);
                    out.push('"');
                }
                out.push('>');
                if VOID.contains(&e.name.as_str()) {
                    return;
                }
            }
            for &c in &node.children {
                serialize(d, c, true, out);
            }
            if outer {
                out.push_str("</");
                out.push_str(&e.name);
                out.push('>');
            }
        }
    }
}

fn n_html(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(s("")) };
    let outer = a.get_or_undefined(1).to_boolean();
    let r = with_dom(|d| {
        let mut out = String::new();
        serialize(d, id, outer, &mut out);
        out
    });
    Ok(s(&r.unwrap_or_default()))
}

/// Copy `src`'s subtree from `from` under `parent` in `to`.
fn graft(from: &Document, src: NodeId, to: &mut Document, parent: NodeId) -> NodeId {
    let id = to.insert_child(parent, usize::MAX, from.get(src).data.clone());
    for &c in &from.get(src).children {
        graft(from, c, to, id);
    }
    id
}

/// Parse `html` as a fragment in a `<body>` (or `<head>` for head-only content) context.
fn parse_fragment(html: &str) -> (Document, Vec<NodeId>) {
    let frag = Document::parse(&format!("<!DOCTYPE html><html><head></head><body>{html}</body></html>"));
    let mut kids = Vec::new();
    if let Some(h) = frag.find("head") {
        kids.extend(frag.get(h).children.iter().copied());
    }
    if let Some(b) = frag.find("body") {
        kids.extend(frag.get(b).children.iter().copied());
    }
    (frag, kids)
}

fn n_set_html(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(JsValue::undefined()) };
    let html = arg_str(a, 1, ctx)?;
    let (frag, kids) = parse_fragment(&html);
    with_dom(|d| {
        clear_children(d, id);
        for k in kids {
            graft(&frag, k, d, id);
        }
    });
    Ok(JsValue::undefined())
}

fn n_clone(_: &JsValue, a: &[JsValue], ctx: &mut Context) -> JsResult<JsValue> {
    let Some(id) = arg_id(a, 0, ctx)? else { return Ok(num(None)) };
    let deep = a.get_or_undefined(1).to_boolean();
    let r = with_dom(|d| {
        let copy = d.insert_child(Document::ROOT, usize::MAX, d.get(id).data.clone());
        detach(d, copy);
        if deep {
            let kids = d.get(id).children.clone();
            let src = Document {
                nodes: d.nodes.clone(),
                quirks: d.quirks,
            };
            for k in kids {
                graft(&src, k, d, copy);
            }
        }
        copy
    });
    Ok(num(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(html: &str, js: &str) -> (Document, ScriptReport) {
        let doc = Document::parse(html);
        run_scripts(
            doc,
            &[Script {
                source: js.into(),
                origin: "test".into(),
            }],
        )
    }

    fn body_html(d: &Document) -> String {
        let mut out = String::new();
        serialize(d, d.find("body").unwrap(), false, &mut out);
        out
    }

    #[test]
    fn evaluates_ecmascript() {
        let mut e = BoaEngine::default();
        assert_eq!(e.eval("[1,2,3].map(x => x * 2).join('-')").unwrap(), "2-4-6");
        assert_eq!(e.eval("class A { #x = 4; get x() { return this.#x } }; new A().x").unwrap(), "4");
    }

    #[test]
    fn console_and_errors_are_reported() {
        let (_, r) = run("<p>hi</p>", "console.log('a', 1, {b: 2}); console.warn('w'); nope();");
        assert_eq!(r.console, vec!["a 1 {\"b\":2}", "[warn] w"]);
        assert_eq!(r.errors.len(), 1);
    }

    #[test]
    fn mutates_the_dom() {
        let (d, r) = run(
            "<div id=app><p class=x>one</p></div>",
            r#"
            const app = document.getElementById('app');
            const li = document.createElement('span');
            li.textContent = 'two';
            li.setAttribute('data-k', 'v');
            app.appendChild(li);
            app.querySelector('p.x').classList.add('y');
            document.querySelector('p').remove();
            app.insertAdjacentHTML('beforeend', '<b>three</b>');
            "#,
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(body_html(&d), r#"<div id="app"><span data-k="v">two</span><b>three</b></div>"#);
    }

    #[test]
    fn inner_html_and_query_all() {
        let (d, r) = run(
            "<ul id=l></ul>",
            r#"
            const l = document.querySelector('#l');
            l.innerHTML = [1,2,3].map(i => `<li class="i${i % 2}">${i}</li>`).join('');
            for (const li of document.querySelectorAll('li.i1, li:last-child')) li.style.color = 'red';
            console.log(l.children.length, l.innerHTML.length > 0, document.querySelectorAll('li').length);
            "#,
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.console, vec!["3 true 3"]);
        assert!(body_html(&d).contains(r#"<li class="i1" style="color: red;">1</li>"#));
    }

    #[test]
    fn events_bubble_and_timers_run_in_order() {
        let (d, r) = run(
            "<div id=o><button id=b>x</button></div>",
            r#"
            const log = [];
            document.getElementById('o').addEventListener('click', e => log.push('outer:' + e.target.id));
            document.getElementById('b').addEventListener('click', () => log.push('button'));
            document.addEventListener('DOMContentLoaded', () => log.push('ready'));
            window.addEventListener('load', () => log.push('load'));
            setTimeout(() => log.push('t20'), 20);
            setTimeout(() => log.push('t10'), 10);
            Promise.resolve().then(() => log.push('micro'));
            let n = 0; const iv = setInterval(() => { if (++n === 3) { clearInterval(iv); document.body.dataset.done = log.join(','); } }, 5);
            document.getElementById('b').click();
            "#,
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let body = d.element(d.find("body").unwrap()).unwrap();
        assert_eq!(body.attr("data-done"), Some("button,outer:b,micro,ready,load,t10"));
        assert!(r.tasks >= 4);
    }

    #[test]
    fn runaway_interval_is_bounded() {
        let (_, r) = run("", "setInterval(() => {}, 0);");
        assert_eq!(r.tasks, MAX_TASKS);
    }
}
