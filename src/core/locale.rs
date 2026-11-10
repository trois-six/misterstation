//! Batocera's `LocaleES` (feature T2): the UI translation catalogs.
//!
//! Every UI string goes through [`tr`] (Batocera's `_()`), [`tr_ctx`]
//! (`pgettext`) or [`ngettext`]. The catalogs are gettext `.po` files
//! keyed on ES's English strings (the owner's decision: English output is
//! exactly ES's text), stored as `:/locale/<language>/misterstation.po`
//! (`<language>` is the `Language` setting, `fr_FR`, or its short form,
//! `fr`), and parsed by the internal parser of Batocera's Windows build
//! (no libintl): msgid, msgctxt, msgid_plural, and each language's plural
//! rule (`Plural-Forms`), evaluated as the C expression gettext evaluates.
//!
//! Costs: in English nothing is loaded and each lookup is one atomic load
//! and a branch, returning its argument. Another language parses its
//! catalog once when selected (one file read, the strings kept in a single
//! buffer); a lookup is then one hash of the English string and returns a
//! `&str` into that buffer, without allocating. A catalog stays loaded for
//! the life of the process (the returned strings are `'static`); going
//! back to a language already loaded reuses it, so switching languages
//! costs at most one catalog per language visited.
//!
//! Message templates with values use `{}` (or `{0}`, `{1}`... so a
//! translation can reorder them) and [`fmt`]; Batocera's `%s`/`%d`
//! translations are converted when the catalogs are generated
//! (`scripts/gen-locale.py`).

use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Write as _};
use std::sync::Mutex;

use crate::core::resources::resource_manager;
use crate::core::utils::file_system_util;

/// The catalog file name inside `:/locale/<language>/`.
pub const CATALOG_FILE: &str = "misterstation.po";

/// Batocera's feature catalog: the translations of the option labels of
/// `es_features.cfg` (feature names, descriptions, choices, groups and
/// submenus, in the [`GAME_OPTIONS`] context), looked up by
/// [`tr_game_option`] and loaded the first time one is needed.
pub const FEATURES_CATALOG_FILE: &str = "es-features.po";

/// The context Batocera translates the feature labels in (`pgettext`).
pub const GAME_OPTIONS: &str = "game_options";

/// A loaded catalog: every string lives in one leaked buffer.
#[derive(Debug, Default)]
pub struct Catalog {
    language: String,
    /// msgid -> msgstr (`msgstr[0]` of a plural entry; Batocera: a
    /// translation with a context also answers its plain msgid when no
    /// entry without context does).
    singular: HashMap<&'static str, &'static str>,
    /// The msgids whose `singular` translation comes from an entry with a
    /// context (Batocera's merged catalogs rank them after the plain
    /// translations of every file, see [`tr_game_option`]).
    derived: HashSet<&'static str>,
    /// (msgctxt, msgid) -> msgstr.
    context: HashMap<(&'static str, &'static str), &'static str>,
    /// msgid -> its plural forms, `forms[start..start + count]`.
    plural: HashMap<&'static str, (u32, u32)>,
    forms: Vec<&'static str>,
    /// `Plural-Forms`' `plural=` expression; `None`: English's `n != 1`.
    rule: Option<PluralExpr>,
}

impl Catalog {
    /// The language this catalog was loaded for.
    pub fn language(&self) -> &str {
        &self.language
    }

    /// The number of translated messages.
    pub fn len(&self) -> usize {
        self.singular.len()
    }

    /// Whether the catalog translates nothing.
    pub fn is_empty(&self) -> bool {
        self.singular.is_empty()
    }

    fn get(&self, msgid: &str) -> Option<&'static str> {
        self.singular.get(msgid).copied()
    }

    /// The translation of `msgid` from an entry without context.
    fn get_plain(&self, msgid: &str) -> Option<&'static str> {
        if self.derived.contains(msgid) {
            return None;
        }
        self.get(msgid)
    }

    fn get_ctx(&self, ctx: &str, msgid: &str) -> Option<&'static str> {
        self.context
            .get(&(ctx, msgid))
            .copied()
            .or_else(|| self.get(msgid))
    }

    fn plural_index(&self, n: u64) -> usize {
        match &self.rule {
            Some(rule) => usize::try_from(rule.eval(n)).unwrap_or(0),
            None => usize::from(n != 1),
        }
    }

    fn get_plural(&self, msgid: &str, n: u64) -> Option<&'static str> {
        let &(start, count) = self.plural.get(msgid)?;
        let index = self.plural_index(n);
        if index >= count as usize {
            return None;
        }
        self.forms.get(start as usize + index).copied()
    }

    /// Parses the text of a `.po` file. Fuzzy and untranslated entries are
    /// skipped (`msgfmt` leaves them out of the `.mo` files Batocera's
    /// Linux builds load).
    pub fn parse(language: &str, text: &str) -> Catalog {
        let entries = parse_po(text);

        // one buffer for every string
        let total: usize = entries
            .iter()
            .map(|e| {
                e.ctx.as_ref().map_or(0, String::len)
                    + e.id.len()
                    + e.strs.iter().map(String::len).sum::<usize>()
            })
            .sum();
        let mut arena = String::with_capacity(total);
        type Span = (usize, usize);
        let mut push = |s: &str| -> Span {
            let start = arena.len();
            arena.push_str(s);
            (start, arena.len())
        };
        let spans: Vec<(Option<Span>, Span, Vec<Span>, bool)> = entries
            .iter()
            .map(|e| {
                (
                    e.ctx.as_deref().map(&mut push),
                    push(&e.id),
                    e.strs.iter().map(|s| push(s)).collect(),
                    e.plural,
                )
            })
            .collect();
        let arena: &'static str = Box::leak(arena.into_boxed_str());
        let at = |(a, b): Span| &arena[a..b];

        let mut catalog = Catalog {
            language: language.to_owned(),
            rule: plural_rule(text),
            ..Catalog::default()
        };
        for (ctx, id, strs, plural) in spans {
            let id = at(id);
            let Some(&first) = strs.first() else {
                continue;
            };
            let first = at(first);
            match ctx {
                Some(ctx) => {
                    catalog.context.insert((at(ctx), id), first);
                    if let std::collections::hash_map::Entry::Vacant(e) = catalog.singular.entry(id)
                    {
                        e.insert(first);
                        catalog.derived.insert(id);
                    }
                }
                None => {
                    catalog.singular.insert(id, first);
                    catalog.derived.remove(id);
                }
            }
            if plural && ctx.is_none() {
                let start = catalog.forms.len() as u32;
                catalog.forms.extend(strs.iter().map(|&s| at(s)));
                catalog.plural.insert(id, (start, strs.len() as u32));
            }
        }
        catalog
    }
}

/// One `.po` entry.
#[derive(Debug, Default)]
struct PoEntry {
    ctx: Option<String>,
    id: String,
    plural: bool,
    strs: Vec<String>,
}

/// The `.po` keyword a line continues.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Ctx,
    Id,
    IdPlural,
    Str(usize),
}

/// The entries of a `.po` file with a translation.
fn parse_po(text: &str) -> Vec<PoEntry> {
    let mut entries = Vec::new();
    let mut cur = PoEntry::default();
    let mut has_id = false;
    let mut fuzzy = false;
    let mut field = Field::None;

    let mut finish = |cur: &mut PoEntry, has_id: &mut bool, fuzzy: &mut bool| {
        let e = std::mem::take(cur);
        if *has_id && !*fuzzy && !e.id.is_empty() && e.strs.iter().all(|s| !s.is_empty()) {
            entries.push(e);
        }
        *has_id = false;
        *fuzzy = false;
    };

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(flags) = line.strip_prefix("#,") {
            if has_id {
                finish(&mut cur, &mut has_id, &mut fuzzy);
            }
            fuzzy |= flags.split(',').any(|f| f.trim() == "fuzzy");
            field = Field::None;
            continue;
        }
        if line.starts_with('#') {
            // obsolete (`#~`) and comment lines
            field = Field::None;
            continue;
        }
        if line.starts_with('"') {
            let s = unquote(line);
            match field {
                Field::None => {}
                Field::Ctx => cur.ctx.get_or_insert_with(String::new).push_str(&s),
                Field::Id => cur.id.push_str(&s),
                Field::IdPlural => {}
                Field::Str(i) => {
                    if let Some(t) = cur.strs.get_mut(i) {
                        t.push_str(&s);
                    }
                }
            }
            continue;
        }
        let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let value = unquote(rest.trim());
        match keyword {
            "msgctxt" => {
                if has_id {
                    finish(&mut cur, &mut has_id, &mut fuzzy);
                }
                cur.ctx = Some(value);
                field = Field::Ctx;
            }
            "msgid" => {
                if has_id {
                    finish(&mut cur, &mut has_id, &mut fuzzy);
                }
                cur.id = value;
                has_id = true;
                field = Field::Id;
            }
            "msgid_plural" => {
                cur.plural = true;
                field = Field::IdPlural;
            }
            _ if keyword.starts_with("msgstr") => {
                let index = keyword
                    .strip_prefix("msgstr[")
                    .and_then(|r| r.strip_suffix(']'))
                    .and_then(|i| i.parse::<usize>().ok())
                    .unwrap_or(0);
                if cur.strs.len() <= index {
                    cur.strs.resize(index + 1, String::new());
                }
                cur.strs[index] = value;
                field = Field::Str(index);
            }
            _ => field = Field::None,
        }
    }
    if has_id {
        finish(&mut cur, &mut has_id, &mut fuzzy);
    }
    entries
}

/// The text of a quoted `.po` string, with its escapes resolved.
fn unquote(s: &str) -> String {
    let s = s.strip_prefix('"').unwrap_or(s);
    let s = s.strip_suffix('"').unwrap_or(s);
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// The `plural=` expression of the header's `Plural-Forms`.
fn plural_rule(text: &str) -> Option<PluralExpr> {
    let entries = text.split("\n\n").next()?;
    let start = entries.find("Plural-Forms:")?;
    let header = &entries[start..];
    // the header is a quoted string that may continue on the next lines
    let mut value = String::new();
    for line in header.lines() {
        let line = line.trim().trim_start_matches('"').trim_end_matches('"');
        value.push_str(line.trim_end_matches("\\n"));
        if line.ends_with("\\n") {
            break;
        }
    }
    let expr = value.split("plural=").nth(1)?;
    let expr = expr.split(';').next()?.trim();
    PluralExpr::parse(expr)
}

/// A gettext plural expression (the C subset gettext accepts: `n`,
/// integers, `! * / % + - < <= > >= == != && || ?:` and parentheses).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluralExpr {
    N,
    Num(u64),
    Not(Box<PluralExpr>),
    Bin(BinOp, Box<PluralExpr>, Box<PluralExpr>),
    Cond(Box<PluralExpr>, Box<PluralExpr>, Box<PluralExpr>),
}

/// A binary operator of [`PluralExpr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

impl PluralExpr {
    /// Parses `expr`; `None` when it is not a valid expression.
    pub fn parse(expr: &str) -> Option<PluralExpr> {
        let tokens = tokenize(expr)?;
        let mut p = Parser { tokens, pos: 0 };
        let e = p.ternary()?;
        (p.pos == p.tokens.len()).then_some(e)
    }

    /// The value of the expression for `n` (a division by zero gives 0).
    pub fn eval(&self, n: u64) -> u64 {
        match self {
            PluralExpr::N => n,
            PluralExpr::Num(v) => *v,
            PluralExpr::Not(e) => u64::from(e.eval(n) == 0),
            PluralExpr::Cond(c, a, b) => {
                if c.eval(n) != 0 {
                    a.eval(n)
                } else {
                    b.eval(n)
                }
            }
            PluralExpr::Bin(op, a, b) => {
                let a = a.eval(n);
                // && and || short-circuit as in C
                match op {
                    BinOp::And => return u64::from(a != 0 && b.eval(n) != 0),
                    BinOp::Or => return u64::from(a != 0 || b.eval(n) != 0),
                    _ => {}
                }
                let b = b.eval(n);
                match op {
                    BinOp::Mul => a.wrapping_mul(b),
                    BinOp::Div => a.checked_div(b).unwrap_or(0),
                    BinOp::Rem => a.checked_rem(b).unwrap_or(0),
                    BinOp::Add => a.wrapping_add(b),
                    BinOp::Sub => a.wrapping_sub(b),
                    BinOp::Lt => u64::from(a < b),
                    BinOp::Le => u64::from(a <= b),
                    BinOp::Gt => u64::from(a > b),
                    BinOp::Ge => u64::from(a >= b),
                    BinOp::Eq => u64::from(a == b),
                    BinOp::Ne => u64::from(a != b),
                    BinOp::And | BinOp::Or => unreachable!(),
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    N,
    Num(u64),
    Op(&'static str),
}

fn tokenize(s: &str) -> Option<Vec<Token>> {
    const OPS: [&str; 19] = [
        "&&", "||", "==", "!=", "<=", ">=", "<", ">", "!", "*", "/", "%", "+", "-", "?", ":", "(",
        ")", ";",
    ];
    let mut tokens = Vec::new();
    let mut rest = s;
    'outer: while !rest.is_empty() {
        let c = rest.chars().next()?;
        if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if c == 'n' {
            tokens.push(Token::N);
            rest = &rest[1..];
            continue;
        }
        if c.is_ascii_digit() {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            tokens.push(Token::Num(rest[..end].parse().ok()?));
            rest = &rest[end..];
            continue;
        }
        for op in OPS {
            if let Some(r) = rest.strip_prefix(op) {
                if op == ";" {
                    break 'outer;
                }
                tokens.push(Token::Op(op));
                rest = r;
                continue 'outer;
            }
        }
        return None;
    }
    Some(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek_op(&self) -> Option<&'static str> {
        match self.tokens.get(self.pos) {
            Some(Token::Op(op)) => Some(op),
            _ => None,
        }
    }

    fn eat(&mut self, op: &str) -> bool {
        if self.peek_op() == Some(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn ternary(&mut self) -> Option<PluralExpr> {
        let cond = self.binary(0)?;
        if self.eat("?") {
            let a = self.ternary()?;
            if !self.eat(":") {
                return None;
            }
            let b = self.ternary()?;
            return Some(PluralExpr::Cond(Box::new(cond), Box::new(a), Box::new(b)));
        }
        Some(cond)
    }

    /// Precedence climbing over C's binary operator levels.
    fn binary(&mut self, level: usize) -> Option<PluralExpr> {
        const LEVELS: [&[(&str, BinOp)]; 6] = [
            &[("||", BinOp::Or)],
            &[("&&", BinOp::And)],
            &[("==", BinOp::Eq), ("!=", BinOp::Ne)],
            &[
                ("<=", BinOp::Le),
                (">=", BinOp::Ge),
                ("<", BinOp::Lt),
                (">", BinOp::Gt),
            ],
            &[("+", BinOp::Add), ("-", BinOp::Sub)],
            &[("*", BinOp::Mul), ("/", BinOp::Div), ("%", BinOp::Rem)],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.binary(level + 1)?;
        'more: loop {
            for &(sym, op) in LEVELS[level] {
                if self.eat(sym) {
                    let rhs = self.binary(level + 1)?;
                    lhs = PluralExpr::Bin(op, Box::new(lhs), Box::new(rhs));
                    continue 'more;
                }
            }
            return Some(lhs);
        }
    }

    fn unary(&mut self) -> Option<PluralExpr> {
        if self.eat("!") {
            return Some(PluralExpr::Not(Box::new(self.unary()?)));
        }
        if self.eat("(") {
            let e = self.ternary()?;
            return self.eat(")").then_some(e);
        }
        let token = self.tokens.get(self.pos)?.clone();
        self.pos += 1;
        match token {
            Token::N => Some(PluralExpr::N),
            Token::Num(v) => Some(PluralExpr::Num(v)),
            Token::Op(_) => None,
        }
    }
}

// The current catalog: process-wide (worker threads translate too), except
// in tests, where each test thread has its own so the tests running in
// parallel keep ES's English.
#[cfg(not(test))]
mod current {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::Catalog;

    /// The catalogs made current so far (each leaked once per language:
    /// 36 shipped), in order; `CURRENT` is 1 + the index of the current
    /// one, 0 for none. A lookup is two atomic loads, no lock.
    static SLOTS: [OnceLock<&'static Catalog>; 64] = [const { OnceLock::new() }; 64];
    static CURRENT: AtomicUsize = AtomicUsize::new(0);
    static RTL: AtomicBool = AtomicBool::new(false);

    // not inlined: `tr` is called from thousands of places, each would
    // carry the two loads and the bounds check (about 60 KB on armv7)
    #[inline(never)]
    pub fn get() -> Option<&'static Catalog> {
        match CURRENT.load(Ordering::Acquire) {
            0 => None,
            i => SLOTS.get(i - 1).and_then(|s| s.get().copied()),
        }
    }

    /// The slot of `catalog`, registering it in the first free one.
    fn slot(catalog: &'static Catalog) -> Option<usize> {
        SLOTS.iter().position(|s| {
            let held = s.get_or_init(|| catalog);
            std::ptr::eq(*held, catalog)
        })
    }

    pub fn set(catalog: Option<&'static Catalog>, rtl: bool) {
        let current = match catalog.map(slot) {
            None => 0,
            Some(Some(i)) => i + 1,
            Some(None) => {
                // more catalogs than slots: keep the current one
                log::error!("Too many translation catalogs, the language is not changed");
                return;
            }
        };
        CURRENT.store(current, Ordering::Release);
        RTL.store(rtl, Ordering::Release);
    }

    #[inline]
    pub fn rtl() -> bool {
        RTL.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod current {
    use std::cell::Cell;

    use super::Catalog;

    thread_local! {
        static CATALOG: Cell<Option<&'static Catalog>> = const { Cell::new(None) };
        static RTL: Cell<bool> = const { Cell::new(false) };
    }

    pub fn get() -> Option<&'static Catalog> {
        CATALOG.with(Cell::get)
    }

    pub fn set(catalog: Option<&'static Catalog>, rtl: bool) {
        CATALOG.with(|c| c.set(catalog));
        RTL.with(|r| r.set(rtl));
    }

    pub fn rtl() -> bool {
        RTL.with(Cell::get)
    }
}

/// The catalogs loaded so far, by language (`None`: no catalog found).
static LOADED: Mutex<Vec<(String, Option<&'static Catalog>)>> = Mutex::new(Vec::new());

/// Whether `language` is English as ES writes it (no catalog needed).
fn is_english(language: &str) -> bool {
    language.is_empty() || language == "en" || language == "en_US"
}

/// Whether `language` is written right to left (Batocera's `isRTL`:
/// Arabic and Hebrew).
pub fn is_rtl_language(language: &str) -> bool {
    language.starts_with("ar") || language.starts_with("he")
}

/// The path of the catalog of `language`: `:/locale/<language>/`, then
/// `:/locale/<short language>/` (Batocera's lookup order).
fn catalog_path(language: &str) -> Option<String> {
    let mut names = vec![language];
    if let Some((short, _)) = language.split_once('_') {
        names.push(short);
    }
    names.into_iter().find_map(|name| {
        let path = resource_manager::get_resource_path(&format!(":/locale/{name}/{CATALOG_FILE}"));
        file_system_util::exists(&path).then_some(path)
    })
}

/// Selects the UI language (the `Language` setting, `fr_FR`): loads its
/// catalog the first time, nothing for English. Returns whether a catalog
/// is in use.
pub fn set_language(language: &str) -> bool {
    let rtl = is_rtl_language(language);
    if is_english(language) {
        current::set(None, false);
        return false;
    }
    let mut loaded = LOADED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let catalog = match loaded.iter().find(|(l, _)| l == language) {
        Some(&(_, catalog)) => catalog,
        None => {
            let catalog = catalog_path(language).and_then(|path| {
                let text = std::fs::read_to_string(&path).ok()?;
                let catalog = Catalog::parse(language, &text);
                log::info!(
                    "Loaded {} translations for {language} from {path}",
                    catalog.len()
                );
                Some(&*Box::leak(Box::new(catalog)))
            });
            if catalog.is_none() {
                log::warn!("No translation catalog for language {language}");
            }
            loaded.push((language.to_owned(), catalog));
            catalog
        }
    };
    current::set(catalog, rtl);
    catalog.is_some()
}

/// The feature catalogs loaded so far, by language (`None`: none found).
static FEATURES: Mutex<Vec<(String, Option<&'static Catalog>)>> = Mutex::new(Vec::new());

/// The path of the feature catalog of `language`, in Batocera's lookup
/// order (`LocaleES::checkLocalisationLoaded`): `:/locale/<language>/`,
/// its `LC_MESSAGES/`, `:/locale/lang/<language>/` and its `LC_MESSAGES/`,
/// the same four with the short language (`fr_FR` -> `fr`), then
/// `:/es_features.locale/<language>/` and `<short language>/`.
fn features_catalog_path(language: &str) -> Option<String> {
    let file = FEATURES_CATALOG_FILE;
    let mut candidates = Vec::with_capacity(10);
    let mut names = vec![language];
    if let Some((short, _)) = language.split_once('_') {
        names.push(short);
    }
    for name in &names {
        candidates.push(format!(":/locale/{name}/{file}"));
        candidates.push(format!(":/locale/{name}/LC_MESSAGES/{file}"));
        candidates.push(format!(":/locale/lang/{name}/{file}"));
        candidates.push(format!(":/locale/lang/{name}/LC_MESSAGES/{file}"));
    }
    for name in &names {
        candidates.push(format!(":/es_features.locale/{name}/{file}"));
    }
    candidates.into_iter().find_map(|candidate| {
        let path = resource_manager::get_resource_path(&candidate);
        file_system_util::exists(&path).then_some(path)
    })
}

/// The feature catalog of `language`, read and parsed the first time it is
/// asked for (an options menu shows a feature label), then kept.
fn features_catalog(language: &str) -> Option<&'static Catalog> {
    let mut loaded = FEATURES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&(_, catalog)) = loaded.iter().find(|(l, _)| l == language) {
        return catalog;
    }
    let catalog = features_catalog_path(language).and_then(|path| {
        let text = std::fs::read_to_string(&path).ok()?;
        let catalog = Catalog::parse(language, &text);
        log::info!(
            "Loaded {} feature translations for {language} from {path}",
            catalog.len()
        );
        Some(&*Box::leak(Box::new(catalog)))
    });
    loaded.push((language.to_owned(), catalog));
    catalog
}

/// `pgettext("game_options", msgid)` (Batocera's translation of the labels
/// of `es_features.cfg`: feature names, descriptions, choices, groups and
/// submenus), with Batocera's feature catalog ([`FEATURES_CATALOG_FILE`])
/// next to the UI catalog.
///
/// Batocera loads both files into one table, the feature catalog first,
/// so the UI catalog wins on the same key; a translation with a context
/// also answers its plain msgid when nothing without context does. The
/// lookup order is therefore: the UI catalog in the `game_options`
/// context, the feature catalog in that context, the UI catalog without
/// context, the feature catalog without context (or with any context),
/// then the UI catalog's other contexts.
///
/// Free when unused: nothing happens in English; otherwise the feature
/// catalog is only looked for (Batocera's paths, one `stat` each) and
/// parsed when the first non-empty label is translated, once per language.
/// Deliberate difference: plain UI strings ([`tr`]) don't fall back to the
/// feature catalog (Batocera's merged table lets them), so that it is not
/// loaded before an options menu is opened.
pub fn tr_game_option(msgid: &str) -> &str {
    let Some(main) = current::get() else {
        return msgid;
    };
    if msgid.is_empty() {
        return msgid;
    }
    if let Some(s) = main.context.get(&(GAME_OPTIONS, msgid)) {
        return s;
    }
    let features = features_catalog(main.language());
    if let Some(s) = features.and_then(|f| f.context.get(&(GAME_OPTIONS, msgid))) {
        return s;
    }
    if let Some(s) = main.get_plain(msgid) {
        return s;
    }
    if let Some(s) = features.and_then(|f| f.get(msgid)) {
        return s;
    }
    main.get(msgid).unwrap_or(msgid)
}

/// Uses `catalog` as the current catalog (tests and tools).
#[cfg(test)]
pub fn set_catalog(catalog: Option<&'static Catalog>) {
    let rtl = catalog.is_some_and(|c| is_rtl_language(c.language()));
    current::set(catalog, rtl);
}

/// The language of the current catalog, `None` in English.
pub fn current_language() -> Option<&'static str> {
    current::get().map(Catalog::language)
}

/// Whether the UI is laid out right to left (an Arabic or Hebrew catalog
/// is in use). Always `false` in English or any left-to-right language.
#[inline]
pub fn is_rtl() -> bool {
    current::rtl()
}

/// gettext's `N_()`: marks a message stored in a table (translated later
/// with [`tr`] where it is shown), so `scripts/gen-locale.py` finds it.
pub const fn n_(msgid: &str) -> &str {
    msgid
}

/// `_()`: the translation of `msgid`, `msgid` itself when it has none.
#[inline]
pub fn tr(msgid: &str) -> &str {
    match current::get() {
        None => msgid,
        Some(catalog) => catalog.get(msgid).unwrap_or(msgid),
    }
}

/// `pgettext`: the translation of `msgid` in `context`, else its
/// translation without context, else `msgid`.
#[inline]
pub fn tr_ctx<'a>(context: &str, msgid: &'a str) -> &'a str {
    match current::get() {
        None => msgid,
        Some(catalog) => catalog.get_ctx(context, msgid).unwrap_or(msgid),
    }
}

/// `ngettext`: the form of `singular`/`plural` for `n` in the current
/// language (English's rule, `n != 1`, without a catalog).
#[inline]
pub fn ngettext<'a>(singular: &'a str, plural: &'a str, n: u64) -> &'a str {
    let english = if n != 1 { plural } else { singular };
    match current::get() {
        None => english,
        Some(catalog) => catalog.get_plural(singular, n).unwrap_or(english),
    }
}

/// [`ngettext`] for ES's messages that are plural only above one ("0
/// GAME"): ES's rule in English, the language's rule otherwise.
#[inline]
pub fn ngettext_above_one<'a>(singular: &'a str, plural: &'a str, n: u64) -> &'a str {
    match current::get() {
        None => {
            if n > 1 {
                plural
            } else {
                singular
            }
        }
        Some(_) => ngettext(singular, plural, n),
    }
}

/// Fills a message template: each `{}` takes the next argument, `{N}` the
/// N-th one (translations may reorder them); `{{` and `}}` are braces.
/// A missing argument leaves the placeholder as is.
pub fn fmt(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16 * args.len());
    let mut next = 0;
    let mut rest = template;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push_str(&tail[..1]);
            rest = &tail[2..];
            continue;
        }
        if let Some(end) = tail.strip_prefix('{').and_then(|t| t.find('}')) {
            let inner = &tail[1..=end];
            let index = if inner.is_empty() {
                next += 1;
                Some(next - 1)
            } else {
                inner.parse::<usize>().ok()
            };
            if let Some(arg) = index.and_then(|i| args.get(i)) {
                let _ = write!(out, "{arg}");
                rest = &tail[end + 2..];
                continue;
            }
        }
        out.push_str(&tail[..1]);
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// The date format of the current language (Batocera reads the system
/// locale's `D_FMT`; the port keeps the C library's format of each
/// language), ES's `%m/%d/%Y` in English.
pub fn date_format() -> &'static str {
    current_language().map_or("%m/%d/%Y", date_format_for)
}

/// The glibc `D_FMT` of `language`'s main locale.
pub fn date_format_for(language: &str) -> &'static str {
    let short = language.split('_').next().unwrap_or(language);
    match (short, language) {
        (_, "en_US") | ("en", "en") => "%m/%d/%Y",
        (_, "en_GB") => "%d/%m/%Y",
        ("de" | "fi" | "nb" | "nn" | "ro" | "ru" | "tr" | "uk" | "cs" | "pl" | "cy", _) => {
            "%d.%m.%Y"
        }
        ("sk", _) => "%d.%m.%Y",
        ("hu", _) => "%Y-%m-%d",
        ("sv" | "eu", _) => "%Y-%m-%d",
        ("nl", _) => "%d-%m-%Y",
        ("ja" | "zh", _) => "%Y年%m月%d日",
        ("ko", _) => "%Y년 %m월 %d일",
        ("ar" | "he" | "el" | "ca" | "es" | "fr" | "gl" | "id" | "it" | "oc" | "pt" | "vi", _) => {
            "%d/%m/%Y"
        }
        _ => "%m/%d/%Y",
    }
}

#[cfg(test)]
mod tests;
