//! html5lib-tests tokenizer conformance harness.
//!
//! Runs every test in `tests/html5lib/tokenizer/*.test` (vendored subset of
//! https://github.com/html5lib/html5lib-tests, MIT) that starts in the Data state,
//! compares the token stream (parse errors are not compared), prints a per-file report
//! and fails if the pass count drops below the recorded baseline (a ratchet: raise
//! `BASELINE` whenever the tokenizer improves).

use alnilam_html::{Token, Tokenizer};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Minimum number of passing tests; bump when conformance improves.
const BASELINE: usize = 1467;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/html5lib/tokenizer")
}

/// Undo html5lib's `doubleEscaped` encoding (`\uXXXX` written literally). Lone surrogates → None.
fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    let mut pending_high: Option<u32> = None;
    while let Some(c) = it.next() {
        if c == '\\' && it.peek() == Some(&'u') {
            it.next();
            let hex: String = it.by_ref().take(4).collect();
            let v = u32::from_str_radix(&hex, 16).ok()?;
            if (0xD800..0xDC00).contains(&v) {
                pending_high = Some(v);
                continue;
            }
            if (0xDC00..0xE000).contains(&v) {
                let hi = pending_high.take()?;
                out.push(char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (v - 0xDC00))?);
                continue;
            }
            out.push(char::from_u32(v)?);
        } else {
            if pending_high.is_some() {
                return None;
            }
            out.push(c);
        }
    }
    pending_high.is_none().then_some(out)
}

fn unescape_value(v: &Value) -> Option<Value> {
    Some(match v {
        Value::String(s) => Value::String(unescape(s)?),
        Value::Array(a) => Value::Array(a.iter().map(unescape_value).collect::<Option<_>>()?),
        Value::Object(o) => {
            let mut m = serde_json::Map::new();
            for (k, v) in o {
                m.insert(unescape(k)?, unescape_value(v)?);
            }
            Value::Object(m)
        }
        other => other.clone(),
    })
}

fn to_html5lib(tokens: Vec<Token>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for t in tokens {
        match t {
            Token::Text(s) => {
                if let Some(Value::Array(last)) = out.last_mut() {
                    if last.first() == Some(&json!("Character")) {
                        if let Some(Value::String(prev)) = last.get_mut(1) {
                            prev.push_str(&s);
                            continue;
                        }
                    }
                }
                out.push(json!(["Character", s]));
            }
            Token::Comment(c) => out.push(json!(["Comment", c])),
            Token::Doctype(d) => {
                let name = d.split_whitespace().next().map(|n| Value::String(n.to_owned())).unwrap_or(Value::Null);
                out.push(json!(["DOCTYPE", name, null, null, true]));
            }
            Token::StartTag { name, attrs, self_closing } => {
                let mut m = serde_json::Map::new();
                for (k, v) in attrs {
                    m.entry(k).or_insert(Value::String(v));
                }
                if self_closing {
                    out.push(json!(["StartTag", name, m, true]));
                } else {
                    out.push(json!(["StartTag", name, m]));
                }
            }
            Token::EndTag { name } => out.push(json!(["EndTag", name])),
        }
    }
    out
}

/// html5lib merges adjacent Character tokens in expected output too, but some files split them.
fn normalize(v: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for t in v {
        if let (Some(Value::Array(last)), Value::Array(cur)) = (out.last_mut(), &t) {
            if last.first() == Some(&json!("Character")) && cur.first() == Some(&json!("Character")) {
                let add = cur.get(1).and_then(|s| s.as_str()).unwrap_or("").to_owned();
                if let Some(Value::String(prev)) = last.get_mut(1) {
                    prev.push_str(&add);
                    continue;
                }
            }
        }
        out.push(t);
    }
    out
}

#[test]
fn html5lib_tokenizer_subset() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir())
        .expect("vendored html5lib tests")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    files.retain(|p| p.extension().is_some_and(|e| e == "test"));
    files.sort();
    let (mut total, mut passed, mut skipped) = (0usize, 0usize, 0usize);
    let mut failures: Vec<String> = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).expect("read test file");
        let root: Value = serde_json::from_str(&text).expect("valid json");
        let Some(tests) = root.get("tests").and_then(|t| t.as_array()) else {
            continue;
        };
        let (mut fp, mut ft) = (0, 0);
        for t in tests {
            if let Some(states) = t.get("initialStates").and_then(|s| s.as_array()) {
                if !states.iter().any(|s| s == "Data state") {
                    skipped += 1;
                    continue;
                }
            }
            let double = t.get("doubleEscaped").and_then(|d| d.as_bool()).unwrap_or(false);
            let input = t.get("input").and_then(|i| i.as_str()).unwrap_or("");
            let expected = t.get("output").cloned().unwrap_or(Value::Array(vec![]));
            let (input, expected) = if double {
                match (unescape(input), unescape_value(&expected)) {
                    (Some(i), Some(e)) => (i, e),
                    _ => {
                        skipped += 1;
                        continue;
                    }
                }
            } else {
                (input.to_owned(), expected)
            };
            let expected = normalize(expected.as_array().cloned().unwrap_or_default());
            let got = to_html5lib(Tokenizer::new(&input).collect());
            ft += 1;
            if got == expected {
                fp += 1;
            } else if failures.len() < 15 {
                let desc = t.get("description").and_then(|d| d.as_str()).unwrap_or("?");
                failures.push(format!(
                    "{}: {desc}\n    input:    {input:?}\n    expected: {}\n    got:      {}",
                    f.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                    json!(expected),
                    json!(got)
                ));
            }
        }
        println!("{:<24} {fp:>5}/{ft:<5}", f.file_name().map(|n| n.to_string_lossy()).unwrap_or_default());
        total += ft;
        passed += fp;
    }
    println!(
        "html5lib tokenizer: {passed}/{total} passed ({:.1}%), {skipped} skipped (non-Data initial state or unrepresentable input)",
        100.0 * passed as f64 / total.max(1) as f64
    );
    for f in &failures {
        println!("FAIL {f}");
    }
    assert!(total > 1000, "test corpus missing");
    assert!(passed >= BASELINE, "conformance regressed: {passed} < baseline {BASELINE}");
}
