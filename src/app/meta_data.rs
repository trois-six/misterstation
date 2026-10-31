//! Port of `es-app/src/MetaData.{h,cpp}`: the metadata declarations of
//! games and folders (`gamelist.xml` tags) and `MetaDataList`, the values
//! of one file.
//!
//! Storage: ES keeps a `std::map<std::string, std::string>` per file. Every
//! list holds exactly the keys of its declaration list (the constructor and
//! `createFromXML` set all of them), so the values are stored here in
//! declaration order, and a value equal to its default borrows the
//! declaration's string instead of allocating: same behavior, a fraction
//! of the memory for thousands of games. A key outside the declarations
//! (ES's `set` accepts any key) is kept in a small side list.

use std::borrow::Cow;
use std::ffi::CString;
use std::sync::LazyLock;

use roxmltree::Node;

use crate::core::utils::xml_writer::Element;
use crate::core::utils::{file_system_util, time_util};

/// `enum MetaDataType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaDataType {
    //generic types
    MdString,
    MdInt,
    MdFloat,
    MdBool,

    //specialized types
    MdMultilineString,
    MdPath,
    MdRating,
    MdDate,
    MdTime, //used for lastplayed
}

use MetaDataType::*;

/// `struct MetaDataDecl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaDataDecl {
    pub key: &'static str,
    pub r#type: MetaDataType,
    pub default_value: String,
    /// if true: ignore in scraping and hide in metadata edits for this key
    pub is_statistic: bool,
    /// displayed as this in editors
    pub display_name: &'static str,
    /// phrase displayed in editors when prompted to enter value (currently only for strings)
    pub display_prompt: &'static str,
}

/// `enum MetaDataListType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaDataListType {
    GameMetadata,
    FolderMetadata,
}

pub use MetaDataListType::{FolderMetadata, GameMetadata};

fn decl(
    key: &'static str,
    r#type: MetaDataType,
    default_value: &str,
    is_statistic: bool,
    display_name: &'static str,
    display_prompt: &'static str,
) -> MetaDataDecl {
    MetaDataDecl {
        key,
        r#type,
        default_value: default_value.to_owned(),
        is_statistic,
        display_name,
        display_prompt,
    }
}

/// `gameDecls` / `gameMDD`.
#[rustfmt::skip]
static GAME_MDD: LazyLock<Vec<MetaDataDecl>> = LazyLock::new(|| {
    vec![
        // key,         type,                   default,            statistic,  name in GuiMetaDataEd,  prompt in GuiMetaDataEd
        decl("name",        MdString,              "",                 false,      "name",                 "enter game name"),
        decl("sortname",    MdString,              "",                 false,      "sortname",             "enter game sort name"),
        decl("desc",        MdMultilineString,     "",                 false,      "description",          "enter description"),
        decl("image",       MdPath,                "",                 false,      "image",                "enter path to image"),
        decl("video",       MdPath,                "",                 false,      "video",                "enter path to video"),
        decl("marquee",     MdPath,                "",                 false,      "marquee",              "enter path to marquee"),
        decl("thumbnail",   MdPath,                "",                 false,      "thumbnail",            "enter path to thumbnail"),
        decl("rating",      MdRating,              "0",                false,      "rating",               "enter rating"),
        decl("releasedate", MdDate,                "not-a-date-time",  false,      "release date",         "enter release date"),
        decl("developer",   MdString,              "unknown",          false,      "developer",            "enter game developer"),
        decl("publisher",   MdString,              "unknown",          false,      "publisher",            "enter game publisher"),
        decl("genre",       MdString,              "unknown",          false,      "genre",                "enter game genre"),
        decl("players",     MdInt,                 "1",                false,      "players",              "enter number of players"),
        decl("favorite",    MdBool,                "false",            false,      "favorite",             "enter favorite off/on"),
        decl("hidden",      MdBool,                "false",            false,      "hidden",               "enter hidden off/on"),
        decl("kidgame",     MdBool,                "false",            false,      "kidgame",              "enter kidgame off/on"),
        decl("playcount",   MdInt,                 "0",                true,       "play count",           "enter number of times played"),
        decl("lastplayed",  MdTime,                "0",                true,       "last played",          "enter last played date"),
    ]
});

/// `blankDate()`.
fn blank_date() -> String {
    // blank date (1970-01-02) is used to render "" (see DateTimeComponent.cpp) for
    // folder metadata when no date is provided (=default case)
    time_util::time_to_string(time_util::blank_date(), "%Y%m%d")
}

/// `folderDecls` / `folderMDD`.
#[rustfmt::skip]
static FOLDER_MDD: LazyLock<Vec<MetaDataDecl>> = LazyLock::new(|| {
    vec![
        decl("name",        MdString,              "",                 false,      "name",                 "enter game name"),
        decl("sortname",    MdString,              "",                 false,      "sortname",             "enter game sort name"),
        decl("desc",        MdMultilineString,     "",                 false,      "description",          "enter description"),
        decl("image",       MdPath,                "",                 false,      "image",                "enter path to image"),
        decl("thumbnail",   MdPath,                "",                 false,      "thumbnail",            "enter path to thumbnail"),
        decl("video",       MdPath,                "",                 false,      "video",                "enter path to video"),
        decl("marquee",     MdPath,                "",                 false,      "marquee",              "enter path to marquee"),
        decl("rating",      MdRating,              "0",                false,      "rating",               "enter rating"),
        decl("releasedate", MdDate,                &blank_date(),      true,       "release date",         "enter release date"),
        decl("developer",   MdString,              "",                 false,      "developer",            "enter game developer"),
        decl("publisher",   MdString,              "",                 false,      "publisher",            "enter game publisher"),
        decl("genre",       MdString,              "",                 false,      "genre",                "enter game genre"),
        decl("players",     MdInt,                 "",                 false,      "players",              "enter number of players"),
    ]
});

/// `getMDDByType`.
pub fn get_mdd_by_type(r#type: MetaDataListType) -> &'static [MetaDataDecl] {
    match r#type {
        GameMetadata => &GAME_MDD,
        FolderMetadata => &FOLDER_MDD,
    }
}

/// `class MetaDataList`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaDataList {
    r#type: MetaDataListType,
    /// `mMap`, in the order of [`get_mdd`](Self::get_mdd).
    values: Box<[Cow<'static, str>]>,
    /// `mMap` entries whose key is not declared (rare: ES's `set` accepts
    /// any key).
    extra: Vec<(String, String)>,
    was_changed: bool,
}

impl MetaDataList {
    /// `createFromXML(type, node, relativeTo)`: `node` is a `<game>` or
    /// `<folder>` element of a gamelist.
    pub fn create_from_xml(
        r#type: MetaDataListType,
        node: Node<'_, '_>,
        relative_to: &str,
    ) -> Self {
        let mut mdl = MetaDataList::new(r#type);

        let mdd = mdl.get_mdd();

        for (i, iter) in mdd.iter().enumerate() {
            if let Some(md) = xml::child(node, iter.key) {
                // if it's a path, resolve relative paths
                let mut value = xml::text(md).to_owned();
                if iter.r#type == MdPath {
                    value =
                        file_system_util::resolve_relative_path(&value, relative_to, true, true);
                }
                mdl.set_index(i, Cow::Owned(value));
            } else {
                mdl.set_index(i, Cow::Borrowed(iter.default_value.as_str()));
            }
        }

        mdl
    }

    /// `appendToXML(parent, ignoreDefaults, relativeTo)`.
    pub fn append_to_xml(&self, parent: &mut Element, ignore_defaults: bool, relative_to: &str) {
        let mdd = self.get_mdd();

        for (mdd_iter, map_iter) in mdd.iter().zip(self.values.iter()) {
            // we have this value!
            // if it's just the default (and we ignore defaults), don't write it
            if ignore_defaults && *map_iter == mdd_iter.default_value {
                continue;
            }

            // try and make paths relative if we can
            let value = if mdd_iter.r#type == MdPath {
                Cow::Owned(file_system_util::create_relative_path(
                    map_iter,
                    relative_to,
                    true,
                    true,
                ))
            } else {
                Cow::Borrowed(map_iter.as_ref())
            };

            // `text().set(value.c_str())`: the value ends at its first NUL
            let value = value.split('\0').next().unwrap_or("");
            parent.append_child(mdd_iter.key).set_text(value);
        }
    }

    /// `MetaDataList(type)`: every declared key with its default.
    pub fn new(r#type: MetaDataListType) -> Self {
        let mdd = get_mdd_by_type(r#type);
        Self {
            r#type,
            values: mdd
                .iter()
                .map(|d| Cow::Borrowed(d.default_value.as_str()))
                .collect(),
            extra: Vec::new(),
            // ES sets every default through set(), which raises the flag;
            // FileData's constructor resets it
            was_changed: true,
        }
    }

    fn index_of(&self, key: &str) -> Option<usize> {
        self.get_mdd().iter().position(|d| d.key == key)
    }

    fn set_index(&mut self, i: usize, value: Cow<'static, str>) {
        // keep defaults borrowed from the declaration
        let decl = &self.get_mdd()[i];
        self.values[i] = if value == decl.default_value {
            Cow::Borrowed(decl.default_value.as_str())
        } else {
            value
        };
        self.was_changed = true;
    }

    /// `set(key, value)`.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.index_of(key) {
            Some(i) => self.set_index(i, Cow::Owned(value)),
            None => {
                match self.extra.iter_mut().find(|(k, _)| k == key) {
                    Some((_, v)) => *v = value,
                    None => self.extra.push((key.to_owned(), value)),
                }
                self.was_changed = true;
            }
        }
    }

    /// `get(key)`.
    ///
    /// Panics, like ES's `mMap.at(key)` throws, when `key` was never set.
    pub fn get(&self, key: &str) -> &str {
        self.get_opt(key)
            .unwrap_or_else(|| panic!("MetaDataList::get: unknown key \"{key}\""))
    }

    /// The value of `key`, `None` when it was never set (where `get`
    /// panics).
    pub fn get_opt(&self, key: &str) -> Option<&str> {
        match self.index_of(key) {
            Some(i) => Some(&self.values[i]),
            None => self
                .extra
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str()),
        }
    }

    /// `getInt(key)`: C `atoi`.
    pub fn get_int(&self, key: &str) -> i32 {
        atoi(self.get(key))
    }

    /// `getFloat(key)`: C `atof` narrowed to `float`.
    pub fn get_float(&self, key: &str) -> f32 {
        atof(self.get(key)) as f32
    }

    /// `wasChanged()`.
    pub fn was_changed(&self) -> bool {
        self.was_changed
    }

    /// `resetChangedFlag()`.
    pub fn reset_changed_flag(&mut self) {
        self.was_changed = false;
    }

    /// `getType()`.
    pub fn get_type(&self) -> MetaDataListType {
        self.r#type
    }

    /// `getMDD()`.
    pub fn get_mdd(&self) -> &'static [MetaDataDecl] {
        get_mdd_by_type(self.r#type)
    }
}

/// C `isspace` in the "C" locale.
fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// C `atoi`: glibc's `(int) strtol(s, NULL, 10)` (leading spaces, sign,
/// decimal digits; `strtol` saturates to the `long` range before the
/// narrowing cast). No allocation (used in sort comparators).
pub fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let negative = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let max = i128::from(libc::c_long::MAX);
    let min = i128::from(libc::c_long::MIN);
    let mut value: i128 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        value = value * 10 + i128::from(b[i] - b'0');
        if value > max + 1 {
            value = max + 1;
        }
        i += 1;
    }
    let value = if negative { -value } else { value }.clamp(min, max);
    value as libc::c_long as i32
}

/// C `strtod`: the value and the number of bytes consumed (0 when no
/// conversion could be performed). Like a C string, `s` ends at its first
/// NUL.
pub fn strtod(s: &str) -> (f64, usize) {
    let b = s.as_bytes();
    let b = &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())];
    let mut stack = [0u8; 64];
    let heap;
    let ptr: *const libc::c_char = if b.len() < stack.len() {
        stack[..b.len()].copy_from_slice(b);
        stack.as_ptr().cast()
    } else {
        heap = CString::new(b).expect("no NUL");
        heap.as_ptr()
    };
    let mut end: *mut libc::c_char = std::ptr::null_mut();
    // SAFETY: `ptr` is a NUL-terminated string that outlives the call.
    let value = unsafe { libc::strtod(ptr, &mut end) };
    // SAFETY: strtod sets `end` inside the string it was given.
    let consumed = unsafe { end.cast_const().offset_from(ptr) };
    (value, usize::try_from(consumed).unwrap_or(0))
}

/// C `atof`.
pub fn atof(s: &str) -> f64 {
    strtod(s).0
}

/// pugixml-style access to a roxmltree tree (what ES's `node.child(name)`
/// and `node.text().get()` see with `parse_default`).
pub(crate) mod xml {
    use roxmltree::Node;

    fn is_pugi_whitespace(s: &str) -> bool {
        s.bytes().all(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
    }

    /// `node.child(name)`: the first child element with this name.
    pub(crate) fn child<'a, 'input>(
        node: Node<'a, 'input>,
        name: &str,
    ) -> Option<Node<'a, 'input>> {
        node.children()
            .find(|c| c.is_element() && c.tag_name().name() == name)
    }

    /// `node.children(name)`.
    pub(crate) fn children<'a, 'input: 'a>(
        node: Node<'a, 'input>,
        name: &'a str,
    ) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
        node.children()
            .filter(move |c| c.is_element() && c.tag_name().name() == name)
    }

    /// `node.text()`: the first text child that pugixml keeps (whitespace
    /// only text is dropped by `parse_default`), if any.
    pub(crate) fn text_node<'a>(node: Node<'a, '_>) -> Option<&'a str> {
        node.children()
            .filter(Node::is_text)
            .filter_map(|c| c.text())
            .find(|t| !is_pugi_whitespace(t))
    }

    /// `node.text().get()`: `""` when there is no text.
    pub(crate) fn text<'a>(node: Node<'a, '_>) -> &'a str {
        text_node(node).unwrap_or("")
    }

    /// `node.child(name).text().get()`.
    pub(crate) fn child_text<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
        child(node, name).map_or("", text)
    }

    /// pugixml's `xml_parse_result::description()` for a roxmltree error.
    pub(crate) fn error_description(error: &roxmltree::Error) -> &'static str {
        use roxmltree::Error as E;
        match error {
            E::UnexpectedCloseTag(..) | E::UnexpectedEntityCloseTag(_) | E::UnclosedRootNode => {
                "Start-end tags mismatch"
            }
            E::NoRootNode => "No document element found",
            E::InvalidAttributeValue(_) | E::DuplicatedAttribute(..) => {
                "Error parsing element attribute"
            }
            E::InvalidComment(_) => "Error parsing comment",
            E::InvalidCharacterData(_) => "Error parsing PCDATA section",
            E::UnexpectedDeclaration(_) => {
                "Error parsing document declaration/processing instruction"
            }
            E::DtdDetected | E::InvalidExternalID(_) | E::EntityReferenceLoop(_) => {
                "Error parsing document type declaration"
            }
            _ => "Error parsing start element tag",
        }
    }

    /// `doc.load_file(path)` then `f` on the document's top-level nodes;
    /// the error is pugixml's description of what failed.
    pub(crate) fn load_file<R>(
        path: &str,
        f: impl FnOnce(Node<'_, '_>) -> R,
    ) -> Result<R, &'static str> {
        let text = match std::fs::read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(s) => s,
                Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err("File was not found");
            }
            Err(_) => return Err("Error reading from file/stream"),
        };
        // pugixml fails documents without any element
        let parsed = crate::core::utils::xml_writer::parse_with(&text, |doc| {
            doc.children()
                .any(|c| c.is_element())
                .then(|| f(doc))
                .ok_or("No document element found")
        });
        parsed.map_err(|_| {
            // error path only: parse again to get the error kind
            let options = roxmltree::ParsingOptions {
                allow_dtd: true,
                ..roxmltree::ParsingOptions::default()
            };
            match roxmltree::Document::parse_with_options(&text, options) {
                Err(e) => error_description(&e),
                Ok(_) => "Error parsing start element tag",
            }
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::xml_writer::Document;

    #[test]
    fn declarations() {
        let game = get_mdd_by_type(GameMetadata);
        let keys: Vec<_> = game.iter().map(|d| d.key).collect();
        assert_eq!(
            keys,
            [
                "name",
                "sortname",
                "desc",
                "image",
                "video",
                "marquee",
                "thumbnail",
                "rating",
                "releasedate",
                "developer",
                "publisher",
                "genre",
                "players",
                "favorite",
                "hidden",
                "kidgame",
                "playcount",
                "lastplayed"
            ]
        );
        assert_eq!(game[8].default_value, "not-a-date-time");
        assert_eq!(game[9].default_value, "unknown");
        assert!(game[16].is_statistic && game[17].is_statistic);
        assert_eq!(game[17].r#type, MdTime);

        let folder = get_mdd_by_type(FolderMetadata);
        let keys: Vec<_> = folder.iter().map(|d| d.key).collect();
        // ES quirk: image, thumbnail, video, marquee order differs from games
        assert_eq!(
            keys,
            [
                "name",
                "sortname",
                "desc",
                "image",
                "thumbnail",
                "video",
                "marquee",
                "rating",
                "releasedate",
                "developer",
                "publisher",
                "genre",
                "players"
            ]
        );
        assert_eq!(folder[8].default_value, "19700102");
        assert!(folder[8].is_statistic);
        assert_eq!(folder[12].default_value, "");
    }

    #[test]
    fn defaults_and_changed_flag() {
        let mut md = MetaDataList::new(GameMetadata);
        assert!(md.was_changed());
        md.reset_changed_flag();
        assert_eq!(md.get("developer"), "unknown");
        assert_eq!(md.get_int("players"), 1);
        assert_eq!(md.get_float("rating"), 0.0);
        assert!(!md.was_changed());
        md.set("rating", "0.75");
        assert!(md.was_changed());
        assert_eq!(md.get_float("rating"), 0.75);
        assert_eq!(md.get_type(), GameMetadata);

        // undeclared keys are kept like std::map entries
        md.set("custom", "x");
        assert_eq!(md.get("custom"), "x");
        md.set("custom", "y");
        assert_eq!(md.get("custom"), "y");
    }

    #[test]
    #[should_panic(expected = "unknown key")]
    fn get_unknown_key_panics() {
        MetaDataList::new(FolderMetadata).get("playcount");
    }

    #[test]
    fn c_conversions() {
        assert_eq!(atoi("  42abc"), 42);
        assert_eq!(atoi("-7"), -7);
        assert_eq!(atoi("+3"), 3);
        assert_eq!(atoi(""), 0);
        assert_eq!(atoi("x1"), 0);
        assert_eq!(atoi("1-4"), 1);
        assert_eq!(atof("0.5"), 0.5);
        assert_eq!(atof(" 1e1x"), 10.0);
        assert_eq!(atof("abc"), 0.0);
        assert_eq!(strtod("abc").1, 0);
        assert_eq!(strtod("0.8 stars"), (0.8, 3));
        let long = format!("{}1", "0".repeat(100));
        assert_eq!(atof(&long), 1.0);
    }

    #[test]
    fn create_from_xml_and_append() {
        let xml = "<gameList><game><path>./a.sfc</path><name>A</name>\
                   <image>./images/a.png</image><developer>unknown</developer>\
                   <rating>0.6</rating><thumbnail>  </thumbnail><unknowntag>z</unknowntag>\
                   </game></gameList>";
        let doc = roxmltree::Document::parse(xml).unwrap();
        let game = doc.root_element().first_element_child().unwrap();
        let md = MetaDataList::create_from_xml(GameMetadata, game, "/roms/snes");
        assert_eq!(md.get("name"), "A");
        assert_eq!(md.get("image"), "/roms/snes/images/a.png");
        // whitespace-only text is dropped like pugixml does
        assert_eq!(md.get("thumbnail"), "");
        assert_eq!(md.get("publisher"), "unknown");
        assert_eq!(md.get("rating"), "0.6");

        let mut out = Document::new();
        let node = out.append_child("game");
        md.append_to_xml(node, true, "/roms/snes");
        assert_eq!(
            out.save(),
            "<?xml version=\"1.0\"?>\n<game>\n\t<name>A</name>\n\
             \t<image>./images/a.png</image>\n\t<rating>0.6</rating>\n</game>\n"
        );

        let mut out = Document::new();
        let node = out.append_child("folder");
        MetaDataList::new(FolderMetadata).append_to_xml(node, false, "/roms");
        let saved = out.save();
        assert!(saved.contains("\t<releasedate>19700102</releasedate>\n"));
        assert!(saved.contains("\t<name></name>\n"));
    }

    #[test]
    fn path_outside_root_uses_home() {
        let _home = file_system_util::test_home_lock();
        file_system_util::set_home_path("/home/pi");
        let mut md = MetaDataList::new(GameMetadata);
        md.set("image", "/home/pi/media/x.png");
        md.set("video", "/elsewhere/v.mp4");
        let mut out = Document::new();
        let node = out.append_child("game");
        md.append_to_xml(node, true, "/roms/nes");
        let node = out.child("game").unwrap();
        assert_eq!(node.child_text("image"), "~/media/x.png");
        assert_eq!(node.child_text("video"), "/elsewhere/v.mp4");
    }
}
