//! ISO operator priorities and associativity shared by source and term readers.
use std::collections::BTreeMap;
#[derive(Debug, Clone)]
pub(crate) struct Operators(pub BTreeMap<String, Vec<(u16, String)>>);
impl Default for Operators {
    fn default() -> Self {
        let mut table = Self(BTreeMap::new());
        for (p, s, names) in [
            (1200, "xfx", vec![":-", "-->"]),
            (1200, "fx", vec![":-", "?-"]),
            (1150, "fx", vec!["dynamic", "multifile", "discontiguous"]),
            (1100, "xfy", vec![";"]),
            (1050, "xfy", vec!["->"]),
            (1000, "xfy", vec![","]),
            (900, "fy", vec!["\\+"]),
            (
                700,
                "xfx",
                vec![
                    "=", "\\=", "==", "\\==", "@<", "@=<", "@>", "@>=", "=..", "is", "=:=", "=\\=",
                    "<", "=<", ">", ">=",
                ],
            ),
            (500, "yfx", vec!["+", "-", "/\\", "\\/", "xor"]),
            (
                400,
                "yfx",
                vec!["*", "/", "//", "div", "mod", "rem", "<<", ">>"],
            ),
            (200, "xfx", vec!["**"]),
            (200, "xfy", vec!["^"]),
            (200, "fy", vec!["+", "-", "\\"]),
        ] {
            for n in names {
                table.set(p, s, n);
            }
        }
        table
    }
}
impl Operators {
    pub(crate) fn set(&mut self, p: u16, s: &str, n: &str) {
        let entries = self.0.entry(n.into()).or_default();
        entries.retain(|(_, old)| {
            !((s.starts_with('f') && old.starts_with('f'))
                || (s.ends_with('f') && old.ends_with('f'))
                || (s.len() == 3 && old.len() == 3))
        });
        if p > 0 {
            entries.push((p, s.into()));
        }
    }
}
