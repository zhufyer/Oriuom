//! پل به موتور JavaScript
#![forbid(unsafe_code)]

/// موتور JS قابل تعویض (SpiderMonkey / V8 / Boa).
pub trait ScriptEngine {
    fn eval(&mut self, source: &str) -> Result<String, String>;
}
