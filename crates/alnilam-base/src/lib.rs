//! انواع پایه: Atom (interned string) و خطاها
#![forbid(unsafe_code)]

use std::collections::HashMap;

/// شناسه‌ی رشته‌ی intern شده؛ مقایسه O(1).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Atom(pub u32);

/// جدول interning ساده؛ در فاز ۱ با نسخه‌ی lock-free جایگزین می‌شود.
#[derive(Default)]
pub struct Interner {
    map: HashMap<Box<str>, Atom>,
    strings: Vec<Box<str>>,
}

impl Interner {
    pub fn intern(&mut self, s: &str) -> Atom {
        if let Some(&a) = self.map.get(s) {
            return a;
        }
        let a = Atom(self.strings.len() as u32);
        self.strings.push(s.into());
        self.map.insert(s.into(), a);
        a
    }
    pub fn resolve(&self, a: Atom) -> &str {
        &self.strings[a.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_string_same_atom() {
        let mut i = Interner::default();
        let a = i.intern("div");
        assert_eq!(a, i.intern("div"));
        assert_ne!(a, i.intern("span"));
        assert_eq!(i.resolve(a), "div");
    }
}
