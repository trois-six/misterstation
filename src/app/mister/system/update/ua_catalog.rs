//! Update_All's catalog read from its own sources (UPDATE THE LIST, LOAD
//! THE LIST FROM A FILE, and the built-in list made the same way): the
//! optional databases OPTIONAL DATABASES offers, without a MiSTerStation
//! release (see `docs/porting/mister-system-update.md`, "Optional
//! databases").
//!
//! Update_All (`theypsilon/Update_All_MiSTer`, GPL-3.0) is not run and none
//! of its code is copied: its two files are read as data, with
//! [`python`]'s strict reader, and only these forms are accepted (any
//! other where they are read fails, and the list in use is kept):
//!
//! * `databases.py`: the string constants (`DB_ID_X = '...'`), the
//!   attributes of `AllDBs.__init__`, each exactly
//!   `self.NAME = Database(db_id=<string or constant>, db_url='...',
//!   title='...')`, `changed_db_ids()` and `removed_db_ids()` (one
//!   `return {...}` of strings, constants and `ALL_DB_IDS['NAME']`), the
//!   `_old_ini_variables_to_db_ids` dict and the two pack prefixes
//!   (`MANUALS_DB_ID_PREFIX`, `ARTWORK_DB_ID_PREFIX`).
//! * `settings_screen_model.py`: the menus of its settings screen (the
//!   `items` of the dict `settings_screen_model()` builds, and
//!   `_main_menu()`), walked from the main menu: an entry whose
//!   description starts with `{<variable>:enabled}` is a database, its
//!   variable the database's id or its old INI variable; a main menu
//!   entry leading to a menu is a group (Update_All's section), its title
//!   the group's; a database entry of the main menu itself joins the group
//!   that follows it (JTCORES, above Other Cores).
//!
//! A database is offered when Update_All enables it with its section
//! alone: one `Database` of its id (not one picked among several URLs,
//! like the names or the main distribution), not a pack (the manuals and
//! artwork prefixes: a selection of their own), no MiSTer.ini edit when
//! enabled (`mister_ini_add` in its `ok`/`toggle` actions or in a function
//! they call, at any depth: the frontends and the ports) unless it is a
//! reviewed one (`catalog::INI_EDITS`: the RetroAchievements cores'
//! `[RA_*] main=MiSTer_RA`) that Update_All still writes literally and
//! exactly (the targets of its `mister_ini_add` effects), and a
//! description that depends on no other setting than a trailing
//! `({variant})` (JTCORES' beta cores, the Coin-Op releases: their
//! default writes no filter; Ranny Snice's screen shape does).
//!
//! What a database needs is the confirmation Update_All shows before
//! enabling it: a `"ui": "confirm"` in its actions, or the text a function
//! called with its variable puts in its confirmation (the argument it
//! passes as `"text"`, or its literal text).

pub mod python;

use std::collections::{HashMap, HashSet};
use std::fmt;

use self::python::{Expr, Module, PyError, Token};
use super::catalog::{self, CatalogDb, Former};

/// Update_All's file of the database list.
pub const DATABASES_PY: &str = "databases.py";
/// Update_All's file of the settings screen.
pub const MODEL_PY: &str = "settings_screen_model.py";

/// The fewest databases a catalog offers: fewer means the files changed
/// in a way this reader no longer understands.
pub const MIN_OFFERED: usize = 10;

/// Why the files could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// [`DATABASES_PY`] or [`MODEL_PY`].
    pub file: &'static str,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

impl std::error::Error for ParseError {}

fn fail<T>(file: &'static str, message: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError {
        file,
        message: message.into(),
    })
}

fn py<T>(file: &'static str, r: Result<T, PyError>) -> Result<T, ParseError> {
    r.map_err(|e| ParseError {
        file,
        message: e.to_string(),
    })
}

/// What the two files give.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UaCatalog {
    /// The databases offered, in the settings screen's order.
    pub dbs: Vec<CatalogDb>,
    /// Update_All's other databases (ids as written): not offered, never
    /// listed as the user's own.
    pub managed: Vec<String>,
    /// The ids of the packs start so.
    pub managed_prefixes: Vec<String>,
    /// The ids Update_All renames or removes (`changed_db_ids`,
    /// `removed_db_ids`) or names without a database any more.
    pub former: Vec<Former>,
}

/// One `Database(...)` of `AllDBs`.
#[derive(Debug, Clone)]
struct Db {
    field: String,
    id: String,
    url: String,
    title: String,
}

/// What `databases.py` gives.
#[derive(Debug, Default)]
struct Databases {
    consts: HashMap<String, String>,
    /// In the order of the file.
    consts_order: Vec<String>,
    all: Vec<Db>,
    changed: Vec<(String, String)>,
    removed: Vec<String>,
    /// `(db_id, variable)`.
    old_vars: Vec<(String, String)>,
}

impl Databases {
    /// A key of the file: a string, a constant or `ALL_DB_IDS['FIELD']`.
    fn resolve(&self, e: &Expr) -> Result<String, ParseError> {
        match e {
            Expr::Str(s) => Ok(s.clone()),
            Expr::Name(n) => match self.consts.get(n) {
                Some(v) => Ok(v.clone()),
                None => fail(DATABASES_PY, format!("unknown constant {n}")),
            },
            Expr::Subscript(base, field) if **base == Expr::Name("ALL_DB_IDS".into()) => {
                let Expr::Str(field) = &**field else {
                    return fail(DATABASES_PY, "ALL_DB_IDS[...] without a string");
                };
                match self.all.iter().find(|d| d.field == *field) {
                    Some(d) => Ok(d.id.clone()),
                    None => fail(DATABASES_PY, format!("unknown database {field}")),
                }
            }
            other => fail(DATABASES_PY, format!("unexpected {other:?}")),
        }
    }
}

/// The index of the first `=` of a statement (at its bracket level).
fn assignment(toks: &[Token]) -> Option<usize> {
    toks.iter().position(|t| t.depth == 0 && t.is_op("="))
}

/// The name a top-level statement assigns: `NAME = ...` or
/// `NAME: annotation = ...`.
fn assigned_name(toks: &[Token]) -> Option<(&str, usize)> {
    let eq = assignment(toks)?;
    let name = toks.first()?.name()?;
    (eq == 1 || toks.get(1).is_some_and(|t| t.is_op(":"))).then_some((name, eq))
}

fn read_databases(src: &str) -> Result<Databases, ParseError> {
    const F: &str = DATABASES_PY;
    let m = py(F, Module::parse(src))?;
    let mut d = Databases::default();
    let mut all_dbs = None;
    let mut old_vars = None;
    for i in m.top_level().collect::<Vec<_>>() {
        let toks = m.stmt_toks(i);
        if toks.len() == 3 && toks[0].is_name("class") && toks[1].is_name("AllDBs") {
            all_dbs = Some(i);
            continue;
        }
        let Some((name, eq)) = assigned_name(toks) else {
            continue;
        };
        if name == "_old_ini_variables_to_db_ids" {
            old_vars = Some(py(F, python::parse_expr(&toks[eq + 1..]))?);
        } else if name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && let [t] = &toks[eq + 1..]
            && let Some(s) = t.str()
        {
            d.consts.insert(name.to_owned(), s.to_owned());
            d.consts_order.push(name.to_owned());
        }
    }
    let Some(class) = all_dbs else {
        return fail(F, "class AllDBs not found");
    };
    read_all_dbs(&m, class, &mut d)?;
    read_ids(&m, &mut d, old_vars)?;
    Ok(d)
}

/// The attributes of `AllDBs.__init__` (`class`: its statement).
fn read_all_dbs(m: &Module, class: usize, d: &mut Databases) -> Result<(), ParseError> {
    const F: &str = DATABASES_PY;
    let body = py(F, m.body(class))?;
    let init = body.stmts.clone().find(|&j| {
        let t = m.stmt_toks(j);
        t.len() >= 2 && t[0].is_name("def") && t[1].is_name("__init__")
    });
    let Some(init) = init else {
        return fail(F, "AllDBs.__init__ not found");
    };
    let init_body = py(F, m.body(init))?;
    if !init_body.inline.is_empty() {
        return fail(F, "AllDBs.__init__ is not a block");
    }
    for j in init_body.stmts {
        let toks = m.stmt_toks(j);
        let line = m.stmts[j].line;
        let field = match toks {
            [s, dot, f, eq, ..] if s.is_name("self") && dot.is_op(".") && eq.is_op("=") => {
                f.name().map(str::to_owned)
            }
            _ => None,
        };
        let Some(field) = field else {
            return fail(F, format!("line {line}: not a database attribute"));
        };
        let e = py(F, python::parse_expr(&toks[4..]))?;
        let Expr::Call(func, args) = &e else {
            return fail(F, format!("line {line}: not a Database(...)"));
        };
        let kw: Vec<Option<&str>> = args.iter().map(|(n, _)| n.as_deref()).collect();
        if **func != Expr::Name("Database".into())
            || kw != [Some("db_id"), Some("db_url"), Some("title")]
        {
            return fail(
                F,
                format!("line {line}: not Database(db_id=..., db_url=..., title=...)"),
            );
        }
        let id = d.resolve(&args[0].1)?;
        let (Some(url), Some(title)) = (args[1].1.as_str(), args[2].1.as_str()) else {
            return fail(F, format!("line {line}: db_url and title must be strings"));
        };
        d.all.push(Db {
            field,
            id,
            url: url.to_owned(),
            title: title.to_owned(),
        });
    }
    if d.all.len() < 2 * MIN_OFFERED {
        return fail(F, format!("only {} databases in AllDBs", d.all.len()));
    }
    Ok(())
}

/// The dict the function `name` returns, as its items.
fn returned_dict(m: &Module, name: &str) -> Result<Vec<(Expr, Expr)>, ParseError> {
    const F: &str = DATABASES_PY;
    let Some(def) = m.find_def(name) else {
        return fail(F, format!("{name}() not found"));
    };
    match py(F, m.returned(def))? {
        Some(Expr::Dict(items)) => items
            .into_iter()
            .map(|(k, v)| match k {
                Some(k) => Ok((k, v)),
                None => fail(F, format!("{name}(): an unpacking")),
            })
            .collect(),
        _ => fail(F, format!("{name}() is not one return of a dict")),
    }
}

/// The renamed and removed ids, the old INI variables, the pack prefixes.
fn read_ids(m: &Module, d: &mut Databases, old_vars: Option<Expr>) -> Result<(), ParseError> {
    const F: &str = DATABASES_PY;
    for (k, v) in returned_dict(m, "changed_db_ids")? {
        let pair = (d.resolve(&k)?, d.resolve(&v)?);
        d.changed.push(pair);
    }
    for (k, v) in returned_dict(m, "removed_db_ids")? {
        let (Expr::Str(id), Expr::Str(_url)) = (&k, &v) else {
            return fail(F, "removed_db_ids(): not strings");
        };
        d.removed.push(id.clone());
    }
    let Some(Expr::Dict(items)) = old_vars else {
        return fail(F, "_old_ini_variables_to_db_ids not found");
    };
    for (k, v) in items {
        let (Some(k), Expr::Str(var)) = (k, &v) else {
            return fail(F, "_old_ini_variables_to_db_ids: not a variable name");
        };
        let id = d.resolve(&k)?;
        d.old_vars.push((id, var.clone()));
    }
    for c in ["MANUALS_DB_ID_PREFIX", "ARTWORK_DB_ID_PREFIX"] {
        if d.consts.get(c).is_none_or(String::is_empty) {
            return fail(F, format!("{c} not found"));
        }
    }
    Ok(())
}

/// A database entry of the settings screen.
struct Found<'a> {
    var: String,
    title: String,
    description: String,
    group: String,
    entry: &'a Expr,
}

/// `{var:enabled} rest` → `(var, rest)`.
fn enabled_var(description: &str) -> Option<(&str, &str)> {
    let rest = description.strip_prefix('{')?;
    let (field, rest) = rest.split_once('}')?;
    let var = field.strip_suffix(":enabled")?;
    (!var.is_empty()).then(|| (var, rest.trim()))
}

/// The menus an entry leads to (`"type": "navigate"` in its actions).
fn targets(entry: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(actions) = entry.get("actions") {
        actions.visit(&mut |e: &Expr| {
            if e.get("type").and_then(Expr::as_str) == Some("navigate")
                && let Some(t) = e.get("target").and_then(Expr::as_str)
                && t != "back"
            {
                out.push(t.to_owned());
            }
        });
    }
    out
}

fn entry_title(entry: &Expr) -> String {
    let t = entry.get("title").and_then(Expr::as_str).unwrap_or("");
    t.strip_prefix("# ").unwrap_or(t).trim().to_owned()
}

/// The database of `entry`, if it is one.
fn as_found<'a>(entry: &'a Expr, group: &str) -> Option<Found<'a>> {
    let d = entry.get("description")?.as_str()?;
    let (var, rest) = enabled_var(d)?;
    Some(Found {
        var: var.to_owned(),
        title: entry_title(entry),
        description: rest.to_owned(),
        group: group.to_owned(),
        entry,
    })
}

fn walk<'a>(
    entries: &'a [Expr],
    group: &str,
    menus: &HashMap<&str, &'a Expr>,
    visited: &mut HashSet<String>,
    out: &mut Vec<Found<'a>>,
) {
    for entry in entries {
        if let Some(f) = as_found(entry, group) {
            out.push(f);
        }
        for t in targets(entry) {
            if let Some(menu) = menus.get(t.as_str())
                && visited.insert(t)
                && let Some(Expr::List(sub)) = menu.get("entries")
            {
                walk(sub, group, menus, visited, out);
            }
        }
    }
}

/// The functions of the settings screen whose code edits `MiSTer.ini`
/// (`mister_ini_add`, or a call to one that does).
fn ini_editors(m: &Module) -> HashSet<String> {
    let defs: Vec<(String, &[Token])> = m
        .top_level()
        .filter_map(|i| {
            let t = m.stmt_toks(i);
            (t.len() > 1 && t[0].is_name("def"))
                .then(|| t[1].name().map(|n| (n.to_owned(), m.def_toks(i))))
                .flatten()
        })
        .collect();
    let calls = |toks: &[Token]| -> Vec<String> {
        toks.windows(2)
            .filter(|w| w[1].is_op("("))
            .filter_map(|w| w[0].name().map(str::to_owned))
            .collect()
    };
    let mut editors: HashSet<String> = defs
        .iter()
        .filter(|(_, t)| t.iter().any(|t| t.str() == Some("mister_ini_add")))
        .map(|(n, _)| n.clone())
        .collect();
    loop {
        let more: Vec<String> = defs
            .iter()
            .filter(|(n, t)| !editors.contains(n) && calls(t).iter().any(|c| editors.contains(c)))
            .map(|(n, _)| n.clone())
            .collect();
        if more.is_empty() {
            return editors;
        }
        editors.extend(more);
    }
}

/// The strings of a list display, `None` when it is not one.
fn str_list(e: &Expr) -> Option<Vec<String>> {
    let Expr::List(items) = e else {
        return None;
    };
    items
        .iter()
        .map(|i| i.as_str().map(str::to_owned))
        .collect()
}

/// The text of a `"ui": "confirm"` dict.
fn confirm_text(e: &Expr) -> Option<Vec<String>> {
    (e.get("ui").and_then(Expr::as_str) == Some("confirm"))
        .then(|| e.get("text").and_then(str_list))
        .flatten()
}

/// The confirmation text a call of the settings screen's function
/// `func` with `args` shows.
fn helper_text(m: &Module, func: &str, args: &[(Option<String>, Expr)]) -> Option<Vec<String>> {
    let def = m.find_def(func)?;
    let params = m.def_params(def);
    let toks = m.def_toks(def);
    // `"text": <parameter>`: that argument
    let param = toks.windows(3).find_map(|w| {
        (w[0].str() == Some("text") && w[1].is_op(":"))
            .then(|| w[2].name())
            .flatten()
            .and_then(|n| params.iter().position(|p| p == n))
    });
    if let Some(k) = param {
        let positional: Vec<&Expr> = args
            .iter()
            .filter(|(n, _)| n.is_none())
            .map(|(_, a)| a)
            .collect();
        let named = args
            .iter()
            .find(|(n, _)| n.as_deref() == Some(params[k].as_str()))
            .map(|(_, a)| a);
        return positional.get(k).copied().or(named).and_then(str_list);
    }
    m.returned(def).ok()??.find_map(&mut confirm_text)
}

/// What enabling `var` asks first (see the module documentation).
fn requires(m: &Module, entry: &Expr, var: &str) -> Vec<String> {
    let actions = entry.get("actions");
    for key in ["ok", "toggle"] {
        let Some(a) = actions.and_then(|a| a.get(key)) else {
            continue;
        };
        let found = a.find_map(&mut |e: &Expr| {
            if let Some(t) = confirm_text(e) {
                return Some(t);
            }
            if let Expr::Call(f, args) = e
                && let Expr::Name(func) = &**f
                && args.iter().any(|(_, a)| a.as_str() == Some(var))
            {
                return helper_text(m, func, args);
            }
            None
        });
        if let Some(t) = found {
            return t;
        }
    }
    Vec::new()
}

/// Whether enabling the entry edits `MiSTer.ini`.
fn edits_mister_ini(entry: &Expr, editors: &HashSet<String>) -> bool {
    let actions = entry.get("actions");
    ["ok", "toggle"].iter().any(|key| {
        actions
            .and_then(|a| a.get(key))
            .and_then(|a| {
                a.find_map(&mut |e: &Expr| match e {
                    Expr::Str(s) if s == "mister_ini_add" => Some(()),
                    Expr::Call(f, _) => match &**f {
                        Expr::Name(n) if editors.contains(n) => Some(()),
                        _ => None,
                    },
                    _ => None,
                })
            })
            .is_some()
    })
}

/// The `MiSTer.ini` lines enabling the entry writes: the literal
/// `"target": {section: {key: value}}` of each `mister_ini_add` effect in
/// its `ok`/`toggle` actions or in the functions they call (any depth).
/// `None` when one is not literal, or when an editing function's code
/// cannot be read (`return <expression>` alone).
fn ini_edits(
    m: &Module,
    entry: &Expr,
    editors: &HashSet<String>,
) -> Option<Vec<(String, String, String)>> {
    let mut out = Vec::new();
    let mut pending: Vec<Expr> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let actions = entry.get("actions");
    for key in ["ok", "toggle"] {
        if let Some(a) = actions.and_then(|a| a.get(key)) {
            pending.push(a.clone());
        }
    }
    while let Some(e) = pending.pop() {
        let mut ok = true;
        let mut calls: Vec<String> = Vec::new();
        e.visit(&mut |x| {
            if x.get("type").and_then(Expr::as_str) == Some("mister_ini_add") {
                match literal_target(x.get("target")) {
                    Some(t) => out.extend(t),
                    None => ok = false,
                }
            }
            if let Expr::Call(f, _) = x
                && let Expr::Name(n) = &**f
                && editors.contains(n)
            {
                calls.push(n.clone());
            }
        });
        if !ok {
            return None;
        }
        for name in calls {
            if !visited.insert(name.clone()) {
                continue;
            }
            let body = m
                .find_def(&name)
                .and_then(|d| m.returned(d).ok().flatten())?;
            pending.push(body);
        }
    }
    Some(out)
}

/// The lines of a literal `{section: {key: value}}`.
fn literal_target(target: Option<&Expr>) -> Option<Vec<(String, String, String)>> {
    let Expr::Dict(sections) = target? else {
        return None;
    };
    let mut out = Vec::new();
    for (section, keys) in sections {
        let section = section.as_ref()?.as_str()?;
        let Expr::Dict(keys) = keys else {
            return None;
        };
        for (k, v) in keys {
            out.push((
                section.to_owned(),
                k.as_ref()?.as_str()?.to_owned(),
                v.as_str()?.to_owned(),
            ));
        }
    }
    Some(out)
}

/// Update_All's lines as one text: a `" "` line is a paragraph break, a
/// line that neither ends a sentence nor is followed by one that starts
/// with a capital or a digit continues on the next (its hard wraps), the
/// maintainer's line is left out (the list names nobody).
#[must_use]
pub fn join_lines(lines: &[String]) -> String {
    let mut out = String::new();
    let mut paragraph = false;
    for l in lines {
        let l = l.trim();
        if l.is_empty() {
            paragraph = !out.is_empty();
            continue;
        }
        if l.starts_with("Maintainer:") {
            continue;
        }
        if !out.is_empty() {
            let starts_sentence = l.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit());
            if paragraph || starts_sentence || out.ends_with(['.', ':', '?', '!', ')']) {
                out.push('\n');
            } else {
                out.push(' ');
            }
        }
        paragraph = false;
        out.push_str(l);
    }
    out
}

/// The description without a trailing ` ({variant})`; `None` when it
/// depends on another setting.
fn plain_description(d: &str) -> Option<String> {
    let mut d = d.trim();
    if let Some(open) = d.rfind(" ({")
        && d.ends_with("})")
        && !d[open + 3..d.len() - 2].contains(['{', '}'])
    {
        d = d[..open].trim_end();
    }
    (!d.contains(['{', '}'])).then(|| d.to_owned())
}

fn read_model(src: &str) -> Result<Module, ParseError> {
    py(MODEL_PY, Module::parse(src))
}

/// The settings screen's menus (`settings_screen_model()`'s `items`) and
/// the main menu's entries.
fn model_menus(m: &Module) -> Result<(Expr, Expr), ParseError> {
    const F: &str = MODEL_PY;
    let Some(ssm) = m.find_def("settings_screen_model") else {
        return fail(F, "settings_screen_model() not found");
    };
    let body = py(F, m.body(ssm))?;
    let model = body.stmts.clone().find(|&j| {
        let t = m.stmt_toks(j);
        t.len() > 2 && t[0].is_name("model") && t[1].is_op("=")
    });
    let Some(model) = model else {
        return fail(F, "the model's dict not found");
    };
    let model = py(F, python::parse_expr(&m.stmt_toks(model)[2..]))?;
    let Some(main) = m.find_def("_main_menu") else {
        return fail(F, "_main_menu() not found");
    };
    let Some(main) = py(F, m.returned(main))? else {
        return fail(F, "_main_menu() is not one return");
    };
    Ok((model, main))
}

/// The database entries of the settings screen, from its main menu (see
/// the module documentation).
fn found_entries<'a>(menus: &HashMap<&str, &'a Expr>, main_entries: &'a [Expr]) -> Vec<Found<'a>> {
    let mut found: Vec<Found> = Vec::new();
    let mut pending: Vec<Found> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    for entry in main_entries {
        if let Some(f) = as_found(entry, "") {
            pending.push(f);
            continue;
        }
        let group = entry_title(entry);
        for t in targets(entry) {
            if let Some(menu) = menus.get(t.as_str())
                && visited.insert(t)
                && let Some(Expr::List(sub)) = menu.get("entries")
            {
                for mut p in pending.drain(..) {
                    p.group.clone_from(&group);
                    found.push(p);
                }
                walk(sub, &group, menus, &mut visited, &mut found);
            }
        }
    }
    for mut p in pending {
        p.group.clone_from(&p.title);
        found.push(p);
    }
    found
}

/// Whether `id` (any case) starts with one of the pack `prefixes`.
fn is_pack(prefixes: &[String], id: &str) -> bool {
    let id = id.to_lowercase();
    prefixes.iter().any(|p| id.starts_with(&p.to_lowercase()))
}

/// The databases offered among `found` (see the module documentation).
fn offered(
    m: &Module,
    d: &Databases,
    found: &[Found],
    prefixes: &[String],
) -> Result<Vec<CatalogDb>, ParseError> {
    let mut by_id: HashMap<&str, Vec<&Db>> = HashMap::new();
    for db in &d.all {
        by_id.entry(db.id.as_str()).or_default().push(db);
    }
    let var_of = |id: &str| -> String {
        d.old_vars
            .iter()
            .find(|(i, _)| i == id)
            .map_or_else(|| id.to_owned(), |(_, v)| v.clone())
    };
    let editors = ini_editors(m);
    let mut dbs: Vec<CatalogDb> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for f in found {
        let id = by_id.keys().copied().find(|id| var_of(id) == f.var);
        let Some(id) = id else {
            continue;
        };
        let [db] = by_id[id].as_slice() else {
            // one URL among several, chosen in Update_All's menus
            continue;
        };
        // a MiSTer.ini edit: only the reviewed ones, still the same
        let edits_reviewed = || {
            let reviewed = catalog::ini_edits(id);
            !reviewed.is_empty()
                && ini_edits(m, f.entry, &editors).is_some_and(|mut found| {
                    let mut want: Vec<(String, String, String)> = reviewed
                        .iter()
                        .map(|(s, k, v)| ((*s).to_owned(), (*k).to_owned(), (*v).to_owned()))
                        .collect();
                    found.sort();
                    found.dedup();
                    want.sort();
                    found == want
                })
        };
        if is_pack(prefixes, id)
            || catalog::is_reserved(id)
            || (edits_mister_ini(f.entry, &editors) && !edits_reviewed())
            || !seen.insert(id.to_lowercase())
        {
            continue;
        }
        let Some(description) = plain_description(&f.description) else {
            continue;
        };
        let description = if description.is_empty() {
            f.title.clone()
        } else {
            description
        };
        if !catalog::is_valid_section(&db.id) {
            return fail(
                DATABASES_PY,
                format!("{:?} is not a valid database id", db.id),
            );
        }
        if !db.url.starts_with("https://") || db.url.contains(char::is_whitespace) {
            return fail(
                DATABASES_PY,
                format!("{}: {:?} is not a valid URL", db.id, db.url),
            );
        }
        dbs.push(CatalogDb::owned(
            &db.id,
            &db.url,
            &db.title,
            &description,
            &join_lines(&requires(m, f.entry, &f.var)),
            &f.group,
        ));
    }
    Ok(dbs)
}

/// The former ids `d` names: renamed, removed, or a `DB_ID_*` constant
/// without a database.
fn former(d: &Databases) -> Vec<Former> {
    let mut former: Vec<Former> = Vec::new();
    let mut add = |id: &str, replaced_by: Option<&str>| {
        if !d.all.iter().any(|db| db.id.eq_ignore_ascii_case(id))
            && !former.iter().any(|f| f.id.eq_ignore_ascii_case(id))
        {
            former.push(Former {
                id: id.to_owned(),
                title: id.to_owned(),
                replaced_by: replaced_by.map(str::to_owned),
            });
        }
    };
    for (old, new) in &d.changed {
        add(old, Some(new));
    }
    for id in &d.removed {
        add(id, None);
    }
    for name in &d.consts_order {
        if name.starts_with("DB_ID_") {
            add(&d.consts[name], None);
        }
    }
    former
}

/// Reads Update_All's catalog from its two files.
///
/// # Errors
///
/// A file is not the Python this reader understands, or gives a catalog
/// that cannot be right (see the module documentation).
pub fn parse(databases_py: &str, model_py: &str) -> Result<UaCatalog, ParseError> {
    const F: &str = MODEL_PY;
    let d = read_databases(databases_py)?;
    let m = read_model(model_py)?;
    let (model, main) = model_menus(&m)?;
    let Some(Expr::Dict(items)) = model.get("items") else {
        return fail(F, "the model has no items");
    };
    let menus: HashMap<&str, &Expr> = items
        .iter()
        .filter_map(|(k, v)| Some((k.as_ref()?.as_str()?, v)))
        .collect();
    let Some(Expr::List(main_entries)) = main.get("entries") else {
        return fail(F, "the main menu has no entries");
    };
    let found = found_entries(&menus, main_entries);
    let prefixes: Vec<String> = ["MANUALS_DB_ID_PREFIX", "ARTWORK_DB_ID_PREFIX"]
        .iter()
        .map(|c| d.consts[*c].clone())
        .collect();
    let dbs = offered(&m, &d, &found, &prefixes)?;
    if dbs.len() < MIN_OFFERED {
        return fail(F, format!("only {} databases offered", dbs.len()));
    }
    let offered: HashSet<String> = dbs.iter().map(CatalogDb::id).collect();
    let mut managed: Vec<String> = Vec::new();
    for db in &d.all {
        if !offered.contains(&db.id.to_lowercase())
            && !is_pack(&prefixes, &db.id)
            && !managed.iter().any(|m| m.eq_ignore_ascii_case(&db.id))
        {
            managed.push(db.id.clone());
        }
    }
    Ok(UaCatalog {
        dbs,
        managed,
        managed_prefixes: prefixes,
        former: former(&d),
    })
}

/// The commit of an Update_All `update_all.pyz` (its `commit.py`:
/// `default_commit = '<hex>'`), `None` when it holds no such line.
#[must_use]
pub fn pyz_commit(commit_py: &str) -> Option<String> {
    let m = Module::parse(commit_py).ok()?;
    m.top_level().find_map(|i| {
        let t = m.stmt_toks(i);
        match t {
            [n, eq, v] if n.is_name("default_commit") && eq.is_op("=") => v
                .str()
                .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit()))
                .map(str::to_owned),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests;
