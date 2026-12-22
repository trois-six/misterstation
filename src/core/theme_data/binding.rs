//! `{namespace:path}` bindings of the `batocera` theme dialect
//! (Batocera's `BindingManager`): a STRING, FLOAT, COLOR, BOOLEAN or PATH
//! property whose value contains `{`, `:` and `}` is stored as a
//! [`Binding`] next to the element's properties, compiled once when the
//! theme is parsed. The components bound to a game or a system resolve it
//! on each cursor change ([`Binding::resolve_string`] and friends) through
//! a [`BindingSource`]; nothing happens per frame.

use super::expr::{self, Expr, Scope, Value};
use crate::core::utils::string_util;

/// A value read through a binding (`BindableProperty`).
#[derive(Debug, Clone, PartialEq)]
pub enum BoundValue {
    Str(String),
    /// A file path (no `Unknown` / `None` default text).
    Path(String),
    Bool(bool),
    Int(i64),
    Float(f64),
}

impl BoundValue {
    /// `BindableProperty::toString()`: the value itself, not translated.
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            Self::Str(s) | Self::Path(s) => s.clone(),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => expr::std_to_string(*f),
        }
    }
}

/// What bindings read: the selected game, its system, global values and
/// settings (`game`, `system`, `global`, `settings` namespaces), resolved
/// by the component layer.
pub trait BindingSource {
    /// Whether an item (game or system) is bound. Without one, every
    /// binding is replaced by an empty text (Batocera's null bindable).
    fn has_item(&self) -> bool {
        true
    }

    /// The value of `{namespace:path}` (`path` may chain objects:
    /// `system:name`); `None` leaves the binding unresolved.
    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue>;

    /// `_()`.
    fn translate(&self, text: &str) -> String {
        text.to_owned()
    }
}

/// A compiled binding expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// The value as written (after `${}` substitution), with Batocera's
    /// `{binding:` and `{collection:` aliases rewritten.
    source: Box<str>,
    /// The expression form, `None` when the value does not parse as an
    /// expression (a text template like `Year: {game:year}`).
    expr: Option<Expr>,
    /// The value is a single binding (`{game:image}`) and nothing else.
    unique: bool,
}

/// `str.find("{") && str.find(":") && str.find("}")`: the binding test of
/// Batocera's `processElement`.
pub fn is_binding(value: &str) -> bool {
    value.contains('{') && value.contains(':') && value.contains('}')
}

/// The `{...}` segments of `text`, as byte ranges of the whole segment.
fn segments(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let start = pos + text[pos..].find('{')?;
        let end = start + text[start..].find('}')?;
        pos = end + 1;
        Some((start, end + 1))
    })
}

impl Binding {
    /// Compiles a bound value; `as_color` for color properties (bare HTML
    /// colors in the expression).
    pub fn new(value: &str, as_color: bool) -> Self {
        // Retrocompatibility: {binding: is {system:, {collection: is
        // {game:collection:
        let source = value
            .replace("{binding:", "{system:")
            .replace("{collection:", "{game:collection:");
        let unique =
            source.starts_with('{') && source.ends_with('}') && source.matches('{').count() == 1;
        let expr = Expr::compile_with(&source, as_color).ok();
        Self {
            source: source.into_boxed_str(),
            expr,
            unique,
        }
    }

    /// The value as written.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether the value is a single binding and nothing else.
    #[cfg(test)]
    pub fn is_single(&self) -> bool {
        self.unique
    }

    /// The compiled expression, when the value parses as one.
    #[cfg(test)]
    pub fn expression(&self) -> Option<&Expr> {
        self.expr.as_ref()
    }

    /// The display text (`updateBoundExpression`'s `xp`): each binding
    /// replaced by its value as text (booleans `YES` / `NO`, floats
    /// `%f`; with `show_defaults`, empty is `Unknown` and `0` is `None`
    /// except for paths); unresolved bindings stay verbatim.
    pub fn text(&self, src: &dyn BindingSource, show_defaults: bool) -> String {
        let mut out = String::with_capacity(self.source.len());
        let mut last = 0;
        for (start, end) in segments(&self.source) {
            let inner = &self.source[start + 1..end - 1];
            let Some((ns, path)) = inner.split_once(':') else {
                continue;
            };
            out.push_str(&self.source[last..start]);
            last = end;
            if !src.has_item() {
                continue;
            }
            match src.get(ns, path) {
                Some(value) => out.push_str(&display(&value, src, show_defaults)),
                None => out.push_str(&self.source[start..end]),
            }
        }
        out.push_str(&self.source[last..]);
        out
    }

    fn evaluate(&self, src: &dyn BindingSource) -> Option<Value> {
        if !src.has_item() || self.unique {
            return None;
        }
        self.expr.as_ref()?.evaluate(&SourceScope(src)).ok()
    }

    /// The value of a STRING (or PATH) property: the expression's result
    /// when the value is an expression (numbers as integers), else the
    /// display text; trimmed.
    pub fn resolve_string(&self, src: &dyn BindingSource, show_defaults: bool) -> String {
        let mut xp = self.text(src, show_defaults);
        match self.evaluate(src) {
            Some(Value::Str(s)) => xp = s,
            Some(Value::Number(n)) => xp = (n as i32).to_string(),
            _ => {}
        }
        xp.trim_matches([' ', '\t']).to_owned()
    }

    /// The value of a COLOR property.
    pub fn resolve_uint(&self, src: &dyn BindingSource) -> u32 {
        let xp = self.text(src, false);
        let mut value = string_util::to_integer_i64(&xp) as u32;
        if xp != "0"
            && xp != "1"
            && let Some(Value::Number(n)) = self.evaluate(src)
        {
            // Batocera bug fixed: Batocera converts the result to an
            // `int`, which overflows for colors of red 0x80 or more
            value = n as i64 as u32;
        }
        value
    }

    /// The value of a FLOAT property.
    pub fn resolve_float(&self, src: &dyn BindingSource) -> f64 {
        let xp = self.text(src, false);
        let mut value = crate::core::utils::pugixml::as_double(&xp);
        if let Some(Value::Number(n)) = self.evaluate(src) {
            value = n;
        }
        value
    }

    /// The value of a BOOLEAN property (and of a storyboard's `enabled`).
    ///
    /// Batocera quirk kept: a single binding is only true for a boolean
    /// `true` or the integer `1`, so `<visible>{game:image}</visible>` is
    /// always false (themes write `exists({game:image})`).
    pub fn resolve_bool(&self, src: &dyn BindingSource) -> bool {
        if self.unique {
            if !src.has_item() {
                return false;
            }
            let inner = &self.source[1..self.source.len() - 1];
            return match inner.split_once(':').and_then(|(ns, p)| src.get(ns, p)) {
                Some(BoundValue::Bool(b)) => b,
                Some(BoundValue::Int(i)) => i == 1,
                _ => false,
            };
        }
        matches!(self.evaluate(src), Some(Value::Number(n)) if n != 0.0)
    }
}

/// `dataAsString`.
fn display(value: &BoundValue, src: &dyn BindingSource, show_defaults: bool) -> String {
    let (text, is_path) = match value {
        BoundValue::Str(s) => (s.clone(), false),
        BoundValue::Path(s) => (s.clone(), true),
        BoundValue::Bool(b) => (src.translate(if *b { "YES" } else { "NO" }), false),
        BoundValue::Int(i) => (i.to_string(), false),
        BoundValue::Float(f) => (expr::std_to_string(*f), false),
    };
    if show_defaults && !is_path {
        if text.is_empty() {
            return src.translate("Unknown");
        }
        if text == "0" {
            return src.translate("None");
        }
    }
    text
}

/// The expression scope of a binding: no variables, bindings from the
/// source (`dataAsEvaluable`: strings without `"`, booleans 1 / 0).
struct SourceScope<'a>(&'a dyn BindingSource);

impl Scope for SourceScope<'_> {
    fn variable(&self, _name: &str) -> Option<Value> {
        None
    }

    fn binding(&self, key: &str) -> Option<Value> {
        let (ns, path) = key.split_once(':')?;
        Some(match self.0.get(ns, path)? {
            BoundValue::Str(s) | BoundValue::Path(s) => Value::Str(s.replace('"', "")),
            BoundValue::Bool(b) => Value::Number(if b { 1.0 } else { 0.0 }),
            BoundValue::Int(i) => Value::Number(i as f64),
            BoundValue::Float(f) => Value::Number(f),
        })
    }

    fn translate(&self, text: &str) -> String {
        self.0.translate(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Game;

    impl BindingSource for Game {
        fn get(&self, ns: &str, path: &str) -> Option<BoundValue> {
            Some(match (ns, path) {
                ("game", "name") => BoundValue::Str("Sonic".to_owned()),
                ("game", "image") => BoundValue::Path("/img/sonic.png".to_owned()),
                ("game", "favorite") => BoundValue::Bool(true),
                ("game", "players") => BoundValue::Int(2),
                ("game", "rating") => BoundValue::Float(0.8),
                ("game", "genre") => BoundValue::Str(String::new()),
                ("system", "name") => BoundValue::Str("megadrive".to_owned()),
                ("game", "collection:name") => BoundValue::Str("favs".to_owned()),
                _ => return None,
            })
        }
    }

    struct NoGame;

    impl BindingSource for NoGame {
        fn has_item(&self) -> bool {
            false
        }
        fn get(&self, _: &str, _: &str) -> Option<BoundValue> {
            None
        }
    }

    #[test]
    fn detection() {
        assert!(is_binding("{game:name}"));
        assert!(is_binding("a {x:y} b"));
        assert!(!is_binding("{game}"));
        assert!(!is_binding("a:b"));
    }

    #[test]
    fn text_templates() {
        let b = Binding::new("Name: {game:name} ({system:name})", false);
        assert!(!b.is_single());
        assert_eq!(b.resolve_string(&Game, false), "Name: Sonic (megadrive)");
        let b = Binding::new("{game:genre}", false);
        assert!(b.is_single());
        assert_eq!(b.resolve_string(&Game, true), "Unknown");
        assert_eq!(b.resolve_string(&Game, false), "");
        let b = Binding::new("{game:favorite} {game:rating} {game:nope:x}", false);
        assert_eq!(b.text(&Game, false), "YES 0.800000 {game:nope:x}");
        // aliases
        let b = Binding::new("{binding:name}/{collection:name}", false);
        assert_eq!(b.source(), "{system:name}/{game:collection:name}");
        assert_eq!(b.text(&Game, false), "megadrive/favs");
        // without an item every binding disappears
        assert_eq!(
            Binding::new("x{game:name}y", false).resolve_string(&NoGame, false),
            "xy"
        );
    }

    #[test]
    fn expressions() {
        let b = Binding::new("{game:players} > 1 ? 'multi' : 'solo'", false);
        assert_eq!(b.resolve_string(&Game, false), "multi");
        let b = Binding::new("{game:rating} * 5", false);
        assert_eq!(b.resolve_float(&Game), 4.0);
        assert_eq!(b.resolve_string(&Game, false), "4");
        let b = Binding::new("{game:rating} > 0.5 ? red : 00FF00", true);
        assert_eq!(b.resolve_uint(&Game), 0xFF0000FF);
        let b = Binding::new("exists({game:image})", false);
        assert!(!b.resolve_bool(&Game));
        let b = Binding::new("!empty({game:name})", false);
        assert!(b.resolve_bool(&Game));
    }

    #[test]
    fn single_bindings_as_booleans() {
        assert!(Binding::new("{game:favorite}", false).resolve_bool(&Game));
        // Batocera quirk kept: a path binding alone is false
        assert!(!Binding::new("{game:image}", false).resolve_bool(&Game));
        assert!(!Binding::new("{game:players}", false).resolve_bool(&Game));
        assert!(!Binding::new("{game:favorite}", false).resolve_bool(&NoGame));
    }
}
