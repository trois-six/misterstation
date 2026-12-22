//! The JSON the web API writes (Batocera writes it with RapidJSON's
//! `PrettyWriter`). Not an ES file.
//!
//! A few helpers appending to a `String`: the routes write objects of
//! strings and numbers and arrays of them, nothing more. The output is
//! compact (no indentation): clients parse it, and it is about a third
//! smaller than Batocera's pretty-printed documents.

use std::fmt::Write as _;

/// Appends `s` as a JSON string literal (quotes included).
pub fn push_string(out: &mut String, s: &str) {
    out.reserve(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `s` as a JSON string literal.
pub fn string(s: &str) -> String {
    let mut out = String::new();
    push_string(&mut out, s);
    out
}

/// An object being written: `{` on creation, `}` on [`end`](Self::end).
pub struct Object<'a> {
    out: &'a mut String,
    first: bool,
}

impl<'a> Object<'a> {
    /// Starts an object at the end of `out`.
    pub fn begin(out: &'a mut String) -> Self {
        out.push('{');
        Self { out, first: true }
    }

    fn key(&mut self, key: &str) {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        push_string(self.out, key);
        self.out.push(':');
    }

    /// `"key":"value"`.
    pub fn string(&mut self, key: &str, value: &str) -> &mut Self {
        self.key(key);
        push_string(self.out, value);
        self
    }

    /// `"key":value` for a number.
    pub fn int(&mut self, key: &str, value: i64) -> &mut Self {
        self.key(key);
        let _ = write!(self.out, "{value}");
        self
    }

    /// `"key":true|false`.
    pub fn bool(&mut self, key: &str, value: bool) -> &mut Self {
        self.key(key);
        self.out.push_str(if value { "true" } else { "false" });
        self
    }

    /// `"key":["a","b"]`.
    pub fn strings<'s>(
        &mut self,
        key: &str,
        values: impl IntoIterator<Item = &'s str>,
    ) -> &mut Self {
        self.key(key);
        self.out.push('[');
        for (i, v) in values.into_iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            push_string(self.out, v);
        }
        self.out.push(']');
        self
    }

    /// `"key":value`, `value` being JSON already.
    pub fn raw(&mut self, key: &str, value: &str) -> &mut Self {
        self.key(key);
        self.out.push_str(value);
        self
    }

    /// Closes the object.
    pub fn end(self) {
        self.out.push('}');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scrapers::rapid_json::Document;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(string("a\"b\\c"), r#""a\"b\\c""#);
        assert_eq!(string("l1\nl2\t\r"), r#""l1\nl2\t\r""#);
        assert_eq!(string("\u{1}\u{1f}é"), "\"\\u0001\\u001fé\"");
        // what a JSON reader gives back
        let doc = Document::parse(string("Ca$h \"Quoted\" \\ \n\u{2}").as_bytes());
        assert_eq!(doc.root().get_string(), "Ca$h \"Quoted\" \\ \n\u{2}");
    }

    #[test]
    fn objects() {
        let mut out = String::new();
        let mut o = Object::begin(&mut out);
        o.string("name", "nes")
            .int("count", -3)
            .bool("ok", true)
            .strings("ext", [".nes", ".zip"]);
        o.end();
        assert_eq!(
            out,
            r#"{"name":"nes","count":-3,"ok":true,"ext":[".nes",".zip"]}"#
        );
        Object::begin(&mut out).end();
        assert!(out.ends_with("{}"));
    }
}
