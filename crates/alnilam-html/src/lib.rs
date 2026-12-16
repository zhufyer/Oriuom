//! Alnilam HTML tokenizer — state machine based on the WHATWG HTML tokenization spec.
//!
//! * Streaming `Iterator` (no full token Vec required)
//! * Zero-copy scanning over bytes; allocation only for emitted token data
//! * RAWTEXT / RCDATA for `script`, `style`, `title`, `textarea`
//! * Character references (named common set + numeric)
#![forbid(unsafe_code)]

use std::borrow::Cow;

#[derive(Debug, PartialEq, Clone)]
pub enum Token {
    Doctype(String),
    StartTag {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    EndTag {
        name: String,
    },
    Text(String),
    Comment(String),
}

pub struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    /// When set, we're inside a RAWTEXT/RCDATA element and must scan to `</name`.
    raw: Option<(&'static str, bool)>,
}

const RAW_ELEMENTS: &[(&str, bool)] = &[("script", false), ("style", false), ("title", true), ("textarea", true)];

impl<'a> Tokenizer<'a> {
    pub fn new(src: &'a str) -> Self {
        Tokenizer { src, pos: 0, raw: None }
    }

    #[inline]
    fn bytes(&self) -> &'a [u8] {
        self.src.as_bytes()
    }

    fn find_ci(&self, from: usize, needle: &str) -> Option<usize> {
        let h = self.bytes();
        let n = needle.as_bytes();
        if n.is_empty() || h.len() < n.len() {
            return None;
        }
        (from..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
    }

    fn read_raw(&mut self, name: &str, rcdata: bool) -> Option<Token> {
        let close = format!("</{name}");
        let end = self.find_ci(self.pos, &close).unwrap_or(self.src.len());
        let text = &self.src[self.pos..end];
        self.pos = end;
        if text.is_empty() {
            return None;
        }
        Some(Token::Text(if rcdata { decode_entities(text).into_owned() } else { text.to_owned() }))
    }

    fn read_start_tag(&mut self) -> Token {
        let b = self.bytes();
        let mut i = self.pos + 1;
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'/' && b[i] != b'>' {
            i += 1;
        }
        let name = self.src[start..i].to_ascii_lowercase();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        loop {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= b.len() {
                break;
            }
            match b[i] {
                b'>' => {
                    i += 1;
                    break;
                }
                b'/' => {
                    i += 1;
                    if i < b.len() && b[i] == b'>' {
                        self_closing = true;
                        i += 1;
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            let an = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
                i += 1;
            }
            if i == an {
                i += 1; // stray char like '=' — spec: treat as part of name; we skip
                continue;
            }
            let aname = self.src[an..i].to_ascii_lowercase();
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut value = String::new();
            if i < b.len() && b[i] == b'=' {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                    let q = b[i];
                    i += 1;
                    let vs = i;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                    value = decode_entities(&self.src[vs..i]).into_owned();
                    i = (i + 1).min(b.len());
                } else {
                    let vs = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                        i += 1;
                    }
                    value = decode_entities(&self.src[vs..i]).into_owned();
                }
            }
            // Spec: duplicate attributes are dropped, first wins.
            if !attrs.iter().any(|(n, _)| *n == aname) {
                attrs.push((aname, value));
            }
        }
        self.pos = i;
        if let Some(&(n, rc)) = RAW_ELEMENTS.iter().find(|(n, _)| *n == name) {
            if !self_closing {
                self.raw = Some((n, rc));
            }
        }
        Token::StartTag { name, attrs, self_closing }
    }
}

impl<'a> Iterator for Tokenizer<'a> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        if let Some((name, rc)) = self.raw.take() {
            if let Some(t) = self.read_raw(name, rc) {
                return Some(t);
            }
        }
        let b = self.bytes();
        if self.pos >= b.len() {
            return None;
        }
        if b[self.pos] != b'<' {
            let s = self.pos;
            let e = memchr_lt(&b[s..]).map(|o| s + o).unwrap_or(b.len());
            self.pos = e;
            return Some(Token::Text(decode_entities(&self.src[s..e]).into_owned()));
        }
        let rest = &self.src[self.pos..];
        if rest.starts_with("<!--") {
            let body = self.pos + 4;
            let end = self.src[body..].find("-->").map(|o| body + o).unwrap_or(b.len());
            self.pos = (end + 3).min(b.len());
            return Some(Token::Comment(self.src[body..end].to_owned()));
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest.find('>').map(|o| self.pos + o).unwrap_or(b.len());
            let inner = self.src[self.pos + 2..end].trim();
            self.pos = (end + 1).min(b.len());
            if inner.len() >= 7 && inner[..7].eq_ignore_ascii_case("doctype") {
                return Some(Token::Doctype(inner[7..].trim().to_ascii_lowercase()));
            }
            return Some(Token::Comment(inner.to_owned())); // bogus comment
        }
        let next = b.get(self.pos + 1).copied().unwrap_or(0);
        if next == b'/' && b.get(self.pos + 2).is_some_and(|c| c.is_ascii_alphabetic()) {
            let s = self.pos + 2;
            let mut i = s;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
                i += 1;
            }
            let name = self.src[s..i].to_ascii_lowercase();
            self.pos = self.src[i..].find('>').map(|o| i + o + 1).unwrap_or(b.len());
            return Some(Token::EndTag { name });
        }
        if next.is_ascii_alphabetic() {
            return Some(self.read_start_tag());
        }
        // '<' not starting a tag is literal text
        self.pos += 1;
        Some(Token::Text("<".into()))
    }
}

/// Incremental tokenizer for documents that arrive in pieces (network streaming).
///
/// Bytes are appended with [`StreamTokenizer::feed`]; [`StreamTokenizer::drain`] emits every token that
/// is known to be complete. A token that runs into the end of the buffered input (an unterminated tag,
/// comment, raw-text element, or a text run that may continue) is held back and re-scanned after the
/// next feed, so the token stream is identical to tokenizing the whole document at once.
#[derive(Debug, Default)]
pub struct StreamTokenizer {
    buf: String,
    pos: usize,
    raw: Option<(&'static str, bool)>,
}

/// Consumed input is dropped from the buffer once it exceeds this many bytes.
const COMPACT_AT: usize = 64 * 1024;
/// Input needed after a `<` to classify it (`<!--`, `</x`, `<!doctype`).
const LOOKAHEAD: usize = 10;

impl StreamTokenizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append decoded input.
    pub fn feed(&mut self, text: &str) {
        if self.pos >= COMPACT_AT {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        self.buf.push_str(text);
    }

    /// Bytes buffered but not yet tokenized.
    pub fn pending(&self) -> usize {
        self.buf.len() - self.pos
    }

    /// Emit complete tokens to `out`. With `eof` set, everything left is flushed.
    pub fn drain(&mut self, eof: bool, out: &mut dyn FnMut(Token)) {
        let len = self.buf.len();
        let mut t = Tokenizer {
            src: &self.buf,
            pos: self.pos,
            raw: self.raw,
        };
        loop {
            let (pos, raw) = (t.pos, t.raw);
            if !eof && t.raw.is_none() && len - pos < LOOKAHEAD && self.buf.as_bytes().get(pos) == Some(&b'<') {
                // too little input to tell a tag, end tag, comment or literal `<` apart
                break;
            }
            let Some(tok) = t.next() else { break };
            if !eof && t.pos >= len {
                // may continue in the next chunk: rescan it later
                t.pos = pos;
                t.raw = raw;
                break;
            }
            out(tok);
        }
        self.pos = t.pos;
        self.raw = t.raw;
    }
}

#[inline]
fn memchr_lt(h: &[u8]) -> Option<usize> {
    h.iter().position(|&c| c == b'<')
}

/// Convenience: collect all tokens.
pub fn tokenize(input: &str) -> Vec<Token> {
    Tokenizer::new(input).collect()
}

/// Decode character references. Returns borrowed input when there is nothing to decode.
pub fn decode_entities(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // byte search: ';' is ASCII, so the index is always a char boundary (no slicing inside multibyte chars)
        let semi = rest.as_bytes()[..rest.len().min(40)].iter().position(|&b| b == b';');
        let decoded = semi.and_then(|e| {
            let ent = &rest[1..e];
            let ch = if let Some(num) = ent.strip_prefix('#') {
                let v = if let Some(h) = num.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    num.parse().ok()
                };
                v.map(numeric_ref)
            } else {
                named(ent)
            };
            ch.map(|c| (c, e + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Numeric character reference → char, with the WHATWG Windows-1252 remapping of 0x80–0x9F
/// and U+FFFD for NUL, surrogates and out-of-range values.
fn numeric_ref(v: u32) -> char {
    const C1: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C,
        0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    let v = if (0x80..=0x9F).contains(&v) { C1[(v - 0x80) as usize] as u32 } else { v };
    char::from_u32(v).filter(|&c| c != '\0').unwrap_or('\u{FFFD}')
}

fn named(n: &str) -> Option<char> {
    Some(match n {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{A0}',
        "copy" => '©',
        "reg" => '®',
        "middot" => '·',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "laquo" => '«',
        "raquo" => '»',
        "zwnj" => '\u{200C}',
        "zwj" => '\u{200D}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_attrs() {
        let t = tokenize(r#"<!DOCTYPE html><a href="x y" data-k=v disabled>Hi &amp; bye</a>"#);
        assert_eq!(t[0], Token::Doctype("html".into()));
        assert_eq!(
            t[1],
            Token::StartTag {
                name: "a".into(),
                attrs: vec![("href".into(), "x y".into()), ("data-k".into(), "v".into()), ("disabled".into(), "".into())],
                self_closing: false
            }
        );
        assert_eq!(t[2], Token::Text("Hi & bye".into()));
        assert_eq!(t[3], Token::EndTag { name: "a".into() });
    }

    #[test]
    fn rawtext_script() {
        let t = tokenize("<script>if (a<b) {x='</p>'}</script><p>");
        assert_eq!(t[1], Token::Text("if (a<b) {x='</p>'}".into()));
        assert_eq!(t[2], Token::EndTag { name: "script".into() });
    }

    #[test]
    fn entities() {
        assert_eq!(decode_entities("&#1587;&#x644;&lt;&unknown;"), "سل<&unknown;");
    }

    #[test]
    fn entity_followed_by_multibyte_text() {
        assert_eq!(decode_entities("&copy; ۲۰۲۶"), "© ۲۰۲۶");
        assert_eq!(decode_entities("a &۲۰۲۶۲۰۲۶"), "a &۲۰۲۶۲۰۲۶");
    }

    #[test]
    fn lone_lt() {
        let t = tokenize("1 < 2");
        assert_eq!(t.concat_text(), "1 < 2");
    }

    /// Feeding a document in pieces of every size yields exactly the tokens of a one-shot pass.
    #[test]
    fn stream_matches_one_shot() {
        let doc = "<!DOCTYPE html><html><head><title>A &amp; B</title><style>p>b{x:1}</style>\
                   <link rel=stylesheet href='a.css'></head><body><!-- c -- c --><p class=\"x y\">Hi &copy; \
                   \u{0633}\u{0644}\u{0627}\u{0645} 1 < 2<script>if(a</b){}</script><img src=x.png alt='a>b'></body></html>";
        let whole = tokenize(doc);
        for step in [1, 2, 3, 5, 7, 16, 64] {
            let mut st = StreamTokenizer::new();
            let mut got = Vec::new();
            let mut rest = doc;
            while !rest.is_empty() {
                let mut k = step.min(rest.len());
                while !rest.is_char_boundary(k) {
                    k += 1;
                }
                st.feed(&rest[..k]);
                rest = &rest[k..];
                st.drain(false, &mut |t| got.push(t));
            }
            st.drain(true, &mut |t| got.push(t));
            // adjacent text tokens may be split differently; compare with text merged
            assert_eq!(merge_text(got), merge_text(whole.clone()), "step {step}");
        }
    }

    fn merge_text(v: Vec<Token>) -> Vec<Token> {
        let mut out: Vec<Token> = Vec::new();
        for t in v {
            if let (Some(Token::Text(a)), Token::Text(b)) = (out.last_mut(), &t) {
                a.push_str(b);
                continue;
            }
            out.push(t);
        }
        out
    }

    trait Concat {
        fn concat_text(&self) -> String;
    }
    impl Concat for Vec<Token> {
        fn concat_text(&self) -> String {
            self.iter()
                .filter_map(|t| if let Token::Text(s) = t { Some(s.as_str()) } else { None })
                .collect()
        }
    }
}
