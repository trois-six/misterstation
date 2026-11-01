//! Download filters (`filter = ...` in `downloader.ini`).
//!
//! Semantics from Downloader's `docs/download-filters.md`:
//!
//! * Terms are separated by spaces; `!term` excludes; `-` and `_` are
//!   ignored; terms are matched against the entries' `tags`, through the
//!   database's `tag_dictionary` (term to index) when it has the term.
//! * With only negative terms, everything except the excluded tags is
//!   installed; with any positive term, only what matches a positive term
//!   (and the `essential` tag, unless `!essential` is given), minus what a
//!   negative term matches. A positive term outside the dictionary still
//!   counts as positive (so it filters everything out).
//! * `all` alone is no filter, `!all` filters everything; `none`, `!all`
//!   among other terms, or a term with other characters than
//!   `[a-z0-9-_.]` (after an optional `!`, starting with a letter or
//!   digit) makes the database fail.
//! * A negative term that no entry of the database carries is ignored.
//! * Folders are filtered like files, except that a folder is kept when
//!   one of its subfolders is kept.
//! * Filtered entries that belong to an archive are remembered (the
//!   store's `filtered_zip_data`) so they can be told apart from removed
//!   ones.

use std::collections::{BTreeSet, HashMap};

use super::json::{Json, Map};

/// The `essential` tag.
pub const ESSENTIAL_TERM: &str = "essential";

/// A tag as entries carry it: a dictionary index or a string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Term {
    Index(i64),
    Name(String),
}

impl Term {
    fn matches(&self, tag: &Json) -> bool {
        match (self, tag) {
            (Term::Index(i), Json::Int(t)) => i == t,
            (Term::Name(n), Json::Str(t)) => n == t,
            _ => false,
        }
    }
}

/// A bad filter: the database fails with this term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadFilterPart(pub String);

impl std::fmt::Display for BadFilterPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bad filter part: Part '{}' is invalid.", self.0)
    }
}

/// A compiled filter for one database.
#[derive(Debug, Clone)]
pub enum Filter {
    /// No filter (empty or `all`).
    None,
    /// `!all`: everything is filtered out.
    Everything,
    Terms {
        positive: Vec<Term>,
        negative: Vec<Term>,
    },
}

/// Terms seen while compiling filters, for "Unused filter terms".
#[derive(Debug, Default)]
pub struct TermUsage {
    pub used: BTreeSet<String>,
    pub unused: BTreeSet<String>,
}

impl TermUsage {
    /// Terms no database carried.
    pub fn unused_terms(&self) -> Vec<String> {
        self.unused.difference(&self.used).cloned().collect()
    }
}

fn valid_part(part: &str) -> bool {
    let p = part.strip_prefix('!').unwrap_or(part);
    let mut chars = p.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

fn tags_contain(desc: &Json, term: &Term) -> bool {
    desc.get("tags")
        .and_then(Json::as_arr)
        .is_some_and(|tags| tags.iter().any(|t| term.matches(t)))
}

fn index_has(term: &Term, files: &Map, folders: &Map) -> bool {
    files
        .values()
        .chain(folders.values())
        .any(|d| tags_contain(d, term))
}

impl Filter {
    /// Compiles `filter` (already lowercased) for a database with this
    /// tag dictionary and these entries.
    pub fn compile(
        filter: &str,
        tag_dictionary: &Map,
        files: &Map,
        folders: &Map,
        usage: &mut TermUsage,
    ) -> Result<Self, BadFilterPart> {
        let filter = filter.trim();
        if filter.is_empty() || filter == "all" {
            return Ok(Filter::None);
        }
        if filter == "!all" {
            return Ok(Filter::Everything);
        }
        let resolve = |name: &str| match tag_dictionary.get(name) {
            Some(Json::Int(i)) => Term::Index(*i),
            Some(Json::Str(s)) => Term::Name(s.clone()),
            _ => Term::Name(name.to_owned()),
        };
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        let mut positive_all = false;
        // the presence of each term is computed once
        let mut present: HashMap<Term, bool> = HashMap::new();
        for part in filter.split_whitespace() {
            if !valid_part(part) {
                return Err(BadFilterPart(part.to_owned()));
            }
            let (is_negative, name) = match part.strip_prefix('!') {
                Some(n) => (true, n),
                None => (false, part),
            };
            let name: String = name.chars().filter(|c| *c != '-' && *c != '_').collect();
            if name == "none" {
                return Err(BadFilterPart("none".to_owned()));
            }
            if name == "all" {
                if is_negative {
                    return Err(BadFilterPart("!all".to_owned()));
                }
                positive_all = true;
                continue;
            }
            let term = resolve(&name);
            let in_db = *present
                .entry(term.clone())
                .or_insert_with(|| index_has(&term, files, folders));
            if in_db {
                usage.used.insert(name);
            } else {
                usage.unused.insert(name);
            }
            if is_negative {
                if in_db {
                    negative.push(term);
                }
            } else {
                positive.push(term);
            }
        }
        let essential = resolve(ESSENTIAL_TERM);
        if !positive.is_empty() && !positive.contains(&essential) && !negative.contains(&essential)
        {
            positive.push(essential);
        }
        if positive_all {
            positive.clear();
        }
        Ok(Filter::Terms { positive, negative })
    }

    /// Whether an entry with this description is filtered out.
    pub fn is_filtered(&self, desc: &Json) -> bool {
        match self {
            Filter::None => false,
            Filter::Everything => true,
            Filter::Terms { positive, negative } => {
                if !positive.is_empty() && !positive.iter().any(|t| tags_contain(desc, t)) {
                    return true;
                }
                negative.iter().any(|t| tags_contain(desc, t))
            }
        }
    }
}

/// Entries filtered out of archives, by archive id (`filtered_zip_data`).
pub type FilteredZipData = Vec<(String, Map, Map)>;

/// Removes the filtered entries from `files` and `folders`; entries with
/// a `zip_id` are collected per archive, files and folders, in the order
/// they were found.
pub fn apply(filter: &Filter, files: &mut Map, folders: &mut Map) -> FilteredZipData {
    let mut zip_data: FilteredZipData = Vec::new();
    if matches!(filter, Filter::None) {
        return zip_data;
    }
    fn slot<'a>(zip_data: &'a mut FilteredZipData, zip_id: &str) -> &'a mut (String, Map, Map) {
        let i = match zip_data.iter().position(|(id, _, _)| id == zip_id) {
            Some(i) => i,
            None => {
                zip_data.push((zip_id.to_owned(), Map::new(), Map::new()));
                zip_data.len() - 1
            }
        };
        &mut zip_data[i]
    }
    let filtered_files: Vec<String> = files
        .iter()
        .filter(|(_, d)| filter.is_filtered(d))
        .map(|(k, _)| k.to_owned())
        .collect();
    for path in filtered_files {
        let desc = files.remove(&path).expect("listed");
        if let Some(zip_id) = desc.str_of("zip_id").map(str::to_owned) {
            slot(&mut zip_data, &zip_id).1.insert(path, desc);
        }
    }
    // longest paths first (equal lengths in reverse order, as Python's
    // `reversed(sorted(...))`); a kept folder keeps its parents
    let mut order: Vec<String> = folders.keys().map(str::to_owned).collect();
    order.sort_by_key(String::len);
    order.reverse();
    let mut keep: std::collections::HashSet<String> = std::collections::HashSet::new();
    for path in order {
        if keep.contains(&path) {
            continue;
        }
        let desc = folders.get(&path).expect("listed");
        if filter.is_filtered(desc) {
            let desc = folders.remove(&path).expect("listed");
            if let Some(zip_id) = desc.str_of("zip_id").map(str::to_owned) {
                slot(&mut zip_data, &zip_id).2.insert(path, desc);
            }
        } else {
            let mut p = path.as_str();
            while let Some(i) = p.rfind('/') {
                p = &p[..i];
                keep.insert(p.to_owned());
            }
        }
    }
    zip_data
}

#[cfg(test)]
mod tests {
    use super::super::json::parse;
    use super::*;

    fn maps(files: &str, folders: &str) -> (Map, Map) {
        (
            parse(files.as_bytes()).unwrap().as_obj().unwrap().clone(),
            parse(folders.as_bytes()).unwrap().as_obj().unwrap().clone(),
        )
    }

    fn dict() -> Map {
        parse(br#"{"essential": 0, "console": 1, "nes": 2, "snes": 3, "cheats": 4, "arcade": 5}"#)
            .unwrap()
            .as_obj()
            .unwrap()
            .clone()
    }

    fn run(filter: &str) -> Result<Vec<String>, BadFilterPart> {
        let (mut files, mut folders) = maps(
            r#"{"menu.rbf": {"tags": [0]}, "NES.rbf": {"tags": [1, 2]}, "SNES.rbf": {"tags": [1, 3]}, "Cheats/NES/a.zip": {"tags": [4, 2], "zip_id": "c"}, "Arcade/x.mra": {"tags": [5]}, "README": {}}"#,
            r#"{"Cheats": {"tags": [4]}, "Cheats/NES": {"tags": [4, 2], "zip_id": "c"}, "games": {}, "games/NES": {"tags": [2]}}"#,
        );
        let mut usage = TermUsage::default();
        let f = Filter::compile(filter, &dict(), &files, &folders, &mut usage)?;
        apply(&f, &mut files, &mut folders);
        let mut out: Vec<String> = files.keys().map(str::to_owned).collect();
        out.extend(folders.keys().map(|k| format!("{k}/")));
        Ok(out)
    }

    #[test]
    fn negative_terms_only_exclude() {
        assert_eq!(
            run("!cheats").unwrap(),
            [
                "menu.rbf",
                "NES.rbf",
                "SNES.rbf",
                "Arcade/x.mra",
                "README",
                "games/",
                "games/NES/"
            ]
        );
    }

    #[test]
    fn positive_terms_select_plus_essential() {
        assert_eq!(run("console !snes").unwrap(), ["menu.rbf", "NES.rbf"]);
        // a kept subfolder keeps its parent
        assert_eq!(
            run("nes !cheats").unwrap(),
            ["menu.rbf", "NES.rbf", "games/", "games/NES/"]
        );
        assert_eq!(run("console !essential").unwrap(), ["NES.rbf", "SNES.rbf"]);
        assert_eq!(
            run("con_so-le").unwrap(),
            ["menu.rbf", "NES.rbf", "SNES.rbf"]
        );
    }

    #[test]
    fn all_none_and_bad_parts() {
        assert_eq!(run("all").unwrap().len(), 10);
        assert!(run("!all").unwrap().is_empty());
        assert_eq!(run("all arcade").unwrap().len(), 10);
        assert!(run("none").is_err());
        assert!(run("arcade !all").is_err());
        assert!(run("arcade *").is_err());
        assert!(run("-x").is_err());
        // an unknown positive term filters everything but the essentials
        assert_eq!(run("unknownterm").unwrap(), ["menu.rbf"]);
        // unknown negative term is ignored
        assert_eq!(run("!unknownterm").unwrap().len(), 10);
    }

    #[test]
    fn filtered_archive_entries_are_collected() {
        let (mut files, mut folders) = maps(
            r#"{"Cheats/NES/a.zip": {"tags": [4], "zip_id": "c"}, "b": {"tags": [1]}}"#,
            r#"{"Cheats/NES": {"tags": [4], "zip_id": "c"}}"#,
        );
        let mut usage = TermUsage::default();
        let f = Filter::compile("!cheats !nope", &dict(), &files, &folders, &mut usage).unwrap();
        let data = apply(&f, &mut files, &mut folders);
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].0, "c");
        assert!(data[0].1.contains_key("Cheats/NES/a.zip"));
        assert!(data[0].2.contains_key("Cheats/NES"));
        assert_eq!(usage.unused_terms(), ["nope"]);
    }
}
