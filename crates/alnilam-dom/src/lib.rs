//! Alnilam DOM — arena-allocated tree with a simplified HTML5 tree builder.
//!
//! All nodes live in one contiguous `Vec<Node>` addressed by `NodeId(u32)`:
//! no `Rc`, no `RefCell`, cache-friendly traversal, freed in one go.
#![forbid(unsafe_code)]

use alnilam_html::{StreamTokenizer, Token, Tokenizer};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

impl NodeId {
    #[inline]
    pub fn idx(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone)]
pub struct ElementData {
    pub name: String,
    pub attrs: Vec<(String, String)>,
}

impl ElementData {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }
    pub fn has_class(&self, c: &str) -> bool {
        self.attr("class").is_some_and(|v| v.split_ascii_whitespace().any(|x| x == c))
    }
}

#[derive(Debug, Clone)]
pub enum NodeData {
    Document,
    Element(ElementData),
    Text(String),
    Comment(String),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub data: NodeData,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

pub struct Document {
    pub nodes: Vec<Node>,
    pub quirks: bool,
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr",
];
const HEAD_ONLY: &[&str] = &["base", "link", "meta", "title", "style", "script", "noscript"];
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "fieldset",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
    "figure",
    "details",
];

impl Document {
    pub const ROOT: NodeId = NodeId(0);

    #[inline]
    pub fn get(&self, id: NodeId) -> &Node {
        &self.nodes[id.idx()]
    }

    pub fn element(&self, id: NodeId) -> Option<&ElementData> {
        match &self.get(id).data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    /// Insert a new node as child number `index` of `parent` (clamped); returns its id.
    pub fn insert_child(&mut self, parent: NodeId, index: usize, data: NodeData) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node {
            data,
            parent: Some(parent),
            children: Vec::new(),
        });
        let kids = &mut self.nodes[parent.idx()].children;
        let at = index.min(kids.len());
        kids.insert(at, id);
        id
    }

    pub fn tag(&self, id: NodeId) -> Option<&str> {
        self.element(id).map(|e| e.name.as_str())
    }

    fn append(&mut self, parent: NodeId, data: NodeData) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node {
            data,
            parent: Some(parent),
            children: Vec::new(),
        });
        self.nodes[parent.idx()].children.push(id);
        id
    }

    fn append_text(&mut self, parent: NodeId, t: &str) {
        if let Some(&last) = self.nodes[parent.idx()].children.last() {
            if let NodeData::Text(s) = &mut self.nodes[last.idx()].data {
                s.push_str(t);
                return;
            }
        }
        self.append(parent, NodeData::Text(t.to_owned()));
    }

    /// Find first element by tag name (depth-first).
    pub fn find(&self, tag: &str) -> Option<NodeId> {
        (0..self.nodes.len() as u32).map(NodeId).find(|&n| self.tag(n) == Some(tag))
    }

    /// Parse a whole HTML document with implied html/head/body and common auto-closing rules.
    pub fn parse(html: &str) -> Self {
        let mut b = Builder::new();
        for tok in Tokenizer::new(html) {
            b.token(tok);
        }
        b.doc
    }

    /// Visible text (skipping head/script/style), one line per text run.
    pub fn text_content(&self, id: NodeId, out: &mut String) {
        match &self.get(id).data {
            NodeData::Text(t) => {
                let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                if !t.is_empty() {
                    out.push_str(&t);
                    out.push('\n');
                }
            }
            NodeData::Element(e) if matches!(e.name.as_str(), "head" | "script" | "style") => {}
            _ => {
                for &c in &self.get(id).children {
                    self.text_content(c, out);
                }
            }
        }
    }

    /// Debug dump of the tree.
    pub fn dump(&self) -> String {
        let mut s = String::new();
        self.dump_rec(Self::ROOT, 0, &mut s);
        s
    }
    fn dump_rec(&self, id: NodeId, d: usize, s: &mut String) {
        let pad = "  ".repeat(d);
        match &self.get(id).data {
            NodeData::Document => s.push_str("#document\n"),
            NodeData::Element(e) => s.push_str(&format!("{pad}<{}>\n", e.name)),
            NodeData::Text(t) => s.push_str(&format!("{pad}\"{}\"\n", t.trim())),
            NodeData::Comment(_) => {}
        }
        for &c in &self.get(id).children {
            self.dump_rec(c, d + 1, s);
        }
    }
}

/// Incremental parser: builds the DOM while the document is still arriving.
///
/// Every start tag is reported to the caller's hook the moment it is tokenized, which is how the
/// engine discovers stylesheets and images to fetch before the rest of the HTML has been received.
#[derive(Default)]
pub struct StreamParser {
    tok: StreamTokenizer,
    b: Option<Builder>,
}

/// Called with the tag name and attributes of each start tag as it is parsed.
pub type StartTagHook<'h> = dyn FnMut(&str, &[(String, String)]) + 'h;

impl StreamParser {
    pub fn new() -> Self {
        StreamParser {
            tok: StreamTokenizer::new(),
            b: Some(Builder::new()),
        }
    }

    fn pump(&mut self, eof: bool, hook: &mut StartTagHook<'_>) {
        let b = self.b.get_or_insert_with(Builder::new);
        self.tok.drain(eof, &mut |t| {
            if let Token::StartTag { name, attrs, .. } = &t {
                hook(name, attrs);
            }
            b.token(t);
        });
    }

    /// Parse as much of `text` (the next piece of the decoded document) as is complete.
    pub fn feed(&mut self, text: &str, hook: &mut StartTagHook<'_>) {
        self.tok.feed(text);
        self.pump(false, hook);
    }

    /// Nodes built so far.
    pub fn node_count(&self) -> usize {
        self.b.as_ref().map_or(0, |b| b.doc.nodes.len())
    }

    /// Flush the remaining input and return the document.
    pub fn finish(mut self, hook: &mut StartTagHook<'_>) -> Document {
        self.pump(true, hook);
        self.b.take().map(|b| b.doc).unwrap_or_else(|| Builder::new().doc)
    }
}

struct Builder {
    doc: Document,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
}

impl Builder {
    fn new() -> Self {
        Builder {
            doc: Document {
                nodes: vec![Node {
                    data: NodeData::Document,
                    parent: None,
                    children: vec![],
                }],
                quirks: true,
            },
            stack: vec![Document::ROOT],
            html: None,
            head: None,
            body: None,
        }
    }

    fn ensure_html(&mut self) -> NodeId {
        if let Some(h) = self.html {
            return h;
        }
        let h = self.doc.append(
            Document::ROOT,
            NodeData::Element(ElementData {
                name: "html".into(),
                attrs: vec![],
            }),
        );
        self.html = Some(h);
        self.stack = vec![Document::ROOT, h];
        h
    }

    fn ensure_head(&mut self) -> NodeId {
        if let Some(h) = self.head {
            return h;
        }
        let html = self.ensure_html();
        let h = self.doc.append(
            html,
            NodeData::Element(ElementData {
                name: "head".into(),
                attrs: vec![],
            }),
        );
        self.head = Some(h);
        h
    }

    fn ensure_body(&mut self) -> NodeId {
        if let Some(b) = self.body {
            return b;
        }
        self.ensure_head();
        let html = self.ensure_html();
        let b = self.doc.append(
            html,
            NodeData::Element(ElementData {
                name: "body".into(),
                attrs: vec![],
            }),
        );
        self.body = Some(b);
        self.stack = vec![Document::ROOT, html, b];
        b
    }

    fn cur(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(Document::ROOT)
    }

    fn open_index(&self, name: &str) -> Option<usize> {
        self.stack.iter().rposition(|&n| self.doc.tag(n) == Some(name))
    }

    fn close(&mut self, name: &str) {
        if let Some(i) = self.open_index(name) {
            if i >= 2 {
                self.stack.truncate(i);
            }
        }
    }

    fn token(&mut self, tok: Token) {
        match tok {
            Token::Doctype(d) => self.doc.quirks = d != "html",
            Token::Comment(c) => {
                let cur = self.cur();
                self.doc.append(cur, NodeData::Comment(c));
            }
            Token::Text(t) => {
                if self.body.is_none() && t.trim().is_empty() {
                    return;
                }
                let in_head_raw = self.body.is_none() && matches!(self.doc.tag(self.cur()), Some("title" | "style" | "script"));
                if !in_head_raw {
                    self.ensure_body();
                }
                let cur = self.cur();
                self.doc.append_text(cur, &t);
            }
            Token::StartTag { name, attrs, self_closing } => self.start(name, attrs, self_closing),
            Token::EndTag { name } => match name.as_str() {
                "html" | "body" | "head" => {}
                "p" if self.open_index("p").is_none() => {
                    // spec: </p> without open p inserts an empty <p>
                    let b = self.ensure_body();
                    let cur = self.cur();
                    let _ = b;
                    self.doc.append(
                        cur,
                        NodeData::Element(ElementData {
                            name: "p".into(),
                            attrs: vec![],
                        }),
                    );
                }
                _ => self.close(&name),
            },
        }
    }

    fn start(&mut self, name: String, attrs: Vec<(String, String)>, self_closing: bool) {
        match name.as_str() {
            "html" => {
                let h = self.ensure_html();
                merge_attrs(&mut self.doc, h, attrs);
                return;
            }
            "head" => {
                self.ensure_head();
                return;
            }
            "body" => {
                let b = self.ensure_body();
                merge_attrs(&mut self.doc, b, attrs);
                return;
            }
            _ => {}
        }
        let parent = if self.body.is_none() && HEAD_ONLY.contains(&name.as_str()) {
            self.ensure_head()
        } else {
            self.ensure_body();
            if CLOSES_P.contains(&name.as_str()) {
                self.close("p");
            }
            match name.as_str() {
                "li" => self.close("li"),
                "dt" | "dd" => {
                    self.close("dt");
                    self.close("dd");
                }
                "option" => self.close("option"),
                _ => {}
            }
            self.cur()
        };
        let void = self_closing || VOID.contains(&name.as_str());
        let id = self.doc.append(parent, NodeData::Element(ElementData { name, attrs }));
        if !void {
            self.stack.push(id);
        }
    }
}

fn merge_attrs(doc: &mut Document, id: NodeId, attrs: Vec<(String, String)>) {
    if let NodeData::Element(e) = &mut doc.nodes[id.idx()].data {
        for (k, v) in attrs {
            if e.attr(&k).is_none() {
                e.attrs.push((k, v));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_parser_matches_and_reports_tags_early() {
        let html = "<!doctype html><html><head><link rel=stylesheet href=a.css><title>T</title></head>\
                    <body><p>one <b>two</b> three<img src=x.png><table><tr><td>c</table></body></html>";
        let whole = Document::parse(html);
        let mut p = StreamParser::new();
        let mut seen: Vec<(String, usize)> = Vec::new();
        let mut fed = 0;
        for chunk in html.as_bytes().chunks(9) {
            let text = std::str::from_utf8(chunk).unwrap_or("");
            fed += text.len();
            p.feed(text, &mut |name, _| seen.push((name.to_owned(), fed)));
        }
        let doc = p.finish(&mut |name, _| seen.push((name.to_owned(), usize::MAX)));
        assert_eq!(doc.dump(), whole.dump());
        let link_at = seen.iter().find(|s| s.0 == "link").map_or(usize::MAX, |s| s.1);
        assert!(link_at < 80, "stylesheet link reported after {link_at} of {} bytes", html.len());
        assert!(seen.iter().any(|s| s.0 == "img" && s.1 < html.len()));
    }

    #[test]
    fn implied_structure() {
        let d = Document::parse("<title>T</title><p>one<p>two");
        assert_eq!(
            d.dump(),
            "#document\n  <html>\n    <head>\n      <title>\n        \"T\"\n    <body>\n      <p>\n        \"one\"\n      <p>\n        \"two\"\n"
        );
        assert!(d.quirks);
    }

    #[test]
    fn li_autoclose_and_text() {
        let d = Document::parse("<!doctype html><ul><li>a<li>b</ul>");
        assert!(!d.quirks);
        let mut s = String::new();
        d.text_content(Document::ROOT, &mut s);
        assert_eq!(s, "a\nb\n");
        let ul = d.find("ul").unwrap();
        assert_eq!(d.get(ul).children.len(), 2);
    }

    #[test]
    fn classes() {
        let d = Document::parse(r#"<div id=x class="a  b">"#);
        let e = d.element(d.find("div").unwrap()).unwrap();
        assert!(e.has_class("b") && e.id() == Some("x"));
    }
}
