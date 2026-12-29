//! What changed between two versions of an edit, as a person reads it: the
//! fields that differ with both values, lines of text, the texts and parts of
//! a movie. `serve::project_diff` makes the trees from a project's files.

use std::collections::HashMap;

use serde_json::{json, Value as J};
use tempest_upk::Package;

use crate::dump::Dumper;
use crate::object::{Native, Object};
use crate::project::{hash, Hash};
use crate::swf::{text::EditText, Movie, Tag};
use crate::value::{Property, StructValue, Value};

/// A longer value is cut.
const VALUE: usize = 300;
/// Fields and lines listed for one file; the rest is counted.
pub const FIELDS: usize = 200;
const LINES: usize = 400;
/// Lines kept around a change.
const AROUND: usize = 2;

/// A row or an object without what only the file format needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    Leaf(String),
    Map(Vec<(String, Tree)>),
    List(Vec<Tree>),
    /// Content that is not readable: its size and what tells it apart.
    Bytes(usize, Hash),
    Movie(Vec<u8>),
    /// Text read by lines.
    Text(String),
}

/// One field: where it is, what it was and what it is (`None`: not there).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub at: String,
    pub was: Option<String>,
    pub now: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub fields: Vec<Change>,
    /// (`-`, `+` or ` `, the line); `@` names the field, `…` is between two stretches.
    pub lines: Vec<(char, String)>,
    /// How many more are not listed.
    pub more: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.lines.is_empty()
    }

    fn add(&mut self, at: &str, was: Option<String>, now: Option<String>) {
        if self.fields.len() < FIELDS {
            self.fields.push(Change { at: at.to_string(), was, now });
        } else {
            self.more += 1;
        }
    }

    pub fn json(&self) -> J {
        json!({
            "fields": self.fields.iter().map(|c| json!({ "at": c.at, "was": c.was, "now": c.now })).collect::<Vec<_>>(),
            "lines": self.lines.iter().map(|(k, l)| json!([k.to_string(), l])).collect::<Vec<_>>(),
            "more": self.more,
        })
    }
}

fn cut(s: &str) -> String {
    match s.char_indices().nth(VALUE) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

pub fn size(n: usize) -> String {
    match n {
        0..=1023 => format!("{n} bytes"),
        1024..=1_048_575 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

impl Tree {
    /// JSON of a project file: a row, the details.
    pub fn of_json(v: &J) -> Tree {
        match v {
            J::Object(m) => Tree::Map(m.iter().map(|(k, v)| (k.clone(), Tree::of_json(v))).collect()),
            J::Array(a) => Tree::List(a.iter().map(Tree::of_json).collect()),
            J::String(s) if s.trim_end().contains('\n') => Tree::Text(s.clone()),
            J::String(s) => Tree::Leaf(s.clone()),
            // A single is written with the digits of a double.
            J::Number(n) if n.is_f64() => Tree::Leaf(n.as_f64().filter(|f| (*f as f32) as f64 == *f).map(|f| (f as f32).to_string()).unwrap_or_else(|| n.to_string())),
            v => Tree::Leaf(v.to_string()),
        }
    }

    pub fn of_value(pkg: &Package, v: &Value) -> Tree {
        let d = Dumper::new(pkg);
        match v {
            Value::Str(s) if s.trim_end().contains('\n') => Tree::Text(s.clone()),
            Value::Str(s) => Tree::Leaf(s.clone()),
            Value::Name(n) => Tree::Leaf(pkg.fname_to_string(*n)),
            Value::Raw(b) => Tree::Bytes(b.len(), hash(b)),
            Value::Struct(StructValue::Tagged(ps)) => Tree::of_properties(pkg, ps),
            Value::Struct(StructValue::Binary(ms)) => Tree::Map(
                ms.iter()
                    .map(|m| {
                        let v = if let [one] = m.elems.as_slice() { Tree::of_value(pkg, one) } else { Tree::List(m.elems.iter().map(|e| Tree::of_value(pkg, e)).collect()) };
                        (m.name.clone(), v)
                    })
                    .collect(),
            ),
            Value::Array(items) if matches!(items.first(), Some(Value::Byte(_))) => {
                let b: Vec<u8> = items.iter().map(|v| if let Value::Byte(b) = v { *b } else { 0 }).collect();
                if matches!(b.get(..3), Some(b"GFX" | b"CFX" | b"FWS" | b"CWS")) { Tree::Movie(b) } else { Tree::Bytes(b.len(), hash(&b)) }
            }
            Value::Array(items) => Tree::List(items.iter().map(|v| Tree::of_value(pkg, v)).collect()),
            v => Tree::Leaf(d.scalar(v)),
        }
    }

    fn of_properties(pkg: &Package, ps: &[Property]) -> Tree {
        Tree::Map(
            ps.iter()
                .map(|p| {
                    let name = pkg.fname_to_string(p.name);
                    (if p.array_index > 0 { format!("{name}[{}]", p.array_index) } else { name }, Tree::of_value(pkg, &p.value))
                })
                .collect(),
        )
    }

    pub fn of_object(pkg: &Package, o: &Object) -> Tree {
        let Tree::Map(mut m) = Tree::of_properties(pkg, &o.properties) else { unreachable!("properties are a map") };
        // A texture is shown as a picture instead.
        if !matches!(&o.native, Native::Texture2D(_)) {
            let mut text = String::new();
            Dumper::new(pkg).native(&o.native, &mut text);
            if !text.trim().is_empty() {
                m.push(("Content".into(), Tree::Text(text)));
            }
        }
        Tree::Map(m)
    }

    /// In a few words, for a value that is there on one side only.
    fn short(&self) -> String {
        match self {
            Tree::Leaf(s) => cut(s),
            Tree::Text(s) => cut(s.trim()),
            Tree::Bytes(n, _) => size(*n),
            Tree::Movie(b) => format!("a movie, {}", size(b.len())),
            Tree::List(l) if l.is_empty() => "empty".into(),
            Tree::List(l) if l.iter().all(|t| matches!(t, Tree::Leaf(_))) && l.len() <= 12 => cut(&l.iter().map(Tree::short).collect::<Vec<_>>().join(", ")),
            Tree::List(l) => format!("{} {}", l.len(), if l.len() == 1 { "entry" } else { "entries" }),
            Tree::Map(m) => cut(&m.iter().take(8).map(|(k, v)| format!("{k}: {}", v.short())).collect::<Vec<_>>().join(", ")),
        }
    }
}

/// What differs between two versions of one thing.
pub fn compare(was: Option<&Tree>, now: Option<&Tree>) -> Changes {
    let mut out = Changes::default();
    walk(was, now, "", &mut out);
    out
}

fn inside(at: &str, k: &str) -> String {
    match (at.is_empty(), k.starts_with('[')) {
        (true, _) => k.to_string(),
        (_, true) => format!("{at}{k}"),
        _ => format!("{at}.{k}"),
    }
}

fn walk(was: Option<&Tree>, now: Option<&Tree>, at: &str, out: &mut Changes) {
    if was == now {
        return;
    }
    match (was, now) {
        (Some(Tree::Map(a)), Some(Tree::Map(b))) => {
            let find = |m: &'_ [(String, Tree)], k: &str| m.iter().position(|(n, _)| n == k);
            for (k, v) in a {
                walk(Some(v), find(b, k).map(|i| &b[i].1), &inside(at, k), out);
            }
            for (k, v) in b.iter().filter(|(k, _)| find(a, k).is_none()) {
                walk(None, Some(v), &inside(at, k), out);
            }
        }
        (None, Some(Tree::Text(b))) if at.is_empty() => out.lines.extend(lines("", b)),
        (Some(Tree::Text(a)), None) if at.is_empty() => out.lines.extend(lines(a, "")),
        // A whole new row or object: its fields one by one.
        (None, Some(Tree::Map(b))) if at.is_empty() => b.iter().for_each(|(k, v)| out.add(k, None, Some(v.short()))),
        (Some(Tree::Map(a)), None) if at.is_empty() => a.iter().for_each(|(k, v)| out.add(k, Some(v.short()), None)),
        (Some(Tree::List(a)), Some(Tree::List(b))) => {
            let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
            let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
            let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
            if x.len() == y.len() {
                for (i, (p, q)) in x.iter().zip(y).enumerate() {
                    walk(Some(p), Some(q), &inside(at, &format!("[{}]", head + i)), out);
                }
                return;
            }
            // Taken out and put in, whatever moved because of it.
            let mut used = vec![false; y.len()];
            let mut gone = Vec::new();
            for (i, p) in x.iter().enumerate() {
                match (0..y.len()).find(|&j| !used[j] && y[j] == *p) {
                    Some(j) => used[j] = true,
                    None => gone.push((i, p)),
                }
                if x.len() * y.len() > 4_000_000 {
                    out.add(at, Some(format!("{} entries", a.len())), Some(format!("{} entries", b.len())));
                    return;
                }
            }
            for (i, p) in gone {
                out.add(&inside(at, &format!("[{}]", head + i)), Some(p.short()), None);
            }
            for (j, q) in y.iter().enumerate().filter(|(j, _)| !used[*j]) {
                out.add(&inside(at, &format!("[{}]", head + j)), None, Some(q.short()));
            }
        }
        (Some(Tree::Movie(a)), Some(Tree::Movie(b))) => movies(a, b, at, out),
        (Some(Tree::Text(a)), Some(Tree::Text(b) | Tree::Leaf(b))) | (Some(Tree::Leaf(a)), Some(Tree::Text(b))) => {
            if !at.is_empty() {
                out.lines.push(('@', at.to_string()));
            }
            out.lines.extend(lines(a, b));
        }
        (a, b) => {
            let (a, b) = (a.map(Tree::short), b.map(Tree::short));
            // The same words, and still not the same.
            if a == b {
                return out.add(at, a, b.map(|b| format!("{b}, other content")));
            }
            out.add(at, a, b);
        }
    }
}

/// Two texts line by line, with what is around each change.
pub fn lines(a: &str, b: &str) -> Vec<(char, String)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<(char, &str)> = a[..head].iter().map(|l| (' ', *l)).collect();
    if x.len() * y.len() <= 4_000_000 {
        // Longest common subsequence.
        let w = y.len() + 1;
        let mut t = vec![0u32; (x.len() + 1) * w];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                t[i * w + j] = if x[i] == y[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() || j < y.len() {
            if i < x.len() && j < y.len() && x[i] == y[j] {
                out.push((' ', x[i]));
                (i, j) = (i + 1, j + 1);
            } else if i < x.len() && (j == y.len() || t[(i + 1) * w + j] >= t[i * w + j + 1]) {
                out.push(('-', x[i]));
                i += 1;
            } else {
                out.push(('+', y[j]));
                j += 1;
            }
        }
    } else {
        out.extend(x.iter().map(|l| ('-', *l)));
        out.extend(y.iter().map(|l| ('+', *l)));
    }
    out.extend(a[a.len() - tail..].iter().map(|l| (' ', *l)));
    let near = |i: usize| (i.saturating_sub(AROUND)..=(i + AROUND).min(out.len() - 1)).any(|k| out[k].0 != ' ');
    let mut kept: Vec<(char, String)> = Vec::new();
    let mut skipped = false;
    for (i, (k, l)) in out.iter().enumerate() {
        if !near(i) {
            skipped = true;
            continue;
        }
        if std::mem::take(&mut skipped) && !kept.is_empty() {
            kept.push(('…', String::new()));
        }
        if kept.len() >= LINES {
            kept.push(('…', "more lines are not shown".into()));
            break;
        }
        kept.push((*k, cut(l)));
    }
    kept
}

/// What a tag of a movie is, for a count of them.
fn part(t: &Tag) -> &'static str {
    match t.code {
        2 | 22 | 32 | 83 | 46 | 84 => "shapes",
        6 | 20 | 21 | 35 | 36 | 90 | 1001 | 1009 => "pictures",
        10 | 48 | 75 | 13 | 62 | 73 | 88 | 91 => "fonts",
        11 | 33 | 37 => "texts",
        12 | 59 | 82 => "scripts",
        39 => "clips",
        7 | 34 => "buttons",
        _ => "other parts",
    }
}

fn movies(a: &[u8], b: &[u8], at: &str, out: &mut Changes) {
    let (Ok(x), Ok(y)) = (Movie::parse(a), Movie::parse(b)) else {
        return out.add(at, Some(size(a.len())), Some(format!("{}, other content", size(b.len()))));
    };
    let texts = |m: &Movie| -> HashMap<u16, String> { m.tags.iter().filter(|t| t.code == 37).filter_map(|t| EditText::parse(&t.data)).map(|e| (e.id, e.text.unwrap_or_default())).collect() };
    let (tx, ty) = (texts(&x), texts(&y));
    let mut ids: Vec<&u16> = tx.keys().chain(ty.keys().filter(|k| !tx.contains_key(k))).collect();
    ids.sort();
    for id in ids {
        if tx.get(id) != ty.get(id) {
            out.add(&format!("Text {id}"), tx.get(id).map(|t| cut(t)), ty.get(id).map(|t| cut(t)));
        }
    }
    // Everything else by kind: the parts only one side has.
    let mut count: HashMap<(u16, Hash), i64> = HashMap::new();
    for (m, by) in [(&x, -1), (&y, 1)] {
        for t in &m.tags {
            *count.entry((t.code, hash(&t.data))).or_default() += by;
        }
    }
    let kinds: HashMap<u16, &str> = x.tags.iter().chain(&y.tags).map(|t| (t.code, part(t))).collect();
    let mut sums: std::collections::BTreeMap<&str, (i64, i64)> = Default::default();
    for ((code, _), n) in count {
        let s = sums.entry(kinds[&code]).or_default();
        if n < 0 { s.0 -= n } else { s.1 += n }
    }
    for (kind, (gone, new)) in sums.into_iter().filter(|(k, s)| *s != (0, 0) && *k != "texts") {
        let changed = gone.min(new);
        let said: Vec<String> = [(changed, "changed"), (new - changed, "added"), (gone - changed, "removed")].iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{n} {w}")).collect();
        let mut name = kind.to_string();
        name[..1].make_ascii_uppercase();
        out.add(&name, None, Some(said.join(", ")));
    }
    if x.header != y.header {
        out.add("Size, speed or length", None, Some("changed".into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(a: J, b: J) -> Vec<(String, Option<String>, Option<String>)> {
        compare(Some(&Tree::of_json(&a)).filter(|_| !a.is_null()), Some(&Tree::of_json(&b)).filter(|_| !b.is_null())).fields.into_iter().map(|c| (c.at, c.was, c.now)).collect()
    }
    fn s(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    #[test]
    fn fields_say_what_changed() {
        assert_eq!(told(json!({ "A": 1, "B": 0.20000000298023224, "C": "x" }), json!({ "A": 2, "B": 0.5, "C": "x" })), [("A".into(), s("1"), s("2")), ("B".into(), s("0.2"), s("0.5"))]);
        assert_eq!(told(json!({ "A": 1 }), json!({ "B": 2 })), [("A".into(), s("1"), None), ("B".into(), None, s("2"))]);
        // New and deleted things list what they have.
        assert_eq!(told(J::Null, json!({ "A": 1 })), [("A".into(), None, s("1"))]);
        assert_eq!(told(json!({ "A": 1 }), J::Null), [("A".into(), s("1"), None)]);
        assert!(told(json!({ "A": [1, 2] }), json!({ "A": [1, 2] })).is_empty());
    }

    #[test]
    fn lists_name_the_entry() {
        assert_eq!(told(json!({ "L": [{ "X": 1 }, { "X": 2 }] }), json!({ "L": [{ "X": 1 }, { "X": 3 }] })), [("L[1].X".into(), s("2"), s("3"))]);
        // One put in the middle is one change, not every one after it.
        assert_eq!(told(json!({ "L": [1, 2, 3] }), json!({ "L": [1, 9, 2, 3] })), [("L[1]".into(), None, s("9"))]);
        assert_eq!(told(json!({ "L": [1, 2, 3, 4] }), json!({ "L": [1, 4] })), [("L[1]".into(), s("2"), None), ("L[2]".into(), s("3"), None)]);
    }

    #[test]
    fn text_is_compared_by_lines() {
        let a = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj";
        let l = lines(a, &a.replace("b\n", "B\n").replace("\nj", "\nj\nk"));
        let shown: String = l.iter().map(|(k, l)| format!("{k}{l}|")).collect();
        assert_eq!(shown, " a|-b|+B| c| d|…| i| j|+k|");
        assert!(lines(a, a).is_empty());
        assert_eq!(lines("", "x"), [('+', "x".to_string())]);
    }

    #[test]
    fn what_cannot_be_read_is_still_said() {
        let b = |n: u8| Tree::Bytes(4, hash(&[n]));
        let c = compare(Some(&b(1)), Some(&b(2)));
        assert_eq!((c.fields[0].was.as_deref(), c.fields[0].now.as_deref()), (Some("4 bytes"), Some("4 bytes, other content")));
        let long = "é".repeat(VALUE + 5);
        assert_eq!(Tree::Leaf(long).short().chars().count(), VALUE + 1);
    }
}
