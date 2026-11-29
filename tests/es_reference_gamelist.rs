//! Differential test of the game data model against the reference
//! EmulationStation: `SystemData` construction (folder scan, hidden
//! files, symlinks, arcade assets), `parseGamelist`, `FileData` names,
//! `getFilesRecursive`, every `FileSorts` sort type, and the exact
//! `updateGamelist` output after metadata changes, on randomly generated
//! ROM trees and gamelists. Skipped when the reference is not built (see
//! `docs/es-reference.md`).
//!
//! ES bugs fixed (documented deviations, `docs/porting/app-data.md`): a
//! rewritten entry keeps the elements and attributes ES does not declare,
//! replaces the file's entries of both tags, and a symlink to a sibling
//! folder sharing a name prefix is followed.
//!
//! Batocera merges the entries of a file listed several times (documented
//! deviation, "Duplicate entries" in `docs/porting/app-data.md`): ES gets
//! the gamelist with those entries merged as Batocera loads them
//! (`batocera_merged`), and the duplicate entries MiSTerStation keeps in
//! the gamelists it writes are merged the same way before comparing.
//!
//! Batocera's metadata keys (`md5`, `fanart`, `region`, `gametime`, `id`,
//! `<scrap>`, `<hash>`...) appear in the random gamelists: MiSTerStation
//! reads and rewrites them, ES ignores them and drops them from the
//! entries it rewrites (same deviation). After the updates, ES loads the
//! gamelist MiSTerStation wrote and must see the same metadata as
//! MiSTerStation does: ES reads the files MiSTerStation writes.
//!
//! Batocera's dot-file rule: a dot-file listed in a gamelist is loaded
//! hidden (documented deviation, `docs/porting/app-data.md`): the trees,
//! sorts and written gamelists are compared again without the `hidden`
//! flag of dot-files when they differ.
//!
//! Batocera's displayed games: without `ShowHiddenFiles`, the displayed
//! game count and `getFilesRecursive(mask, true)` leave out the hidden
//! games (documented deviation, `docs/porting/batocera-launch.md`): they
//! are compared with ES's without the games hidden here.
//!
//! Settings and the home path are process-wide in both programs, so this
//! file holds a single test running every scenario in turn. Each side gets
//! its own identical copy of the trees (`<tmp>/es`, `<tmp>/rs`, written
//! `$ROOT` in comparisons) because `updateGamelist` writes into them.

mod es_reference;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::rc::Rc;

use es_reference::{Diff, Harness, fmt_b, iterations, rng};
use misterstation::app::file_data::{FileData, FileDataRef, FileType};
use misterstation::app::file_sorts::SORT_TYPES;
use misterstation::app::gamelist;
use misterstation::app::platform_id;
use misterstation::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
use misterstation::core::mame_names;
use misterstation::core::settings;
use misterstation::core::utils::file_system_util as fsu;
use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;

const TITLES: &[&str] = &[
    "Super Mario Bros",
    "The Legend of Zelda",
    "A Boy and His Blob",
    "An American Tail",
    "the lower case",
    "Zork",
    "pac-man",
    "1942",
    "Été",
    "Ägypten",
    "007",
    "_underscore",
    "Mega Man 2",
    "mega man 10",
    "Castlevania",
    "Contra",
    "A",
    "The",
    "Thexder",
];
const SUFFIXES: &[&str] = &[
    "",
    " (USA)",
    " [!]",
    " (Europe) (Rev 1)",
    " (Japan, USA)",
    " [b1]",
];
const EXTENSIONS: &[&str] = &[".nes", ".NES", ".zip", ".txt", "", ".7z", ".Nes"];
const ARCADE: &[&str] = &[
    "sf2",
    "neogeo",
    "pacman",
    "mslug",
    "qsound",
    "dkong",
    "nonexistent",
];

/// Writes the same random ROM tree and gamelist under `es` and `rs`.
fn make_tree(rng: &mut StdRng, roots: &[&Path], arcade: bool) {
    let mut files: Vec<String> = Vec::new();
    let mut dirs: Vec<String> = vec![String::new()];
    for _ in 0..rng.random_range(0..4) {
        let parent = dirs.choose(rng).unwrap().clone();
        let name = format!(
            "{}{}",
            [
                "sub",
                "Disc Folder",
                ".hidden_dir",
                "empty",
                "z",
                "game.nes",
                "Folder (USA)"
            ]
            .choose(rng)
            .unwrap(),
            rng.random_range(0..3)
        );
        let name = if name.starts_with("game.nes") {
            // a folder matching an extension is a game (higan)
            name.replace("game.nes", "game") + ".nes"
        } else {
            name
        };
        dirs.push(if parent.is_empty() {
            name
        } else {
            format!("{parent}/{name}")
        });
    }
    for _ in 0..rng.random_range(0..14) {
        let dir = dirs.choose(rng).unwrap();
        let stem = if arcade {
            (*ARCADE.choose(rng).unwrap()).to_owned()
        } else {
            format!(
                "{}{}",
                TITLES.choose(rng).unwrap(),
                SUFFIXES.choose(rng).unwrap()
            )
        };
        let hidden = if rng.random_bool(0.1) { "." } else { "" };
        let ext = if arcade {
            ".zip"
        } else {
            EXTENSIONS.choose(rng).unwrap()
        };
        let name = format!("{hidden}{stem}{ext}");
        files.push(if dir.is_empty() {
            name
        } else {
            format!("{dir}/{name}")
        });
    }
    let link = rng.random_bool(0.2);
    let gamelist = if rng.random_bool(0.8) {
        Some(random_gamelist(rng, &files, &dirs))
    } else {
        None
    };
    for root in roots {
        let rom = root.join("roms/sys");
        fs::create_dir_all(&rom).unwrap();
        for d in &dirs {
            fs::create_dir_all(rom.join(d)).unwrap();
        }
        for f in &files {
            fs::write(rom.join(f), b"rom").unwrap();
        }
        if link && dirs.len() > 1 {
            symlink(rom.join(&dirs[1]), rom.join("linked")).unwrap();
            symlink(".", rom.join("loop")).unwrap();
        }
        if let Some(g) = &gamelist {
            fs::write(rom.join("gamelist.xml"), g).unwrap();
        }
        fs::create_dir_all(root.join("home/.emulationstation")).unwrap();
    }
}

fn random_gamelist(rng: &mut StdRng, files: &[String], dirs: &[String]) -> String {
    let values: &[(&str, &[&str])] = &[
        (
            "name",
            &["Renamed", "", "  spaced  ", "The Best", "a &amp; b", "Zzz"],
        ),
        (
            "desc",
            &[
                "A game.",
                "",
                "multi\nline",
                "x&#1;y",
                "esc \u{1b}[0m",
                "<![CDATA[cdata & <b>]]>",
                "a ]]> b",
                "&unknown; &#x41;&#;",
                "crlf\r\nline",
                "<!-- c -->after",
            ],
        ),
        // (a non-numeric rating aborts ES in FileFilterIndex: documented
        // deviation, not an input)
        (
            "rating",
            &["0.5", "1", "0", "0.123456789", "", "1e-1", " 0.7"],
        ),
        (
            "releasedate",
            &["19850913T000000", "20001231T235959", "", "garbage"],
        ),
        ("developer", &["Nintendo", "", "konami"]),
        ("publisher", &["Capcom", "SEGA", ""]),
        ("genre", &["Platform", "Shooter", "action"]),
        ("players", &["1", "2", "1-4", "", "x"]),
        ("playcount", &["0", "3", "12", "-1", "abc"]),
        (
            "lastplayed",
            &["20201024T201500", "19700101T000000", "", "not-a-date-time"],
        ),
        ("favorite", &["true", "false", "1", "yes"]),
        ("hidden", &["true", "false"]),
        ("kidgame", &["true", "false"]),
        (
            "image",
            &["./images/a.png", "~/img.png", "/abs/b.png", "rel/c.png", ""],
        ),
        ("sortname", &["aaa", "ZZZ", ""]),
        ("unknowntag", &["kept"]),
        // Batocera's keys
        ("md5", &["0123abcd", ""]),
        ("fanart", &["./media/fanart/a.png", "~/f.png", ""]),
        ("region", &["eu", " us ", ""]),
        ("gametime", &["0", "120", "x"]),
        ("hash", &["CAFE", ""]),
        ("crc32", &["BEEF"]),
        ("manual", &["<page>1</page>"]),
    ];
    let mut out = String::from("<?xml version=\"1.0\"?>\n<gameList>\n");
    if rng.random_bool(0.1) {
        out += "\t<provider><System>sys</System></provider>\n";
    }
    for _ in 0..rng.random_range(0..12) {
        let folder = rng.random_bool(0.15);
        let path = match rng.random_range(0..10) {
            0 => "./missing.nes".to_owned(),
            1 => "/abs/elsewhere.nes".to_owned(),
            2 => "~/home.nes".to_owned(),
            3 if !files.is_empty() => format!("./sub0/../{}", files.choose(rng).unwrap()),
            4 => String::new(),
            _ if folder && dirs.len() > 1 => format!("./{}", dirs[1..].choose(rng).unwrap()),
            _ if !files.is_empty() => format!("./{}", files.choose(rng).unwrap()),
            _ => "./none.nes".to_owned(),
        };
        let tag = if folder { "folder" } else { "game" };
        out += &format!("\t<{tag}");
        if rng.random_bool(0.1) {
            out += " id=\"42\" source=\"ScreenScraper.fr\"";
        }
        out += ">\n";
        if rng.random_bool(0.95) {
            out += &format!("\t\t<path>{}</path>\n", path.replace('&', "&amp;"));
        }
        for (key, vals) in values {
            if rng.random_bool(0.3) {
                out += &format!("\t\t<{key}>{}</{key}>\n", vals.choose(rng).unwrap());
            }
        }
        if rng.random_bool(0.2) {
            out += &format!(
                "\t\t<scrap name=\"{}\" date=\"{}\" />\n",
                ["ScreenScraper", "Other"].choose(rng).unwrap(),
                ["20240102T030405", "garbage"].choose(rng).unwrap()
            );
        }
        out += &format!("\t</{tag}>\n");
    }
    out += "</gameList>\n";
    if rng.random_bool(0.05) {
        out += "<!-- trailing -->junk\n";
    }
    out
}

/// The porting-notes entries of Batocera's system model deviations.
const BATOCERA_DOT_FOLDERS: &str =
    "batocera-systems: dot folders are never scanned, even with ShowHiddenFiles";
const BATOCERA_GAMELIST_LOCATION: &str =
    "batocera-systems: a new gamelist is written next to the ROMs, not in the home folder";
const BATOCERA_DISPLAYED_HIDDEN: &str =
    "batocera-launch: the displayed games leave out hidden games unless ShowHiddenFiles";

/// Whether a folder of the tree under `dir` starts with a dot.
fn has_dot_folder(dir: &Path) -> bool {
    fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        is_dir && (e.file_name().to_string_lossy().starts_with('.') || has_dot_folder(&e.path()))
    })
}

/// The porting-notes entry of the gamelist deviation.
const KEEP_UNKNOWN_DATA: &str =
    "app-data: ES bug fixed: a rewritten gamelist entry keeps unknown elements and attributes";

/// A written gamelist without what ES drops from the entries it rewrites
/// and MiSTerStation keeps (the `unknowntag` elements, Batocera's keys,
/// the `id` / `source` attributes of `random_gamelist`, and in folders the
/// game-only keys, which are not folder metadata), and without the entries
/// left with only a path and a name (ES drops a rewritten entry holding
/// only the default name; MiSTerStation keeps it when it has unknown data
/// or Batocera keys). Applied to both sides, so an unchanged entry
/// compares the same way.
fn without_unknown_data(xml: &str) -> String {
    const GAME_ONLY: [&str; 5] = ["favorite", "hidden", "kidgame", "playcount", "lastplayed"];
    const BATOCERA: [&str; 9] = [
        "md5", "fanart", "region", "gametime", "hash", "crc32", "manual", "/manual", "scrap",
    ];
    let element_of = |line: &str, keys: &[&str]| {
        keys.iter().any(|k| {
            line.strip_prefix("\t\t<")
                .and_then(|r| r.strip_prefix(k))
                .is_some_and(|r| r.starts_with('>') || r.starts_with(' '))
        })
    };
    // (a rewritten entry can keep one of the two: the entry of a file
    // listed several times keeps the attributes of all of them)
    let xml = xml
        .replace(" id=\"42\"", "")
        .replace(" source=\"ScreenScraper.fr\"", "");
    let mut in_folder = false;
    let lines: Vec<&str> = xml
        .lines()
        .filter(|l| {
            match *l {
                "\t<folder>" => in_folder = true,
                "\t</folder>" => in_folder = false,
                _ => {}
            }
            let game_only = in_folder
                && GAME_ONLY.iter().any(|k| {
                    l.strip_prefix("\t\t<")
                        .and_then(|r| r.strip_prefix(k))
                        .is_some_and(|r| r.starts_with('>') || r.starts_with(" />"))
                });
            *l != "\t\t<unknowntag>kept</unknowntag>"
                && *l != "\t\t\t<page>1</page>"
                && !element_of(l, &BATOCERA)
                && !game_only
        })
        .collect();
    let mut out = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let close = match line {
            "\t<game>" => Some("\t</game>"),
            "\t<folder>" => Some("\t</folder>"),
            _ => None,
        };
        if let Some(close) = close
            && i + 3 < lines.len()
            && lines[i + 1].starts_with("\t\t<path>")
            && lines[i + 2].starts_with("\t\t<name>")
            && lines[i + 3] == close
        {
            i += 4;
            continue;
        }
        out += line;
        out.push('\n');
        i += 1;
    }
    // every entry gone: the empty root as written by pugixml
    out.replace("<gameList>\n</gameList>\n", "<gameList />\n")
}

/// The porting-notes entry of the duplicate-entries deviation.
const DUPLICATE_ENTRIES: &str =
    "app-data: Batocera: a file's duplicate gamelist entries are merged (Duplicate entries)";

/// Batocera's default of a gamelist element: `loadFromXML` sets no value
/// equal to it. Batocera's defaults are ES's except for the keys of
/// `batocera_default` in `src/app/meta_data.rs`; any other element (not
/// metadata ES reads) is empty when unset.
fn batocera_default(name: &str) -> &'static str {
    match name {
        "rating" => "0.000000",
        "releasedate" => "not-a-date-time",
        "favorite" | "hidden" | "kidgame" => "false",
        "playcount" | "lastplayed" => "0",
        _ => "",
    }
}

/// An entry of a gamelist written as `random_gamelist` and pugixml do:
/// its opening line and its child elements (name, lines).
struct Entry<'a> {
    tag: &'static str,
    /// the attributes of the opening line, with their leading space
    attributes: &'a str,
    children: Vec<(&'a str, String)>,
}

impl Entry<'_> {
    /// The text of the child element `block` when it is one line.
    fn value<'b>(name: &str, block: &'b str) -> Option<&'b str> {
        let inner = block.strip_prefix("\t\t<")?.strip_prefix(name)?;
        if inner == " />" || inner == "/>" {
            return Some("");
        }
        inner
            .strip_prefix('>')?
            .strip_suffix('>')?
            .strip_suffix(name)?
            .strip_suffix("</")
            .filter(|v| !v.contains('\n'))
    }

    /// Whether Batocera's `loadFromXML` sets the value of the child
    /// element `block`: any name (an empty one gives the display name), a
    /// value other than Batocera's default.
    fn held(name: &str, block: &str) -> bool {
        name == "name" || Self::value(name, block).is_none_or(|v| v != batocera_default(name))
    }

    /// The text of the entry's `<path>`.
    fn path(&self) -> String {
        self.children
            .iter()
            .find(|(name, _)| *name == "path")
            .and_then(|(name, block)| Entry::value(name, block))
            .unwrap_or("")
            .replace("&amp;", "&")
    }

    fn write(&self, out: &mut Vec<String>) {
        out.push(format!("\t<{}{}>", self.tag, self.attributes));
        out.extend(self.children.iter().map(|(_, block)| block.clone()));
        out.push(format!("\t</{}>", self.tag));
    }
}

/// A line of a gamelist, or a `<game>` / `<folder>` entry.
enum Item<'a> {
    Line(&'a str),
    Entry(Entry<'a>),
}

/// The lines and entries of a gamelist written as `random_gamelist` and
/// pugixml do.
fn parse_entries(xml: &str) -> Vec<Item<'_>> {
    let mut items: Vec<Item> = Vec::new();
    let mut current: Option<Entry> = None;
    // (not `lines`: a "\r\n" in a value is kept)
    for line in xml.split('\n') {
        if let Some(entry) = &mut current {
            if line == format!("\t</{}>", entry.tag) {
                items.extend(current.take().map(Item::Entry));
            } else if line.starts_with("\t\t<") && !line.starts_with("\t\t</") {
                let name = &line[3..];
                let name = &name[..name.find(['>', ' ', '/']).unwrap_or(name.len())];
                entry.children.push((name, line.to_owned()));
            } else if let Some((_, block)) = entry.children.last_mut() {
                // a value or a child element on several lines
                block.push('\n');
                block.push_str(line);
            }
            continue;
        }
        let entry = ["game", "folder"].into_iter().find_map(|tag| {
            let rest = line
                .strip_prefix('\t')?
                .strip_prefix('<')?
                .strip_prefix(tag)?;
            let attributes = rest.strip_suffix('>').filter(|a| !a.ends_with('/'))?;
            (attributes.is_empty() || attributes.starts_with(' ')).then_some(Entry {
                tag,
                attributes,
                children: Vec::new(),
            })
        });
        match entry {
            Some(entry) => current = Some(entry),
            None => items.push(Item::Line(line)),
        }
    }
    assert!(current.is_none(), "unterminated entry in {xml}");
    items
}

/// The porting-notes entry of the deviation on entries of the other tag.
const OTHER_TAG_REMOVED: &str =
    "app-data: ES bug fixed: a rewritten entry replaces the file's entries of both tags";

/// A gamelist ES wrote without the entries it keeps for a file it wrote
/// again under the other tag (a game listed as a `<folder>`): an entry
/// whose path a later entry of the other tag has.
fn without_stale_other_tag(xml: &str) -> String {
    let items = parse_entries(xml);
    let mut out: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Line(line) => out.push((*line).to_owned()),
            Item::Entry(entry) => {
                let path = entry.path();
                let stale = !path.is_empty()
                    && items[i + 1..].iter().any(|later| {
                        matches!(later, Item::Entry(e) if e.tag != entry.tag && e.path() == path)
                    });
                if !stale {
                    entry.write(&mut out);
                }
            }
        }
    }
    out.join("\n")
}

/// `xml` (a gamelist of the ROM folder `start_path` whose games have the
/// extensions `exts`) with the entries of a file that has several of them
/// merged as Batocera loads them, `None` when no file has several: what
/// ES must load to give MiSTerStation's metadata. The entries ES loads
/// (the `<game>` entries in order, then the `<folder>` entries; not the
/// games of other extensions) of the same path are replaced, at the
/// place of the first one loaded, by one entry holding the path of the
/// first, the attributes of the first and, for each other element, the
/// last one Batocera sets (`Entry::held`). The entry is a `<game>` when
/// one of them is (it creates the file with `ParseGamelistOnly`).
fn batocera_merged(xml: &str, start_path: &str, exts: &str) -> Option<String> {
    let items = parse_entries(xml);

    // the entries ES loads, by resolved path, in the order it loads them
    let exts: Vec<String> = exts.split(' ').map(str::to_lowercase).collect();
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for tag in ["game", "folder"] {
        for (i, item) in items.iter().enumerate() {
            let Item::Entry(entry) = item else { continue };
            let path = entry.path();
            if entry.tag != tag || path.is_empty() {
                continue;
            }
            let path = fsu::resolve_relative_path(&path, start_path, false, true);
            let file_name = path.rsplit('/').next().unwrap_or("");
            let ext = file_name.rfind('.').map_or("", |i| &file_name[i..]);
            if tag == "game" && !exts.contains(&ext.to_lowercase()) {
                continue;
            }
            match groups.iter_mut().find(|(p, _)| *p == path) {
                Some((_, group)) => group.push(i),
                None => groups.push((path, vec![i])),
            }
        }
    }
    groups.retain(|(_, group)| group.len() > 1);
    if groups.is_empty() {
        return None;
    }

    let mut merged: Vec<Option<Entry>> = Vec::new();
    for (_, group) in &groups {
        let entries: Vec<&Entry> = group
            .iter()
            .map(|&i| match &items[i] {
                Item::Entry(e) => e,
                Item::Line(_) => unreachable!(),
            })
            .collect();
        let mut names: Vec<&str> = Vec::new();
        for e in &entries {
            for (name, _) in &e.children {
                if *name != "path" && !names.contains(name) {
                    names.push(name);
                }
            }
        }
        let mut children = vec![
            entries[0]
                .children
                .iter()
                .find(|(name, _)| *name == "path")
                .cloned()
                .unwrap(),
        ];
        for name in names {
            let held = entries.iter().rev().find_map(|e| {
                e.children
                    .iter()
                    .find(|(n, block)| *n == name && Entry::held(n, block))
            });
            children.extend(held.cloned());
        }
        merged.push(Some(Entry {
            tag: if entries.iter().any(|e| e.tag == "game") {
                "game"
            } else {
                "folder"
            },
            attributes: entries[0].attributes,
            children,
        }));
    }

    let mut out: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Line(line) => out.push((*line).to_owned()),
            Item::Entry(entry) => match groups.iter().position(|(_, g)| g.contains(&i)) {
                None => entry.write(&mut out),
                Some(g) if groups[g].1[0] == i => merged[g].take().unwrap().write(&mut out),
                Some(_) => {}
            },
        }
    }
    Some(out.join("\n"))
}

/// The porting-notes entry of the changed-flag deviation.
const CHANGED_FLAG_RESET: &str =
    "app-data: ES bug fixed: gamelist saves reset the changed flag of the files written";

/// A written gamelist with its `<game>` / `<folder>` entries sorted: ES
/// never resets the changed flag, so a later save moves the entries saved
/// earlier to the end again; MiSTerStation leaves them in place. An empty
/// value written from the metadata (`<k></k>`) is read back without its
/// empty text, so the entry ES rewrites shows it as written while the one
/// MiSTerStation keeps shows it as read (`<k />`), as any entry ES keeps.
fn gamelist_entries_sorted(xml: &str) -> String {
    let mut head = String::new();
    let mut entries: Vec<String> = Vec::new();
    let mut tail = String::new();
    let mut current: Option<String> = None;
    for line in xml.lines() {
        let empty;
        let line = match line
            .strip_prefix("\t\t<")
            .and_then(|r| r.split_once("></"))
            .filter(|(name, close)| close.strip_suffix('>') == Some(*name))
        {
            Some((name, _)) => {
                empty = format!("\t\t<{name} />");
                empty.as_str()
            }
            None => line,
        };
        if let Some(entry) = &mut current {
            *entry += line;
            entry.push('\n');
            if line == "\t</game>" || line == "\t</folder>" {
                entries.extend(current.take());
            }
        } else if line.starts_with("\t<game") || line.starts_with("\t<folder") {
            if line.ends_with("/>") {
                entries.push(format!("{line}\n"));
            } else {
                current = Some(format!("{line}\n"));
            }
        } else if entries.is_empty() {
            head += line;
            head.push('\n');
        } else {
            tail += line;
            tail.push('\n');
        }
    }
    entries.extend(current);
    entries.sort();
    head + &entries.concat() + &tail
}

/// The porting-notes entry of the dot-file deviation.
const DOT_FILES_HIDDEN: &str =
    "app-data: Batocera: a dot-file listed in a gamelist is loaded hidden";

/// Whether the file name of `path` starts with a dot.
fn is_dot_file(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|n| n.starts_with('.'))
}

/// A tree dump (see `dump`) without the `hidden` value of dot-files (a
/// value other than `true` read from the gamelist becomes `true`).
fn without_dot_files_hidden(dump: &str) -> String {
    let mut out = String::new();
    let mut dot = false;
    for line in dump.lines() {
        let item = line.trim_start();
        if let Some(path) = item
            .strip_prefix("game ")
            .or_else(|| item.strip_prefix("folder "))
            .or_else(|| item.strip_prefix("placeholder "))
        {
            dot = is_dot_file(path);
        } else if dot && item.starts_with("hidden=") {
            continue;
        }
        out += line;
        out.push('\n');
    }
    out
}

/// A written gamelist without the `<hidden>` element of the entries of
/// dot-files.
fn gamelist_without_dot_files_hidden(xml: &str) -> String {
    let mut out = String::new();
    let mut dot = false;
    for line in xml.lines() {
        if line.starts_with("\t<game") || line.starts_with("\t<folder") {
            dot = false;
        } else if let Some(path) = line
            .strip_prefix("\t\t<path>")
            .and_then(|r| r.strip_suffix("</path>"))
        {
            dot = is_dot_file(path);
        } else if dot && line.starts_with("\t\t<hidden") {
            continue;
        }
        out += line;
        out.push('\n');
    }
    out
}

/// Compares two tree dumps (or lists starting with one), allowing the
/// dot-file deviation.
fn eq_dumps(diff: &mut Diff, what: String, es: Vec<String>, ours: Vec<String>) {
    let normalize =
        |v: &[String]| -> Vec<String> { v.iter().map(|s| without_dot_files_hidden(s)).collect() };
    let deviation = normalize(&es) == normalize(&ours);
    diff.eq_or_deviation(what, es, ours, deviation, DOT_FILES_HIDDEN);
}

// Our side ---------------------------------------------------------------------

fn dump_file(file: &FileData, depth: usize, out: &mut String) {
    let kind = match file.get_type() {
        FileType::Game => "game",
        FileType::Folder => "folder",
        FileType::Placeholder => "placeholder",
    };
    *out += &format!("{}{kind} {}\n", " ".repeat(depth), file.get_path());
    let md = file.metadata.borrow();
    for decl in md.get_mdd() {
        let v = md.get(decl.key);
        if v != decl.default_value {
            *out += &format!("{}  {}={v}\n", " ".repeat(depth), decl.key);
        }
    }
    drop(md);
    let children: Vec<FileDataRef> = file.get_children().clone();
    for child in &children {
        dump_file(child, depth + 1, out);
    }
}

fn dump(system: &SystemDataRef) -> String {
    let mut out = String::new();
    dump_file(system.get_root_folder(), 0, &mut out);
    out
}

fn find_file(folder: &FileDataRef, path: &str) -> Option<FileDataRef> {
    if folder.get_path() == path {
        return Some(folder.clone());
    }
    let children: Vec<FileDataRef> = folder.get_children().clone();
    children.iter().find_map(|c| find_file(c, path))
}

// The test ---------------------------------------------------------------------

#[test]
fn gamelists() {
    let Some(mut es) = Harness::start() else {
        return;
    };
    let mut diff = Diff::new("SystemData/Gamelist/FileSorts");
    let mut rng = rng();
    mame_names::init();

    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().to_str().unwrap().to_owned();
    // Both homes exist from the start (the settings are loaded from there).
    fs::create_dir_all(format!("{base}/es/home/.emulationstation")).unwrap();
    fs::create_dir_all(format!("{base}/rs/home/.emulationstation")).unwrap();
    es.ok("fs.sethome", &[&format!("{base}/es/home")]);
    fsu::set_home_path(&format!("{base}/rs/home"));

    let sort_types: Vec<String> = SORT_TYPES
        .iter()
        .map(|t| format!("{} {}", t.description, fmt_b(t.ascending)))
        .collect();
    diff.eq(
        "FileSorts::SortTypes",
        es.ok("system.sorttypes", &[]),
        sort_types,
    );

    let (mut files_seen, mut gamelist_bytes) = (0, 0);
    for scenario in 0..iterations(150) {
        let es_root = format!("{base}/es/s{scenario}");
        let rs_root = format!("{base}/rs/s{scenario}");
        let arcade = rng.random_bool(0.15);
        make_tree(
            &mut rng,
            &[Path::new(&es_root), Path::new(&rs_root)],
            arcade,
        );
        let es_norm = |s: &str| s.replace(&format!("{base}/es"), "$ROOT");
        let rs_norm = |s: &str| s.replace(&format!("{base}/rs"), "$ROOT");

        // settings for this scenario, on both sides
        let mut show_hidden = false;
        for (key, p) in [
            ("ShowHiddenFiles", 0.2),
            ("ParseGamelistOnly", 0.1),
            ("IgnoreGamelist", 0.05),
            ("IgnoreLeadingArticles", 0.5),
        ] {
            let v = rng.random_bool(p);
            es.ok("settings.setbool", &[key, &fmt_b(v)]);
            settings::set_bool(key, v);
            if key == "ShowHiddenFiles" {
                show_hidden = v;
            }
        }

        // Batocera never scans dot folders, even with ShowHiddenFiles
        // (documented deviation): nothing to compare in such a tree
        if show_hidden && has_dot_folder(Path::new(&format!("{rs_root}/roms/sys"))) {
            diff.record_deviation(
                BATOCERA_DOT_FOLDERS,
                format!("scenario {scenario}: a dot folder with ShowHiddenFiles"),
            );
            continue;
        }

        let name = format!("sys{scenario}");
        let platforms = if arcade { "arcade" } else { "nes" };
        // Batocera matches the extensions without case: ES gets every case
        // variant the trees use
        let exts = if arcade {
            ".zip .ZIP"
        } else {
            ".nes .NES .Nes .zip .7z"
        };
        let what = |s: &str| format!("scenario {scenario} ({platforms}): {s}");
        let had_gamelist = Path::new(&format!("{rs_root}/roms/sys/gamelist.xml")).exists();
        let rs_start = format!("{rs_root}/roms/sys");

        // Batocera merges the entries of a file listed several times
        // (documented deviation): ES loads them merged, everything else
        // is compared as usual
        if let Ok(gamelist) = fs::read_to_string(format!("{rs_start}/gamelist.xml"))
            && let Some(merged) = batocera_merged(&gamelist, &rs_start, exts)
        {
            fs::write(format!("{es_root}/roms/sys/gamelist.xml"), merged).unwrap();
            diff.record_deviation(DUPLICATE_ENTRIES, what("gamelist with duplicate entries"));
        }

        let theirs = es.ok(
            "system.create",
            &[
                &name,
                "Full Name",
                &format!("{es_root}/roms/sys"),
                exts,
                platforms,
                "nes",
                "emu %ROM%",
            ],
        );
        let env = Rc::new(SystemEnvironmentData {
            start_path: format!("{rs_root}/roms/sys"),
            search_extensions: exts.split(' ').map(str::to_owned).collect(),
            launch_command: "emu %ROM%".to_owned(),
            platform_ids: vec![platform_id::get_platform_id(platforms)],
            mister: None,
            roots: Vec::new(),
        });
        let system = SystemData::new(&name, "Full Name", env, "nes", false);
        // Batocera leaves the hidden games out of the displayed games
        // unless ShowHiddenFiles (documented deviation): ES's list without
        // the games hidden here
        let hidden_here = |es_path: &str| {
            !show_hidden
                && find_file(
                    system.get_root_folder(),
                    &es_norm(es_path).replace("$ROOT", &format!("{base}/rs")),
                )
                .is_some_and(|f| f.is_hidden())
        };
        let ours = vec![
            system.get_game_count().to_string(),
            system.get_displayed_game_count().to_string(),
        ];
        let es_hidden = es
            .ok("system.files", &[&name, "1", &fmt_b(true)])
            .iter()
            .filter(|p| hidden_here(p))
            .count();
        let deviation = es_hidden > 0
            && theirs.len() == 2
            && theirs[0] == ours[0]
            && theirs[1].parse::<usize>().ok()
                == Some(system.get_displayed_game_count() as usize + es_hidden);
        diff.eq_or_deviation(
            what("game counts"),
            theirs,
            ours,
            deviation,
            BATOCERA_DISPLAYED_HIDDEN,
        );

        let es_dump = es_norm(&es.ok1("system.dump", &[&name]));
        eq_dumps(
            &mut diff,
            what("tree after loading"),
            vec![es_dump.clone()],
            vec![rs_norm(&dump(&system))],
        );

        // names of every file ES has
        let paths: Vec<String> = es_dump
            .lines()
            .filter_map(|l| {
                let l = l.trim_start();
                l.strip_prefix("game ")
                    .or_else(|| l.strip_prefix("folder "))
            })
            .map(str::to_owned)
            .collect();
        files_seen += paths.len();
        for p in &paths {
            let es_path = p.replace("$ROOT", &format!("{base}/es"));
            let rs_path = p.replace("$ROOT", &format!("{base}/rs"));
            let Some(file) = find_file(system.get_root_folder(), &rs_path) else {
                continue; // already reported by the tree comparison
            };
            diff.eq(
                what(&format!("names of {p}")),
                es.ok("system.names", &[&name, &es_path])
                    .iter()
                    .map(|s| es_norm(s))
                    .collect::<Vec<_>>(),
                vec![
                    rs_norm(&file.get_name()),
                    rs_norm(&file.get_display_name()),
                    rs_norm(&file.get_clean_name()),
                    rs_norm(&file.get_key()),
                    fmt_b(file.is_arcade_asset()),
                ],
            );
        }

        for (mask, displayed) in [(1u32, false), (2, false), (3, false), (1, true), (3, true)] {
            let theirs_raw = es.ok(
                "system.files",
                &[&name, &mask.to_string(), &fmt_b(displayed)],
            );
            let theirs: Vec<String> = theirs_raw.iter().map(|s| es_norm(s)).collect();
            let ours: Vec<String> = system
                .get_root_folder()
                .get_files_recursive(mask, displayed)
                .iter()
                .map(|f| rs_norm(f.get_path()))
                .collect();
            // ES's list without the files hidden here and, when folders are
            // listed, the contents of the hidden folders (not entered)
            let deviation = displayed && {
                let hidden: Vec<String> = theirs_raw
                    .iter()
                    .filter(|p| hidden_here(p))
                    .map(|s| es_norm(s) + "/")
                    .collect();
                let shown: Vec<String> = theirs_raw
                    .iter()
                    .map(|s| es_norm(s))
                    .filter(|p| {
                        !hidden
                            .iter()
                            .any(|h| *h == format!("{p}/") || p.starts_with(h.as_str()))
                    })
                    .collect();
                shown == ours
            };
            diff.eq_or_deviation(
                what(&format!("getFilesRecursive({mask}, {displayed})")),
                theirs,
                ours,
                deviation,
                BATOCERA_DISPLAYED_HIDDEN,
            );
        }

        // metadata changes, then updateGamelist (twice)
        for round in 0..2 {
            for _ in 0..rng.random_range(0..5) {
                let Some(p) = paths.choose(&mut rng) else {
                    break;
                };
                let key = *[
                    "name",
                    "desc",
                    "rating",
                    "playcount",
                    "lastplayed",
                    "favorite",
                    "image",
                    "players",
                    "hidden",
                ]
                .choose(&mut rng)
                .unwrap();
                let value = match key {
                    "image" => ["~/new.png", "$ROOT/s/x.png", "", "./rel.png"]
                        .choose(&mut rng)
                        .unwrap()
                        .replace("$ROOT", "<root>"),
                    _ => (*[
                        "x",
                        "",
                        "1",
                        "true",
                        "20201024T201500",
                        "0.75",
                        "Name & <Co>",
                    ]
                    .choose(&mut rng)
                    .unwrap())
                    .to_owned(),
                };
                let es_value = value.replace("<root>", &es_root);
                let rs_value = value.replace("<root>", &rs_root);
                let es_path = p.replace("$ROOT", &format!("{base}/es"));
                let rs_path = p.replace("$ROOT", &format!("{base}/rs"));
                // the root folder is not part of the gamelist
                es.ok("system.setmeta", &[&name, &es_path, key, &es_value]);
                if let Some(file) = find_file(system.get_root_folder(), &rs_path) {
                    file.metadata.borrow_mut().set(key, rs_value);
                }
            }
            let theirs = es.ok("system.update", &[&name]);
            gamelist::update_gamelist(&system);
            gamelist::wait_for_gamelist_writes();
            let path = system.get_gamelist_path(true);
            let ours = fs::read_to_string(&path).unwrap_or_default();
            gamelist_bytes += ours.len();
            // the duplicate entries of the files not rewritten are kept,
            // ES has them merged (documented deviation)
            let ours = match batocera_merged(&ours, &rs_start, exts) {
                Some(merged) => {
                    diff.record_deviation(
                        DUPLICATE_ENTRIES,
                        what(&format!(
                            "updateGamelist round {round}: duplicate entries kept"
                        )),
                    );
                    merged
                }
                None => ours,
            };
            let theirs = vec![es_norm(&theirs[0]), es_norm(&theirs[1])];
            let ours = vec![rs_norm(&path), rs_norm(&ours)];
            // Batocera writes a new gamelist next to the ROMs, ES in the
            // home folder (documented deviation)
            let moved = theirs[0] != ours[0]
                && theirs[0]
                    == format!("$ROOT/home/.emulationstation/gamelists/{name}/gamelist.xml")
                && ours[0] == format!("$ROOT/s{scenario}/roms/sys/gamelist.xml");
            if moved {
                diff.record_deviation(
                    BATOCERA_GAMELIST_LOCATION,
                    format!("{}: {} -> {}", what("updateGamelist"), theirs[0], ours[0]),
                );
            }
            let (theirs, ours) = if moved {
                (vec![theirs[1].clone()], vec![ours[1].clone()])
            } else {
                (theirs, ours)
            };
            let n = theirs.len() - 1;
            let same_without = |f: &dyn Fn(&str) -> String| {
                theirs[..n] == ours[..n] && f(&theirs[n]) == f(&ours[n])
            };
            let (deviation, doc) = if same_without(&without_unknown_data) {
                (true, KEEP_UNKNOWN_DATA)
            } else if same_without(&|x| without_unknown_data(&gamelist_without_dot_files_hidden(x)))
            {
                (true, DOT_FILES_HIDDEN)
            } else if same_without(&|x| {
                gamelist_entries_sorted(&without_unknown_data(&gamelist_without_dot_files_hidden(
                    x,
                )))
            }) {
                (true, CHANGED_FLAG_RESET)
            } else {
                (
                    same_without(&|x| {
                        gamelist_entries_sorted(&without_unknown_data(
                            &gamelist_without_dot_files_hidden(&without_stale_other_tag(x)),
                        ))
                    }),
                    OTHER_TAG_REMOVED,
                )
            };
            diff.eq_or_deviation(
                what(&format!("updateGamelist round {round}")),
                theirs,
                ours,
                deviation,
                doc,
            );
        }

        // ES reads the gamelist MiSTerStation wrote (with Batocera's keys)
        // as MiSTerStation does. Only for gamelists in the ROM folder: both
        // programs cache the existence of the gamelist paths they looked at
        // (and ES, unlike MiSTerStation, wrote its own in its home folder
        // when the ROM folder had none).
        let rs_gamelist = format!("{rs_root}/roms/sys/gamelist.xml");
        if had_gamelist
            && system.get_gamelist_path(true) == rs_gamelist
            && let Ok(ours) = fs::read_to_string(&rs_gamelist)
        {
            // duplicate entries kept: ES loads them merged (documented
            // deviation)
            let ours = match batocera_merged(&ours, &rs_start, exts) {
                Some(merged) => {
                    diff.record_deviation(
                        DUPLICATE_ENTRIES,
                        what("ES loading MiSTerStation's gamelist with duplicate entries"),
                    );
                    merged
                }
                None => ours,
            };
            fs::write(
                format!("{es_root}/roms/sys/gamelist.xml"),
                ours.replace(&format!("{base}/rs"), &format!("{base}/es")),
            )
            .unwrap();
            let reread = format!("{name}-reread");
            let created = es.call(
                "system.create",
                &[
                    &reread,
                    "Full Name",
                    &format!("{es_root}/roms/sys"),
                    exts,
                    platforms,
                    "nes",
                    "emu %ROM%",
                ],
            );
            // a non-numeric rating set by the rounds above aborts ES's
            // filter index (`std::stod`, documented deviation): nothing
            // to compare
            if let es_reference::Response::Exception(e) = created {
                assert!(e.contains("stod"), "ES threw on {reread}: {e}");
            } else {
                let env = Rc::new(SystemEnvironmentData {
                    start_path: format!("{rs_root}/roms/sys"),
                    search_extensions: exts.split(' ').map(str::to_owned).collect(),
                    launch_command: "emu %ROM%".to_owned(),
                    platform_ids: vec![platform_id::get_platform_id(platforms)],
                    mister: None,
                    roots: Vec::new(),
                });
                let ours_reread = SystemData::new(&reread, "Full Name", env, "nes", false);
                eq_dumps(
                    &mut diff,
                    what("ES loading MiSTerStation's gamelist"),
                    vec![es_norm(&es.ok1("system.dump", &[&reread]))],
                    vec![rs_norm(&dump(&ours_reread))],
                );
            }
        }

        // every sort type, last: ES's "last played" sorts throw on folders
        // (documented deviation) and leave the order unspecified
        for (i, sort_type) in SORT_TYPES.iter().enumerate() {
            let theirs = match es.call("system.sort", &[&name, &i.to_string()]) {
                es_reference::Response::Ok(v) => v
                    .iter()
                    .map(|f| String::from_utf8_lossy(f).into_owned())
                    .collect::<Vec<_>>(),
                es_reference::Response::Exception(e) => {
                    assert!(
                        sort_type.description.contains("last played"),
                        "ES threw on sort {}: {e}",
                        sort_type.description
                    );
                    diff.record_deviation(
                        "app-data: sorting by last played with folders (ES aborts)",
                        format!("{}: ES throws {e}", what(sort_type.description)),
                    );
                    break;
                }
            };
            let ok = catch_sort(system.get_root_folder(), sort_type);
            let ours = match ok {
                Ok(()) => vec![
                    system.get_root_folder().get_sort_description(),
                    rs_norm(&dump(&system)),
                ],
                Err(e) => vec![format!("panic: {e}")],
            };
            eq_dumps(
                &mut diff,
                what(&format!("sort by {}", sort_type.description)),
                vec![theirs[0].clone(), es_norm(&theirs[1])],
                ours,
            );
        }
    }

    // Gamelists roxmltree used to reject (former XML-* divergences of
    // docs/es-reference.md), and other encodings. Read and checked against
    // the ROMs, whatever the last scenario drew.
    for key in ["ShowHiddenFiles", "ParseGamelistOnly", "IgnoreGamelist"] {
        es.ok("settings.setbool", &[key, &fmt_b(false)]);
        settings::set_bool(key, false);
    }
    let latin1 = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><gameList><game><path>./a.nes</path><name>Pok\xe9mon</name></game></gameList>".to_vec();
    let utf16: Vec<u8> =
        "\u{feff}<gameList><game><path>./a.nes</path><name>Pok\u{e9}mon</name></game></gameList>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
    for (i, gamelist) in [
        b"<gameList><game><path>./a.nes</path><name>A</name><desc>x&#1;y</desc></game></gameList>".to_vec(),
        "<gameList><game><path>./a.nes</path><name>A</name><desc>esc \u{1b}[0m</desc></game></gameList>".as_bytes().to_vec(),
        b"<gameList><game><path>./a.nes</path><name>A</name></game></gameList>\n\0junk".to_vec(),
        b"<gameList><game><path>./a.nes</path><name>A ]]> B</name></game></gameList>".to_vec(),
        b"<gameList><game><path><![CDATA[./a.nes]]></path><name>A<!-- c --> B</name></game></gameList>".to_vec(),
        b"<gameList><game><path>./a.nes</path><name>A</name></game>".to_vec(),
        b"".to_vec(),
        b"<!-- empty -->".to_vec(),
        latin1,
        utf16,
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("special{i}");
        for side in ["es", "rs"] {
            let rom = format!("{base}/{side}/{name}/roms/sys");
            fs::create_dir_all(&rom).unwrap();
            fs::write(format!("{rom}/a.nes"), b"rom").unwrap();
            fs::write(format!("{rom}/gamelist.xml"), &gamelist).unwrap();
        }
        es.ok(
            "system.create",
            &[&name, "Full Name", &format!("{base}/es/{name}/roms/sys"), ".nes", "nes", "nes", "x"],
        );
        let env = Rc::new(SystemEnvironmentData {
            start_path: format!("{base}/rs/{name}/roms/sys"),
            search_extensions: vec![".nes".to_owned()],
            launch_command: "x".to_owned(),
            platform_ids: vec![platform_id::get_platform_id("nes")],
            mister: None,
            roots: Vec::new(),
        });
        let system = SystemData::new(&name, "Full Name", env, "nes", false);
        diff.eq(
            format!("gamelist {:?}", String::from_utf8_lossy(&gamelist)),
            es.ok1("system.dump", &[&name]).replace(&format!("{base}/es"), "$ROOT"),
            dump(&system).replace(&format!("{base}/rs"), "$ROOT"),
        );

        // and both rewrite the file the same way after a change
        let es_rom = format!("{base}/es/{name}/roms/sys/a.nes");
        let rs_rom = format!("{base}/rs/{name}/roms/sys/a.nes");
        es.ok("system.setmeta", &[&name, &es_rom, "playcount", "3"]);
        if let Some(file) = find_file(system.get_root_folder(), &rs_rom) {
            file.metadata.borrow_mut().set("playcount", "3");
        }
        let theirs = es.ok("system.update", &[&name]);
        gamelist::update_gamelist(&system);
        gamelist::wait_for_gamelist_writes();
        let path = system.get_gamelist_path(true);
        let ours = fs::read(&path)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        diff.eq(
            format!("updateGamelist of {:?}", String::from_utf8_lossy(&gamelist)),
            theirs
                .iter()
                .map(|s| s.replace(&format!("{base}/es"), "$ROOT"))
                .collect::<Vec<_>>(),
            vec![
                path.replace(&format!("{base}/rs"), "$ROOT"),
                ours.replace(&format!("{base}/rs"), "$ROOT"),
            ],
        );
    }

    deleted_media(&mut es, &mut diff, &base);

    eprintln!("compared {files_seen} files and {gamelist_bytes} bytes of written gamelists");
    diff.finish();
}

/// The porting-notes entry of DELETE GAME's media deviation.
const DELETE_OWNED_MEDIA: &str =
    "app-views ES bugs fixed: DELETE GAME removes media outside the system's folders";

/// DELETE GAME's media (`BasicGameListView::remove`: `removeFile` of each
/// media path): ES removes a media a gamelist places outside the system's
/// folder, MiSTerStation keeps it (documented deviation), and both remove
/// one inside it.
fn deleted_media(es: &mut Harness, diff: &mut Diff, base: &str) {
    let name = "delete";
    for side in ["es", "rs"] {
        let rom = format!("{base}/{side}/{name}/roms/sys");
        fs::create_dir_all(format!("{rom}/images")).unwrap();
        fs::create_dir_all(format!("{base}/{side}/{name}/outside")).unwrap();
        fs::write(format!("{rom}/a.nes"), b"rom").unwrap();
        fs::write(format!("{rom}/b.nes"), b"rom").unwrap();
        fs::write(format!("{rom}/images/b.png"), b"png").unwrap();
        fs::write(format!("{base}/{side}/{name}/outside/a.png"), b"png").unwrap();
        fs::write(
            format!("{rom}/gamelist.xml"),
            "<gameList>\
             <game><path>./a.nes</path><name>A</name><image>./../../outside/a.png</image></game>\
             <game><path>./b.nes</path><name>B</name><image>./images/b.png</image></game>\
             </gameList>",
        )
        .unwrap();
    }
    es.ok(
        "system.create",
        &[
            name,
            "Full Name",
            &format!("{base}/es/{name}/roms/sys"),
            ".nes",
            "nes",
            "nes",
            "x",
        ],
    );
    let env = Rc::new(SystemEnvironmentData {
        start_path: format!("{base}/rs/{name}/roms/sys"),
        search_extensions: vec![".nes".to_owned()],
        launch_command: "x".to_owned(),
        platform_ids: vec![platform_id::get_platform_id("nes")],
        mister: None,
        roots: Vec::new(),
    });
    let system = SystemData::new(name, "Full Name", env, "nes", false);
    let es_dump = es.ok1("system.dump", &[name]);
    let es_images: Vec<&str> = es_dump
        .lines()
        .filter_map(|l| l.trim().strip_prefix("image="))
        .collect();
    assert_eq!(es_images.len(), 2, "ES's dump: {es_dump}");
    for (game, es_image) in ["a", "b"].into_iter().zip(es_images) {
        let rom = format!("{base}/rs/{name}/roms/sys/{game}.nes");
        let file = find_file(system.get_root_folder(), &rom).expect("the game is loaded");
        let image = file.get_image_path();
        diff.eq(
            format!("image path of {game}"),
            es_image.replace(&format!("{base}/es"), "$ROOT"),
            image.replace(&format!("{base}/rs"), "$ROOT"),
        );
        es.ok("fs.removefile", &[es_image]);
        file.delete_owned_file(&image);
        let theirs = es.ok1("fs.exists", &[es_image]);
        let ours = fmt_b(Path::new(&image).exists());
        let deviation = game == "a" && theirs == fmt_b(false) && ours == fmt_b(true);
        diff.eq_or_deviation(
            format!("media of {game} after DELETE GAME"),
            theirs,
            ours,
            deviation,
            DELETE_OWNED_MEDIA,
        );
    }
}

fn catch_sort(
    root: &FileDataRef,
    sort_type: &misterstation::app::file_sorts::SortType,
) -> Result<(), String> {
    es_reference::catch(|| root.sort(sort_type))
}
