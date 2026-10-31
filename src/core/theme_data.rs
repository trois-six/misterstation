//! Port of `es-core/src/ThemeData.{h,cpp}`.
//!
//! A theme is loaded once per system ([`ThemeData::load_file`]) and then
//! shared as `Rc<ThemeData>` (ES's `std::shared_ptr<ThemeData>`) by every
//! view and component that applies it.
//!
//! Representation choices (same behavior, less memory than ES's maps):
//! * property names and element types are the `&'static str` keys of
//!   [`ELEMENT_MAP`] (ES copies them into `std::string`s): every property
//!   or element type ES accepts is in that table, so no allocation is needed;
//! * an element's properties, a view's elements and the theme's views are
//!   small insertion-ordered vectors searched linearly instead of
//!   `std::map`s (a few dozen entries at most). A view's elements are kept in
//!   ES's `orderedKeys` order, which is exactly the order ES inserts them in
//!   `elements`;
//! * XML is walked directly on the `roxmltree` tree, filtered like pugixml's
//!   `parse_default` (no comments, no whitespace-only text).
//!
//! `makeExtras` creates components (`ImageComponent`, `TextComponent`) that
//! live in later porting waves: they register a factory with
//! [`register_extra_factory`] (see that function).

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Display, Write as _};
use std::rc::Rc;

use roxmltree::Node;

use super::gui_component::ComponentRef;
use super::math::{Vec2, Vec4};
use super::settings;
use super::utils::file_system_util as fs;
use super::utils::string_util;
use super::utils::xml_writer;

/// `namespace ThemeFlags`.
pub mod theme_flags {
    pub const PATH: u32 = 1;
    pub const POSITION: u32 = 2;
    pub const SIZE: u32 = 4;
    pub const ORIGIN: u32 = 8;
    pub const COLOR: u32 = 16;
    pub const FONT_PATH: u32 = 32;
    pub const FONT_SIZE: u32 = 64;
    pub const SOUND: u32 = 128;
    pub const ALIGNMENT: u32 = 256;
    pub const TEXT: u32 = 512;
    pub const FORCE_UPPERCASE: u32 = 1024;
    pub const LINE_SPACING: u32 = 2048;
    pub const DELAY: u32 = 4096;
    pub const Z_INDEX: u32 = 8192;
    pub const ROTATION: u32 = 16384;
    pub const VISIBLE: u32 = 32768;
    pub const ALL: u32 = 0xFFFF_FFFF;
}

// ThemeException ---------------------------------------------------------

/// `class ThemeException`: the message is built by appending pieces, like
/// ES's `operator<<`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeException {
    pub msg: String,
}

impl ThemeException {
    pub fn new() -> Self {
        Self::default()
    }

    /// `what()`.
    pub fn what(&self) -> &str {
        &self.msg
    }

    /// `operator<<`, in place.
    pub fn append(&mut self, append_msg: impl Display) -> &mut Self {
        let _ = write!(self.msg, "{append_msg}");
        self
    }

    /// `operator<<` on a value, for `throw error << a << b`.
    #[must_use]
    pub fn with(mut self, append_msg: impl Display) -> Self {
        self.append(append_msg);
        self
    }

    /// `setFiles`.
    pub fn set_files(&mut self, deque: &[String]) {
        // ES dereferences deque.front() unconditionally; it is never empty
        let Some((front, rest)) = deque.split_first() else {
            return;
        };
        self.append("from theme \"").append(front).append("\"\n");
        for it in rest {
            self.append("  (from included file \"")
                .append(it)
                .append("\")\n");
        }
        self.append("    ");
    }

    /// `ThemeException error; error.setFiles(paths);`.
    fn from_files(deque: &[String]) -> Self {
        let mut e = Self::new();
        e.set_files(deque);
        e
    }
}

impl Display for ThemeException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for ThemeException {}

// ThemeSet ---------------------------------------------------------------

/// `struct ThemeSet`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeSet {
    pub path: String,
}

impl ThemeSet {
    /// `getName`: the stem of the folder (`"my.theme"` gives `"my"`).
    pub fn get_name(&self) -> String {
        fs::get_stem(&self.path)
    }

    /// `getThemePath`.
    pub fn get_theme_path(&self, system: &str) -> String {
        format!("{}/{system}/theme.xml", self.path)
    }
}

// ThemeElement -----------------------------------------------------------

/// `ThemeData::ThemeElement::Property`: every typed slot ES keeps. An
/// assignment only writes its own slot (a `Vec4` also writes `v`), so a
/// property re-parsed with another type keeps its old slots, like ES.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Property {
    pub r: Vec4,
    pub v: Vec2,
    pub s: String,
    pub i: u32,
    pub f: f32,
    pub b: bool,
}

/// A value assigned to a [`Property`] (`Property::operator=` overloads).
enum PropertyValue {
    Rect(Vec4),
    Pair(Vec2),
    String(String),
    UInt(u32),
    Float(f32),
    Bool(bool),
}

impl Property {
    fn assign(&mut self, value: PropertyValue) {
        match value {
            PropertyValue::Rect(value) => {
                self.r = value;
                self.v = Vec2::new(value.x, value.y);
            }
            PropertyValue::Pair(value) => self.v = value,
            PropertyValue::String(value) => self.s = value,
            PropertyValue::UInt(value) => self.i = value,
            PropertyValue::Float(value) => self.f = value,
            PropertyValue::Bool(value) => self.b = value,
        }
    }
}

/// `ThemeData::ThemeElement`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThemeElement {
    pub extra: bool,
    /// The element type (`"image"`, `"text"`, ...): a key of
    /// [`ELEMENT_MAP`].
    pub r#type: &'static str,
    /// `properties`, in insertion order (ES: a `std::map`; only looked up).
    properties: Vec<(&'static str, Property)>,
}

impl ThemeElement {
    /// `has`.
    pub fn has(&self, prop: &str) -> bool {
        self.get_property(prop).is_some()
    }

    /// `properties.find(prop)`.
    pub fn get_property(&self, prop: &str) -> Option<&Property> {
        self.properties
            .iter()
            .find(|(name, _)| *name == prop)
            .map(|(_, p)| p)
    }

    /// `properties`: every parsed property with its name.
    pub fn properties(&self) -> impl Iterator<Item = (&'static str, &Property)> {
        self.properties.iter().map(|(name, p)| (*name, p))
    }

    /// `properties.at(prop)`: like ES (`std::out_of_range`), asking for a
    /// property that is not there is a bug of the caller (check
    /// [`has`](Self::has) first).
    fn at(&self, prop: &str) -> &Property {
        self.get_property(prop)
            .unwrap_or_else(|| panic!("ThemeElement::get: no property \"{prop}\""))
    }

    /// `get<Vector2f>`.
    pub fn get_vec2(&self, prop: &str) -> Vec2 {
        self.at(prop).v
    }

    /// `get<Vector4f>`.
    pub fn get_vec4(&self, prop: &str) -> Vec4 {
        self.at(prop).r
    }

    /// `get<std::string>`.
    pub fn get_string(&self, prop: &str) -> &str {
        &self.at(prop).s
    }

    /// `get<unsigned int>`.
    pub fn get_uint(&self, prop: &str) -> u32 {
        self.at(prop).i
    }

    /// `get<float>`.
    pub fn get_float(&self, prop: &str) -> f32 {
        self.at(prop).f
    }

    /// `get<bool>`.
    pub fn get_bool(&self, prop: &str) -> bool {
        self.at(prop).b
    }

    /// `element.properties[name] = value`.
    fn set(&mut self, name: &'static str, value: PropertyValue) {
        let index = match self.properties.iter().position(|(n, _)| *n == name) {
            Some(index) => index,
            None => {
                self.properties.push((name, Property::default()));
                self.properties.len() - 1
            }
        };
        self.properties[index].1.assign(value);
    }
}

/// `ThemeData::ThemeView`: `elements` and `orderedKeys` in one vector (the
/// keys of `elements` are exactly `orderedKeys`, in that order).
#[derive(Debug, Clone, Default)]
struct ThemeView {
    elements: Vec<(String, ThemeElement)>,
}

impl ThemeView {
    fn find(&self, key: &str) -> Option<&ThemeElement> {
        self.elements.iter().find(|(k, _)| k == key).map(|(_, e)| e)
    }

    /// `elements.insert({key, ThemeElement()}).first` + `orderedKeys`
    /// update: index of the (existing or new) element.
    fn insert(&mut self, key: &str) -> usize {
        match self.elements.iter().position(|(k, _)| k == key) {
            Some(index) => index,
            None => {
                self.elements
                    .push((key.to_owned(), ThemeElement::default()));
                self.elements.len() - 1
            }
        }
    }
}

// Element map ------------------------------------------------------------

/// `ThemeData::ElementPropertyType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementPropertyType {
    ResolutionRect,
    ResolutionPair,
    ResolutionFloat,
    NormalizedRect,
    NormalizedPair,
    Path,
    String,
    Color,
    Float,
    Boolean,
}

use ElementPropertyType::{
    Boolean as BOOLEAN, Color as COLOR, Float as FLOAT, NormalizedPair as NORMALIZED_PAIR,
    Path as PATH, ResolutionFloat as RESOLUTION_FLOAT, ResolutionPair as RESOLUTION_PAIR,
    ResolutionRect as RESOLUTION_RECT, String as STRING,
};

/// The properties of an element type.
pub type PropertyTypeMap = &'static [(&'static str, ElementPropertyType)];

/// `ThemeData::sSupportedViews`.
pub const SUPPORTED_VIEWS: &[&str] = &["system", "basic", "detailed", "grid", "video"];

/// `ThemeData::sSupportedFeatures`.
pub const SUPPORTED_FEATURES: &[&str] = &["video", "carousel", "z-index", "visible"];

/// `ThemeData::sElementMap`.
pub const ELEMENT_MAP: &[(&str, PropertyTypeMap)] = &[
    (
        "image",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("maxSize", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("path", PATH),
            ("default", PATH),
            ("tile", BOOLEAN),
            ("color", COLOR),
            ("colorEnd", COLOR),
            ("gradientType", STRING),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "imagegrid",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("margin", RESOLUTION_PAIR),
            ("padding", RESOLUTION_RECT),
            ("autoLayout", NORMALIZED_PAIR),
            ("autoLayoutSelectedZoom", FLOAT),
            ("gameImage", PATH),
            ("folderImage", PATH),
            ("imageSource", STRING),
            ("scrollDirection", STRING),
            ("centerSelection", BOOLEAN),
            ("scrollLoop", BOOLEAN),
            ("animate", BOOLEAN),
            ("zIndex", FLOAT),
            ("scrollSound", PATH),
        ],
    ),
    (
        "gridtile",
        &[
            ("size", RESOLUTION_PAIR),
            ("padding", RESOLUTION_PAIR),
            ("imageColor", COLOR),
            ("backgroundImage", PATH),
            ("backgroundCornerSize", RESOLUTION_PAIR),
            ("backgroundColor", COLOR),
            ("backgroundCenterColor", COLOR),
            ("backgroundEdgeColor", COLOR),
        ],
    ),
    (
        "text",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("text", STRING),
            ("backgroundColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("color", COLOR),
            ("alignment", STRING),
            ("forceUppercase", BOOLEAN),
            ("lineSpacing", FLOAT),
            ("value", STRING),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "textlist",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("selectorHeight", RESOLUTION_FLOAT),
            ("selectorOffsetY", RESOLUTION_FLOAT),
            ("selectorColor", COLOR),
            ("selectorColorEnd", COLOR),
            ("selectorGradientType", STRING),
            ("selectorImagePath", PATH),
            ("selectorImageTile", BOOLEAN),
            ("selectedColor", COLOR),
            ("primaryColor", COLOR),
            ("secondaryColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("scrollSound", PATH),
            ("alignment", STRING),
            ("horizontalMargin", RESOLUTION_FLOAT),
            ("forceUppercase", BOOLEAN),
            ("lineSpacing", FLOAT),
            ("favoriteIconPath", PATH),
            ("favoriteIconColor", COLOR),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "container",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "ninepatch",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("path", PATH),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "datetime",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("backgroundColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("color", COLOR),
            ("alignment", STRING),
            ("forceUppercase", BOOLEAN),
            ("lineSpacing", FLOAT),
            ("value", STRING),
            ("format", STRING),
            ("displayRelative", BOOLEAN),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "rating",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("color", COLOR),
            ("filledPath", PATH),
            ("unfilledPath", PATH),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    ("sound", &[("path", PATH)]),
    (
        "helpsystem",
        &[
            ("pos", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("textColor", COLOR),
            ("iconColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
        ],
    ),
    (
        "video",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("maxSize", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("default", PATH),
            ("delay", FLOAT),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            ("showSnapshotNoVideo", BOOLEAN),
            ("showSnapshotDelay", BOOLEAN),
        ],
    ),
    (
        "carousel",
        &[
            ("type", STRING),
            ("size", RESOLUTION_PAIR),
            ("pos", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("color", COLOR),
            ("colorEnd", COLOR),
            ("gradientType", STRING),
            ("logoScale", FLOAT),
            ("logoRotation", FLOAT),
            ("logoRotationOrigin", NORMALIZED_PAIR),
            ("logoSize", NORMALIZED_PAIR),
            ("logoAlignment", STRING),
            ("maxLogoCount", FLOAT),
            ("zIndex", FLOAT),
            ("scrollSound", PATH),
        ],
    ),
];

pub const MINIMUM_THEME_FORMAT_VERSION: i32 = 3;
pub const CURRENT_THEME_FORMAT_VERSION: i32 = 6;

/// `sElementMap.find(name)`.
fn find_element_type(name: &str) -> Option<(&'static str, PropertyTypeMap)> {
    ELEMENT_MAP.iter().copied().find(|(t, _)| *t == name)
}

// helpers ----------------------------------------------------------------

/// `std::ostream << float` (default precision 6, `%g`).
fn ostream_float(value: f32) -> String {
    let mut buf = [0u8; 64];
    // SAFETY: the buffer is writable for its length and the format string
    // takes exactly one double.
    let len = unsafe {
        libc::snprintf(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%g".as_ptr(),
            f64::from(value),
        )
    };
    let len = usize::try_from(len).unwrap_or(0).min(buf.len() - 1);
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// `(float)atof(s)` / `(float)strtod(s, 0)`.
fn atof(s: &str) -> f32 {
    xml_writer::as_double(s) as f32
}

/// `std::stringstream(str) >> std::hex >> unsigned int` (libstdc++
/// `num_get`): leading white space, optional sign, optional `0x`, hex
/// digits; `0` when nothing is read, `UINT_MAX` on overflow, a `-` negates
/// (modulo 2^32).
fn stream_hex_u32(s: &str) -> u32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let negative = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    if b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'x' | b'X')) {
        i += 2;
    }
    let mut val: u64 = 0;
    let mut overflow = false;
    while let Some(d) = b.get(i).and_then(|&c| char::from(c).to_digit(16)) {
        val = val * 16 + u64::from(d);
        if val > u64::from(u32::MAX) {
            overflow = true;
            val = u64::from(u32::MAX);
        }
        i += 1;
    }
    if overflow {
        return u32::MAX;
    }
    let val = val as u32;
    if negative { val.wrapping_neg() } else { val }
}

/// `getHexColor`.
///
/// ES quirk: the exception thrown here has no `setFiles` context, so the
/// message is only the color error.
fn get_hex_color(str: &str) -> Result<u32, ThemeException> {
    let error = ThemeException::new();

    // strlen: a pugixml string ends at its first NUL
    let str = str.split('\0').next().unwrap_or("");
    let len = str.len();
    if len != 6 && len != 8 {
        return Err(error
            .with("Invalid color (bad length, \"")
            .with(str)
            .with("\" - must be 6 or 8)"));
    }

    let mut val = stream_hex_u32(str);

    if len == 6 {
        val = (val << 8) | 0xFF;
    }

    Ok(val)
}

/// pugixml's `parse_default` drops whitespace-only PCDATA.
fn is_pugi_whitespace(text: &str) -> bool {
    text.bytes()
        .all(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
}

/// The children pugixml keeps with `parse_default`: elements and text that
/// is not only white space (comments and processing instructions are not
/// kept).
fn pugi_children<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(|c| c.is_element() || (c.is_text() && !is_pugi_whitespace(c.text().unwrap_or(""))))
}

/// `node.child(name)`.
fn pugi_child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|c| c.is_element() && pugi_name(*c) == name)
}

/// `node.children(name)` (`child(name)` + `next_sibling(name)`).
fn pugi_children_named<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |c| c.is_element() && pugi_name(*c) == name)
}

/// `node.name()`: the qualified name of an element, `""` for text.
fn pugi_name<'input>(node: Node<'_, 'input>) -> &'input str {
    if !node.is_element() {
        return "";
    }
    let tag = node.tag_name();
    if tag.namespace().is_none() {
        return tag.name();
    }
    // prefixed name: take it from the source text
    let input = node.document().input_text();
    let s = &input[node.range()];
    let s = s.get(1..).unwrap_or("");
    let end = s
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(s.len());
    &s[..end]
}

/// `node.text()`: the node itself if it is text, else its first kept text
/// child; `None` when there is none (`as_string()` then gives `""`).
fn pugi_text<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    if node.is_text() {
        return node.text();
    }
    node.children()
        .filter(Node::is_text)
        .filter_map(|c| c.text())
        .find(|t| !is_pugi_whitespace(t))
}

/// pugixml's `xml_parse_result::description()` for a roxmltree error.
fn pugi_error_description(error: &roxmltree::Error) -> &'static str {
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
        E::UnexpectedDeclaration(_) => "Error parsing document declaration/processing instruction",
        E::DtdDetected | E::InvalidExternalID(_) | E::EntityReferenceLoop(_) => {
            "Error parsing document type declaration"
        }
        _ => "Error parsing start element tag",
    }
}

/// `xml_document::load_file` + traversal of its children with `f`: the
/// error is pugixml's description of what failed.
fn load_xml_file<R>(path: &str, f: impl FnOnce(Node<'_, '_>) -> R) -> Result<R, &'static str> {
    let text = match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("File was not found"),
        Err(_) => return Err("Error reading from file/stream"),
    };
    // pugixml fails documents without any element
    let parsed = xml_writer::parse_with(&text, |doc| {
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
            Err(e) => pugi_error_description(&e),
            Ok(_) => "Error parsing start element tag",
        }
    })?
}

/// `ResourceManager::getResourcePath`.
// TODO(follow-up): call ResourceManager once es-core/src/resources is ported.
fn get_resource_path(path: &str) -> Option<String> {
    // check if this is a resource file
    let rest = path.strip_prefix(":/")?;

    // check in homepath
    let test = format!("{}/.emulationstation/resources/{rest}", fs::get_home_path());
    if fs::exists(&test) {
        return Some(test);
    }

    // check in exepath
    let test = format!("{}/resources/{rest}", fs::get_exe_path());
    if fs::exists(&test) {
        return Some(test);
    }

    // check in cwd
    let test = format!("{}/resources/{rest}", fs::get_cwd_path());
    if fs::exists(&test) {
        return Some(test);
    }

    // not a resource, return unmodified path
    None
}

/// `ResourceManager::fileExists`.
fn resource_file_exists(path: &str) -> bool {
    //if it exists as a resource file, return true
    if get_resource_path(path).is_some() {
        return true;
    }

    fs::exists(path)
}

/// `{ " \t\r\n," }` tokenizer of view and element names (ES's
/// `find_first_not_of` / `find_first_of` loop).
fn split_names(name_attr: &str) -> impl Iterator<Item = &str> {
    name_attr
        .split([' ', '\t', '\r', '\n', ','])
        .filter(|s| !s.is_empty())
}

// makeExtras registry ----------------------------------------------------

/// Creates the component of an `extra` theme element (`new ImageComponent(
/// window)` in ES's `makeExtras`).
pub type ExtraFactory = fn() -> ComponentRef;

thread_local! {
    static EXTRA_FACTORIES: RefCell<Vec<(&'static str, ExtraFactory)>> =
        const { RefCell::new(Vec::new()) };
}

/// Registers the component created by [`ThemeData::make_extras`] for an
/// element type. ES's `makeExtras` only creates `"image"`
/// (`ImageComponent`) and `"text"` (`TextComponent`) elements; the modules
/// porting those components register them at startup. Registering a type
/// again replaces its factory.
pub fn register_extra_factory(element_type: &'static str, factory: ExtraFactory) {
    EXTRA_FACTORIES.with(|f| {
        let mut f = f.borrow_mut();
        match f.iter_mut().find(|(t, _)| *t == element_type) {
            Some(entry) => entry.1 = factory,
            None => f.push((element_type, factory)),
        }
    });
}

fn extra_factory(element_type: &str) -> Option<ExtraFactory> {
    EXTRA_FACTORIES.with(|f| {
        f.borrow()
            .iter()
            .find(|(t, _)| *t == element_type)
            .map(|(_, factory)| *factory)
    })
}

// ThemeData --------------------------------------------------------------

/// `class ThemeData`.
#[derive(Debug, Clone)]
pub struct ThemeData {
    paths: Vec<String>,
    version: f32,
    resolution: Vec2,
    /// `mViews` (keys from [`SUPPORTED_VIEWS`]).
    views: Vec<(&'static str, ThemeView)>,
    variables: HashMap<String, String>,
}

impl Default for ThemeData {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeData {
    pub fn new() -> Self {
        Self {
            paths: Vec::new(),
            version: 0.0,
            resolution: Vec2::new(1.0, 1.0),
            views: Vec::new(),
            variables: HashMap::new(),
        }
    }

    fn find_view(&self, view: &str) -> Option<&ThemeView> {
        self.views.iter().find(|(k, _)| *k == view).map(|(_, v)| v)
    }

    /// `resolvePlaceholders`: replaces each `${name}` by the variable's value.
    ///
    /// ES quirk: `mVariables[name]` inserts an empty value for an undefined
    /// variable, so a later definition of that variable is ignored (variables
    /// are inserted without overwriting).
    fn resolve_placeholders(&mut self, in_str: &str) -> String {
        let mut out = String::new();
        let mut rest = in_str;
        loop {
            let variable_begin = rest.find("${");
            let variable_end =
                variable_begin.and_then(|begin| rest[begin..].find('}').map(|e| begin + e));

            let (Some(variable_begin), Some(variable_end)) = (variable_begin, variable_end) else {
                out.push_str(rest);
                return out;
            };

            let prefix = &rest[..variable_begin];
            let replace = &rest[variable_begin + 2..variable_end];

            out.push_str(prefix);
            match self.variables.get(replace) {
                Some(value) => out.push_str(value),
                None => {
                    self.variables.insert(replace.to_owned(), String::new());
                }
            }
            rest = &rest[variable_end + 1..];
        }
    }

    /// `loadFile`.
    pub fn load_file(
        &mut self,
        sys_data_map: &BTreeMap<String, String>,
        path: &str,
    ) -> Result<(), ThemeException> {
        self.paths.push(path.to_owned());

        let error = ThemeException::from_files(&self.paths);

        if !fs::exists(path) {
            return Err(error.with("File does not exist!"));
        }

        self.version = 0.0;
        self.resolution = Vec2::new(1.0, 1.0);
        self.views.clear();
        self.variables.clear();

        for (k, v) in sys_data_map {
            self.variables.entry(k.clone()).or_insert_with(|| v.clone());
        }

        match load_xml_file(path, |doc| self.load_root(doc, &error)) {
            Ok(result) => result,
            Err(description) => Err(error.with("XML parsing error: \n    ").with(description)),
        }
    }

    /// The part of `loadFile` working on the parsed document.
    fn load_root(
        &mut self,
        doc: Node<'_, '_>,
        error: &ThemeException,
    ) -> Result<(), ThemeException> {
        let Some(root) = pugi_child(doc, "theme") else {
            return Err(error.clone().with("Missing <theme> tag!"));
        };

        // parse version
        self.version = match pugi_child(root, "formatVersion").and_then(pugi_text) {
            Some(text) => xml_writer::as_float(text),
            None => -404.0,
        };
        if self.version == -404.0 {
            return Err(error
                .clone()
                .with("<formatVersion> tag missing!\n   It's either out of date or you need to add <formatVersion>")
                .with(CURRENT_THEME_FORMAT_VERSION)
                .with("</formatVersion> inside your <theme> tag."));
        }

        if self.version < MINIMUM_THEME_FORMAT_VERSION as f32 {
            return Err(error
                .clone()
                .with("Theme uses format version ")
                .with(ostream_float(self.version))
                .with(". Minimum supported version is ")
                .with(MINIMUM_THEME_FORMAT_VERSION)
                .with("."));
        }

        // parse resolution
        let resolution = pugi_child(root, "resolution")
            .and_then(pugi_text)
            .unwrap_or("");

        if !resolution.is_empty() {
            if let Some(divider) = resolution.find(' ') {
                let w = &resolution[..divider];
                let h = &resolution[divider..];

                self.resolution.x = atof(w);
                self.resolution.y = atof(h);
            }
        }

        self.parse_variables(root)?;
        self.parse_includes(root)?;
        self.parse_views(root)?;
        self.parse_features(root)
    }

    /// `parseIncludes`.
    ///
    /// ES quirk: the `error` of this function accumulates a
    /// `from included file "..."` line for every include processed, so an
    /// error about a later include also lists the earlier ones. A theme
    /// that includes itself recurses until the stack overflows, like ES.
    fn parse_includes(&mut self, root: Node<'_, '_>) -> Result<(), ThemeException> {
        let mut error = ThemeException::from_files(&self.paths);

        for node in pugi_children_named(root, "include") {
            let rel_path = self.resolve_placeholders(pugi_text(node).unwrap_or(""));
            let back = self.paths.last().map_or("", String::as_str);
            let path = fs::resolve_relative_path(&rel_path, back, true, false);
            if !resource_file_exists(&path) {
                return Err(error
                    .with("Included file \"")
                    .with(&rel_path)
                    .with("\" not found! (resolved to \"")
                    .with(&path)
                    .with("\")"));
            }

            error
                .append("    from included file \"")
                .append(&rel_path)
                .append("\":\n    ");

            self.paths.push(path.clone());

            let result = load_xml_file(&path, |include_doc| {
                let Some(theme) = pugi_child(include_doc, "theme") else {
                    return Err(error.clone().with("Missing <theme> tag!"));
                };

                self.parse_variables(theme)?;
                self.parse_includes(theme)?;
                self.parse_views(theme)?;
                self.parse_features(theme)
            });
            match result {
                Ok(result) => result?,
                Err(description) => {
                    return Err(error.with("Error parsing file: \n    ").with(description));
                }
            }

            self.paths.pop();
        }

        Ok(())
    }

    /// `parseFeatures`.
    fn parse_features(&mut self, root: Node<'_, '_>) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        for node in pugi_children_named(root, "feature") {
            let Some(supported_attr) = node.attribute("supported") else {
                return Err(error.with("Feature missing \"supported\" attribute!"));
            };

            if SUPPORTED_FEATURES.contains(&supported_attr) {
                self.parse_views(node)?;
            }
        }

        Ok(())
    }

    /// `parseVariables`.
    fn parse_variables(&mut self, root: Node<'_, '_>) -> Result<(), ThemeException> {
        let Some(variables) = pugi_child(root, "variables") else {
            return Ok(());
        };

        for it in pugi_children(variables) {
            let key = pugi_name(it);
            let val = self.resolve_placeholders(pugi_text(it).unwrap_or(""));

            if !val.is_empty() && !self.variables.contains_key(key) {
                self.variables.insert(key.to_owned(), val);
            }
        }

        Ok(())
    }

    /// `parseViews`.
    fn parse_views(&mut self, root: Node<'_, '_>) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        // parse views
        for node in pugi_children_named(root, "view") {
            let Some(name_attr) = node.attribute("name") else {
                return Err(error.with("View missing \"name\" attribute!"));
            };

            for view_key in split_names(name_attr) {
                if let Some(&view_key) = SUPPORTED_VIEWS.iter().find(|v| **v == view_key) {
                    let index = match self.views.iter().position(|(k, _)| *k == view_key) {
                        Some(index) => index,
                        None => {
                            self.views.push((view_key, ThemeView::default()));
                            self.views.len() - 1
                        }
                    };
                    let mut view = std::mem::take(&mut self.views[index].1);
                    let result = self.parse_view(node, &mut view);
                    self.views[index].1 = view;
                    result?;
                }
            }
        }

        Ok(())
    }

    /// `parseView`.
    fn parse_view(
        &mut self,
        root: Node<'_, '_>,
        view: &mut ThemeView,
    ) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        for node in pugi_children(root) {
            let Some(name_attr) = node.attribute("name") else {
                return Err(error
                    .with("Element of type \"")
                    .with(pugi_name(node))
                    .with("\" missing \"name\" attribute!"));
            };

            let Some((elem_type, type_map)) = find_element_type(pugi_name(node)) else {
                return Err(error
                    .with("Unknown element of type \"")
                    .with(pugi_name(node))
                    .with("\"!"));
            };

            for elem_key in split_names(name_attr) {
                let index = view.insert(elem_key);
                let element = &mut view.elements[index].1;
                self.parse_element(node, elem_type, type_map, element)?;
            }
        }

        Ok(())
    }

    /// `parseElement`.
    fn parse_element(
        &mut self,
        root: Node<'_, '_>,
        root_name: &'static str,
        type_map: PropertyTypeMap,
        element: &mut ThemeElement,
    ) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        element.r#type = root_name;
        element.extra = xml_writer::as_bool(root.attribute("extra").unwrap_or(""));

        for node in pugi_children(root) {
            let node_name = pugi_name(node);
            let Some(&(name, property_type)) = type_map.iter().find(|(n, _)| *n == node_name)
            else {
                return Err(error
                    .with("Unknown property type \"")
                    .with(node_name)
                    .with("\" (for element of type ")
                    .with(root_name)
                    .with(")."));
            };

            let text = pugi_text(node).unwrap_or("");
            let str = self.resolve_placeholders(text);

            match property_type {
                ElementPropertyType::ResolutionRect => {
                    let val = parse_rect(&str);
                    let r = self.resolution;
                    element.set(
                        name,
                        PropertyValue::Rect(val / Vec4::new(r.x, r.y, r.x, r.y)),
                    );
                }
                ElementPropertyType::ResolutionPair => {
                    // ES quirk: the message says "normalized pair" for
                    // resolution pairs too
                    let val = parse_pair(&str).ok_or_else(|| invalid_pair(&error, name, &str))?;
                    element.set(name, PropertyValue::Pair(val / self.resolution));
                }
                ElementPropertyType::ResolutionFloat => {
                    let val = atof(&str);
                    element.set(name, PropertyValue::Float(val / self.resolution.y));
                }
                ElementPropertyType::NormalizedRect => {
                    element.set(name, PropertyValue::Rect(parse_rect(&str)));
                }
                ElementPropertyType::NormalizedPair => {
                    let val = parse_pair(&str).ok_or_else(|| invalid_pair(&error, name, &str))?;
                    element.set(name, PropertyValue::Pair(val));
                }
                ElementPropertyType::String => {
                    element.set(name, PropertyValue::String(str));
                }
                ElementPropertyType::Path => {
                    let path = if str.starts_with(":/") {
                        str
                    } else {
                        let back = self.paths.last().map_or("", String::as_str);
                        fs::resolve_relative_path(&str, back, true, false)
                    };
                    if !resource_file_exists(&path) {
                        log::warn!("{}", missing_file_warning(&error, text, &path));
                    }
                    element.set(name, PropertyValue::String(path));
                }
                ElementPropertyType::Color => {
                    element.set(name, PropertyValue::UInt(get_hex_color(&str)?));
                }
                ElementPropertyType::Float => {
                    let float_val = atof(&str);
                    element.set(name, PropertyValue::Float(float_val));
                }
                ElementPropertyType::Boolean => {
                    // only look at first char
                    // 1*, t* (true), T* (True), y* (yes), Y* (YES)
                    let bool_val = xml_writer::as_bool(&str);

                    element.set(name, PropertyValue::Bool(bool_val));
                } // ES's `default:` ("Unknown ElementPropertyType") cannot
                  // happen: the match is exhaustive
            }
        }

        Ok(())
    }

    /// `hasView`.
    pub fn has_view(&self, view: &str) -> bool {
        self.find_view(view).is_some()
    }

    /// `getVariable`: the value of a theme variable, or an empty string if
    /// not defined.
    pub fn get_variable(&self, name: &str) -> &str {
        self.variables.get(name).map_or("", String::as_str)
    }

    /// `getElement`. If `expected_type` is empty, does no type checking.
    pub fn get_element(
        &self,
        view: &str,
        element: &str,
        expected_type: &str,
    ) -> Option<&ThemeElement> {
        // not found
        let view_it = self.find_view(view)?;

        let elem_it = view_it.find(element)?;

        if elem_it.r#type != expected_type && !expected_type.is_empty() {
            log::warn!(
                " requested mismatched theme type for [{view}.{element}] - expected \"{expected_type}\", got \"{}\"",
                elem_it.r#type
            );
            return None;
        }

        Some(elem_it)
    }

    /// `getDefault`: the theme of `~/.emulationstation/es_theme_default.xml`
    /// if it exists and loads, else an empty theme. Loaded once.
    pub fn get_default() -> Rc<ThemeData> {
        thread_local! {
            static THEME: OnceCell<Rc<ThemeData>> = const { OnceCell::new() };
        }
        THEME.with(|theme| {
            theme
                .get_or_init(|| {
                    let path = fs::get_home_path() + "/.emulationstation/es_theme_default.xml";
                    let mut theme = ThemeData::new();
                    if fs::exists(&path) {
                        let empty_map = BTreeMap::new();
                        if let Err(e) = theme.load_file(&empty_map, &path) {
                            log::error!("{}", e.what());
                            theme = ThemeData::new(); //reset to empty
                        }
                    }
                    Rc::new(theme)
                })
                .clone()
        })
    }

    /// `makeExtras`: the components of the view's `extra="true"` elements,
    /// in theme order, themed with every property and a default z-index of
    /// 10. Components come from [`register_extra_factory`].
    pub fn make_extras(theme: &Rc<ThemeData>, view: &str) -> Vec<ComponentRef> {
        let mut comps = Vec::new();

        let Some(view_it) = theme.find_view(view) else {
            return comps;
        };

        for (key, elem) in &view_it.elements {
            if elem.extra {
                let t = elem.r#type;
                let comp = if t == "image" || t == "text" {
                    extra_factory(t)
                } else {
                    None
                };
                // ES dereferences a NULL component for any other type (or
                // crashes); a missing factory is a wiring bug
                let Some(factory) = comp else {
                    log::error!(
                        "ThemeData::makeExtras: no component for extra element [{view}.{key}] of type \"{t}\""
                    );
                    continue;
                };
                let comp = factory();

                {
                    let mut c = comp.borrow_mut();
                    c.set_default_z_index(10.0);
                    c.apply_theme(theme, view, key, theme_flags::ALL);
                }
                comps.push(comp);
            }
        }

        comps
    }

    /// `getThemeSets`: the folders of `/etc/emulationstation/themes` then
    /// `~/.emulationstation/themes`, by name (a set of the home folder
    /// replaces a system one with the same name).
    pub fn get_theme_sets() -> BTreeMap<String, ThemeSet> {
        let paths = [
            "/etc/emulationstation/themes".to_owned(),
            fs::get_home_path() + "/.emulationstation/themes",
        ];
        theme_sets_in(&paths)
    }

    /// `getThemeFromCurrentSet`: the theme path of `system` in the selected
    /// theme set; selects the first set when the `ThemeSet` setting names
    /// no existing set. Empty when there is no theme set.
    pub fn get_theme_from_current_set(system: &str) -> String {
        let theme_sets = Self::get_theme_sets();
        if theme_sets.is_empty() {
            // no theme sets available
            return String::new();
        }

        let selected = settings::get_string("ThemeSet");
        let set = match theme_sets.get(&selected) {
            Some(set) => set,
            None => {
                // currently selected theme set is missing, so just pick the first available set
                let (name, set) = theme_sets.iter().next().expect("not empty");
                settings::set_string("ThemeSet", name);
                set
            }
        };

        set.get_theme_path(system)
    }
}

/// The theme sets found in `paths`, later paths winning.
fn theme_sets_in(paths: &[String]) -> BTreeMap<String, ThemeSet> {
    let mut sets = BTreeMap::new();

    for path in paths {
        if !fs::is_directory(path) {
            continue;
        }

        let dir_content = fs::get_dir_content(path, false);

        for it in dir_content {
            if fs::is_directory(&it) {
                let set = ThemeSet { path: it };
                sets.insert(set.get_name(), set);
            }
        }
    }

    sets
}

/// RESOLUTION_RECT / NORMALIZED_RECT: `"x y"` or `"x y z w"`.
///
/// ES quirk: any other count of space-separated values leaves ES's
/// `Vector4f val` uninitialized; it is zero here.
fn parse_rect(str: &str) -> Vec4 {
    let splits = string_util::delimited_string_to_vector(str, " ", false);
    match splits.len() {
        2 => {
            let (x, y) = (atof(&splits[0]), atof(&splits[1]));
            Vec4::new(x, y, x, y)
        }
        4 => Vec4::new(
            atof(&splits[0]),
            atof(&splits[1]),
            atof(&splits[2]),
            atof(&splits[3]),
        ),
        _ => Vec4::default(),
    }
}

/// RESOLUTION_PAIR / NORMALIZED_PAIR: split at the first space.
fn parse_pair(str: &str) -> Option<Vec2> {
    let divider = str.find(' ')?;
    let first = &str[..divider];
    let second = &str[divider..];
    Some(Vec2::new(atof(first), atof(second)))
}

fn invalid_pair(error: &ThemeException, name: &str, str: &str) -> ThemeException {
    error
        .clone()
        .with("invalid normalized pair (property \"")
        .with(name)
        .with("\", value \"")
        .with(str.split('\0').next().unwrap_or(""))
        .with("\")")
}

/// The warning `parseElement` logs for a PATH property naming a missing
/// file.
fn missing_file_warning(error: &ThemeException, text: &str, path: &str) -> String {
    let mut ss = String::new();
    ss.push_str("  Warning ");
    ss.push_str(&error.msg); // "from theme yadda yadda, included file yadda yadda
    let _ = write!(ss, "could not find file \"{text}\" ");
    if text != path {
        let _ = write!(ss, "(which resolved to \"{path}\") ");
    }
    ss
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::gui_component::{BasicComponent, make};

    struct Dir {
        _dir: tempfile::TempDir,
        path: String,
    }

    impl Dir {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = std::fs::canonicalize(dir.path())
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            Self { _dir: dir, path }
        }

        fn write(&self, name: &str, content: &str) -> String {
            let path = format!("{}/{name}", self.path);
            if let Some(parent) = std::path::Path::new(&path).parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, content).unwrap();
            path
        }
    }

    fn theme(body: &str) -> String {
        format!("<theme>\n<formatVersion>6</formatVersion>\n{body}\n</theme>\n")
    }

    fn load(dir: &Dir, name: &str, body: &str) -> Result<ThemeData, ThemeException> {
        let path = dir.write(name, &theme(body));
        let mut t = ThemeData::new();
        t.load_file(&BTreeMap::new(), &path).map(|()| t)
    }

    fn sys_map() -> BTreeMap<String, String> {
        [
            ("system.name", "snes"),
            ("system.theme", "snes"),
            ("system.fullName", "Super Nintendo"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }

    #[test]
    fn variables_and_system_variables() {
        let dir = Dir::new();
        let path = dir.write(
            "theme.xml",
            &theme(
                r#"<variables>
                    <system.name>overridden</system.name>
                    <main>Hello ${system.fullName}</main>
                    <twice>${main}/${system.theme}/${main}</twice>
                    <usesUndefined>[${later}]</usesUndefined>
                    <later>defined</later>
                    <empty></empty>
                </variables>
                <view name="basic">
                    <text name="t"><text>${twice} - ${system.name} ${nope}}x</text></text>
                </view>"#,
            ),
        );
        let mut t = ThemeData::new();
        t.load_file(&sys_map(), &path).unwrap();
        // system variables are inserted first and never overwritten
        assert_eq!(t.get_variable("system.name"), "snes");
        assert_eq!(t.get_variable("main"), "Hello Super Nintendo");
        assert_eq!(
            t.get_variable("twice"),
            "Hello Super Nintendo/snes/Hello Super Nintendo"
        );
        // ES quirk: the undefined reference inserted an empty value first
        assert_eq!(t.get_variable("usesUndefined"), "[]");
        assert_eq!(t.get_variable("later"), "");
        assert_eq!(t.get_variable("empty"), "");
        assert_eq!(t.get_variable("missing"), "");
        let e = t.get_element("basic", "t", "text").unwrap();
        assert_eq!(
            e.get_string("text"),
            "Hello Super Nintendo/snes/Hello Super Nintendo - snes }x"
        );
    }

    #[test]
    fn unterminated_placeholder_is_kept() {
        let mut t = ThemeData::new();
        assert_eq!(t.resolve_placeholders("a${b"), "a${b");
        assert_eq!(t.resolve_placeholders("a}${b"), "a}${b");
        assert_eq!(t.resolve_placeholders(""), "");
        assert_eq!(t.resolve_placeholders("${}x"), "x");
    }

    #[test]
    fn includes_merge_views_and_variables() {
        let dir = Dir::new();
        dir.write(
            "common/inc.xml",
            &theme(
                r#"<variables><color>112233</color></variables>
                <view name="basic"><image name="bg"><path>./bg.png</path></image></view>"#,
            ),
        );
        dir.write("common/bg.png", "x");
        let t = load(
            &dir,
            "snes/theme.xml",
            r#"<include>./../common/inc.xml</include>
            <view name="basic"><image name="bg"><color>${color}</color></image>
            <text name="title"><text>x</text></text></view>"#,
        )
        .unwrap();
        let bg = t.get_element("basic", "bg", "image").unwrap();
        // paths resolve relative to the file that declares them
        assert_eq!(
            bg.get_string("path"),
            format!("{}/snes/../common/bg.png", dir.path)
        );
        // the include's variables are visible after it
        assert_eq!(bg.get_uint("color"), 0x112233FF);
        assert!(t.get_element("basic", "title", "text").is_some());
    }

    #[test]
    fn include_errors_list_the_include_chain() {
        let dir = Dir::new();
        dir.write(
            "b.xml",
            &theme(r#"<view name="basic"><bogus name="x"/></view>"#),
        );
        dir.write("a.xml", &theme("<include>./b.xml</include>"));
        let main = dir.write("theme.xml", &theme("<include>./a.xml</include>"));
        let a = format!("{}/a.xml", dir.path);
        let b = format!("{}/b.xml", dir.path);
        let mut t = ThemeData::new();
        let e = t.load_file(&BTreeMap::new(), &main).unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n  (from included file \"{a}\")\n  (from included file \"{b}\")\n    Unknown element of type \"bogus\"!"
            )
        );
    }

    #[test]
    fn missing_include_message_accumulates_previous_includes() {
        let dir = Dir::new();
        dir.write("ok.xml", &theme(""));
        let main = dir.write(
            "theme.xml",
            &theme("<include>./ok.xml</include><include>./missing.xml</include>"),
        );
        let mut t = ThemeData::new();
        let e = t.load_file(&BTreeMap::new(), &main).unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n        from included file \"./ok.xml\":\n    Included file \"./missing.xml\" not found! (resolved to \"{}/missing.xml\")",
                dir.path
            )
        );
    }

    #[test]
    fn include_parse_error_and_missing_theme_tag() {
        let dir = Dir::new();
        dir.write("bad.xml", "<theme><view></theme>");
        let main = dir.write("theme.xml", &theme("<include>./bad.xml</include>"));
        let e = ThemeData::new()
            .load_file(&BTreeMap::new(), &main)
            .unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n        from included file \"./bad.xml\":\n    Error parsing file: \n    Start-end tags mismatch"
            )
        );

        dir.write("notheme.xml", "<other/>");
        let main = dir.write("theme2.xml", &theme("<include>./notheme.xml</include>"));
        let e = ThemeData::new()
            .load_file(&BTreeMap::new(), &main)
            .unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n        from included file \"./notheme.xml\":\n    Missing <theme> tag!"
            )
        );
    }

    #[test]
    fn resolution_normalization() {
        let dir = Dir::new();
        let t = load(
            &dir,
            "theme.xml",
            r#"<resolution>1280 720</resolution>
            <view name="basic">
                <text name="t"><pos>640 360</pos><origin>0.5 1</origin><fontSize>72</fontSize>
                    <lineSpacing>1.5</lineSpacing></text>
                <imagegrid name="g"><padding>128 72</padding></imagegrid>
                <imagegrid name="h"><padding>128 72 256 144</padding></imagegrid>
                <imagegrid name="i"><padding>1 2 3</padding></imagegrid>
            </view>"#,
        )
        .unwrap();
        let e = t.get_element("basic", "t", "text").unwrap();
        assert_eq!(e.get_vec2("pos"), Vec2::new(0.5, 0.5));
        assert_eq!(e.get_vec2("origin"), Vec2::new(0.5, 1.0));
        assert_eq!(e.get_float("fontSize"), 0.1);
        assert_eq!(e.get_float("lineSpacing"), 1.5);
        let g = t.get_element("basic", "g", "imagegrid").unwrap();
        assert_eq!(g.get_vec4("padding"), Vec4::new(0.1, 0.1, 0.1, 0.1));
        // a rect also sets its pair slot
        assert_eq!(g.get_vec2("padding"), Vec2::new(0.1, 0.1));
        let h = t.get_element("basic", "h", "imagegrid").unwrap();
        assert_eq!(h.get_vec4("padding"), Vec4::new(0.1, 0.1, 0.2, 0.2));
        let i = t.get_element("basic", "i", "imagegrid").unwrap();
        assert_eq!(i.get_vec4("padding"), Vec4::default());

        // no <resolution>: values are already normalized
        let t = load(
            &dir,
            "theme2.xml",
            r#"<view name="basic"><text name="t"><pos>0.25 0.75</pos><fontSize>0.05</fontSize></text></view>"#,
        )
        .unwrap();
        let e = t.get_element("basic", "t", "").unwrap();
        assert_eq!(e.get_vec2("pos"), Vec2::new(0.25, 0.75));
        assert_eq!(e.get_float("fontSize"), 0.05);
    }

    #[test]
    fn invalid_pair_error() {
        let dir = Dir::new();
        let e = load(
            &dir,
            "theme.xml",
            r#"<view name="basic"><text name="t"><pos>0.5</pos></text></view>"#,
        )
        .unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{}/theme.xml\"\n    invalid normalized pair (property \"pos\", value \"0.5\")",
                dir.path
            )
        );
    }

    #[test]
    fn color_parsing() {
        assert_eq!(get_hex_color("FF0000").unwrap(), 0xFF0000FF);
        assert_eq!(get_hex_color("11223344").unwrap(), 0x11223344);
        assert_eq!(get_hex_color("abcdef").unwrap(), 0xABCDEFFF);
        // stream extraction stops at the first non-hex digit
        assert_eq!(get_hex_color("12zz56").unwrap(), 0x12FF);
        assert_eq!(get_hex_color("zzzzzz").unwrap(), 0xFF);

        let dir = Dir::new();
        let e = load(
            &dir,
            "theme.xml",
            r#"<view name="basic"><text name="t"><color>FFF</color></text></view>"#,
        )
        .unwrap_err();
        // ES quirk: no file context in color errors
        assert_eq!(
            e.what(),
            "Invalid color (bad length, \"FFF\" - must be 6 or 8)"
        );
    }

    #[test]
    fn path_resolution() {
        let dir = Dir::new();
        dir.write("art/logo.png", "x");
        let t = load(
            &dir,
            "theme.xml",
            &format!(
                r#"<view name="basic">
                <image name="a"><path>./art/logo.png</path></image>
                <image name="b"><path>art/logo.png</path></image>
                <image name="c"><path>~/some/file.png</path></image>
                <image name="d"><path>:/frame.png</path></image>
                <image name="e"><path>{0}/art/logo.png</path></image>
                <image name="f"><path></path></image>
                </view>"#,
                dir.path
            ),
        )
        .unwrap();
        let get = |n: &str| {
            t.get_element("basic", n, "image")
                .unwrap()
                .get_string("path")
                .to_owned()
        };
        let logo = format!("{}/art/logo.png", dir.path);
        assert_eq!(get("a"), logo);
        assert_eq!(get("b"), logo);
        assert_eq!(get("c"), fs::get_home_path() + "/some/file.png");
        assert_eq!(get("d"), ":/frame.png");
        assert_eq!(get("e"), logo);
        assert_eq!(get("f"), "");
    }

    #[test]
    fn missing_file_warning_text() {
        let error =
            ThemeException::from_files(&["/t/theme.xml".to_owned(), "/t/inc.xml".to_owned()]);
        assert_eq!(
            missing_file_warning(&error, "./a.png", "/t/a.png"),
            "  Warning from theme \"/t/theme.xml\"\n  (from included file \"/t/inc.xml\")\n    could not find file \"./a.png\" (which resolved to \"/t/a.png\") "
        );
        assert_eq!(
            missing_file_warning(&error, "/t/a.png", "/t/a.png"),
            "  Warning from theme \"/t/theme.xml\"\n  (from included file \"/t/inc.xml\")\n    could not find file \"/t/a.png\" "
        );
    }

    #[test]
    fn get_element_type_check() {
        let dir = Dir::new();
        let t = load(
            &dir,
            "theme.xml",
            r#"<view name="basic"><image name="logo"><tile>yes</tile><visible>0</visible></image></view>"#,
        )
        .unwrap();
        assert!(t.get_element("basic", "logo", "text").is_none());
        assert!(t.get_element("basic", "missing", "image").is_none());
        assert!(t.get_element("detailed", "logo", "image").is_none());
        let e = t.get_element("basic", "logo", "").unwrap();
        assert_eq!(e.r#type, "image");
        assert!(e.get_bool("tile"));
        assert!(!e.get_bool("visible"));
        assert!(!e.has("color"));
        assert!(t.has_view("basic"));
        assert!(!t.has_view("detailed"));
    }

    #[test]
    fn multiple_views_and_elements_and_redefinition() {
        let dir = Dir::new();
        let t = load(
            &dir,
            "theme.xml",
            r#"<view name="basic, detailed,unknown">
                <text name="a b"><text>1</text></text>
                <text name="c"><text>c</text></text>
            </view>
            <view name="detailed">
                <image name="a" extra="true"><color>000000</color></image>
            </view>"#,
        )
        .unwrap();
        assert!(t.has_view("basic"));
        assert!(t.has_view("detailed"));
        assert!(!t.has_view("unknown"));
        // redefined element: type replaced, properties merged, order kept
        let a = t.get_element("detailed", "a", "image").unwrap();
        assert!(a.extra);
        assert_eq!(a.get_string("text"), "1");
        assert_eq!(a.get_uint("color"), 0xFF);
        let keys: Vec<_> = t
            .find_view("detailed")
            .unwrap()
            .elements
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(keys, ["a", "b", "c"]);
    }

    #[test]
    fn view_and_element_errors() {
        let dir = Dir::new();
        let file = format!("from theme \"{}/theme.xml\"\n    ", dir.path);
        let err = |body: &str| load(&dir, "theme.xml", body).unwrap_err().msg;
        assert_eq!(
            err(r#"<view><text name="a"/></view>"#),
            file.clone() + "View missing \"name\" attribute!"
        );
        assert_eq!(
            err(r#"<view name="basic"><text/></view>"#),
            file.clone() + "Element of type \"text\" missing \"name\" attribute!"
        );
        assert_eq!(
            err(r#"<view name="basic">stray</view>"#),
            file.clone() + "Element of type \"\" missing \"name\" attribute!"
        );
        assert_eq!(
            err(r#"<view name="basic"><text name="a"><path>x</path></text></view>"#),
            file.clone() + "Unknown property type \"path\" (for element of type text)."
        );
        assert_eq!(
            err(r#"<feature><view name="basic"/></feature>"#),
            file.clone() + "Feature missing \"supported\" attribute!"
        );
        // comments and whitespace are ignored like pugixml
        assert!(
            load(
                &dir,
                "theme.xml",
                "<view name=\"basic\">\n  <!-- c -->\n  <text name=\"a\">\n<!-- c --><text> x </text></text></view>"
            )
            .is_ok()
        );
    }

    #[test]
    fn feature_gating() {
        let dir = Dir::new();
        let t = load(
            &dir,
            "theme.xml",
            r#"<feature supported="video"><view name="video"><text name="a"><text>v</text></text></view></feature>
            <feature supported="carousel z-index"><view name="basic"><text name="b"><text>no</text></text></view></feature>
            <feature supported="future"><view name="detailed"><unknownElement name="x"/></view></feature>
            <view name="video"><text name="a"><text>base</text></text></view>"#,
        )
        .unwrap();
        // features are parsed after the plain views
        assert_eq!(
            t.get_element("video", "a", "text")
                .unwrap()
                .get_string("text"),
            "v"
        );
        assert!(!t.has_view("basic"));
        assert!(!t.has_view("detailed"));
    }

    #[test]
    fn version_and_file_errors() {
        let dir = Dir::new();
        let check = |content: &str, expected: &str| {
            let path = dir.write("theme.xml", content);
            let e = ThemeData::new()
                .load_file(&BTreeMap::new(), &path)
                .unwrap_err();
            assert_eq!(e.what(), format!("from theme \"{path}\"\n    {expected}"));
        };
        check(
            "<theme></theme>",
            "<formatVersion> tag missing!\n   It's either out of date or you need to add <formatVersion>6</formatVersion> inside your <theme> tag.",
        );
        check(
            "<theme><formatVersion> </formatVersion></theme>",
            "<formatVersion> tag missing!\n   It's either out of date or you need to add <formatVersion>6</formatVersion> inside your <theme> tag.",
        );
        check(
            "<theme><formatVersion>2</formatVersion></theme>",
            "Theme uses format version 2. Minimum supported version is 3.",
        );
        check(
            "<theme><formatVersion>2.5</formatVersion></theme>",
            "Theme uses format version 2.5. Minimum supported version is 3.",
        );
        check(
            "<theme><formatVersion>abc</formatVersion></theme>",
            "Theme uses format version 0. Minimum supported version is 3.",
        );
        check("<other/>", "Missing <theme> tag!");
        check(
            "<theme><view></theme>",
            "XML parsing error: \n    Start-end tags mismatch",
        );
        check("", "XML parsing error: \n    No document element found");

        let missing = format!("{}/missing.xml", dir.path);
        let e = ThemeData::new()
            .load_file(&BTreeMap::new(), &missing)
            .unwrap_err();
        assert_eq!(
            e.what(),
            format!("from theme \"{missing}\"\n    File does not exist!")
        );
    }

    #[test]
    fn pugixml_tolerance() {
        let dir = Dir::new();
        let t = load(
            &dir,
            "theme.xml",
            r#"<view name="basic"><text name="t"><text>Tips & Tricks &nbsp;</text></text></view>"#,
        )
        .unwrap();
        assert_eq!(
            t.get_element("basic", "t", "text")
                .unwrap()
                .get_string("text"),
            "Tips & Tricks &nbsp;"
        );
    }

    thread_local! {
        static CREATED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn make_image() -> ComponentRef {
        CREATED.with(|c| c.borrow_mut().push("image"));
        make(BasicComponent::default())
    }

    fn make_text() -> ComponentRef {
        CREATED.with(|c| c.borrow_mut().push("text"));
        make(BasicComponent::default())
    }

    #[test]
    fn extras_order_filter_and_z_index() {
        register_extra_factory("image", make_image);
        register_extra_factory("text", make_text);
        let dir = Dir::new();
        let t = Rc::new(
            load(
                &dir,
                "theme.xml",
                r#"<view name="system">
                    <text name="t1" extra="true"><pos>0.5 0.25</pos></text>
                    <image name="notExtra"><color>FFFFFF</color></image>
                    <image name="i1" extra="1"><zIndex>3</zIndex><visible>false</visible></image>
                    <video name="v" extra="true"/>
                    <text name="t2" extra="yes"/>
                </view>"#,
            )
            .unwrap(),
        );
        let extras = ThemeData::make_extras(&t, "system");
        assert_eq!(
            CREATED.with(|c| c.borrow().clone()),
            ["text", "image", "text"]
        );
        assert_eq!(extras.len(), 3);
        let z: Vec<f32> = extras.iter().map(|c| c.borrow().get_z_index()).collect();
        assert_eq!(z, [10.0, 3.0, 10.0]);
        assert!(!extras[1].borrow().is_visible());
        assert!(ThemeData::make_extras(&t, "basic").is_empty());
    }

    #[test]
    fn theme_sets_precedence() {
        let system = Dir::new();
        let home = Dir::new();
        for (dir, name) in [
            (&system, "a/x"),
            (&system, "shared/x"),
            (&home, "shared/x"),
            (&home, "b.v2/x"),
        ] {
            dir.write(name, "");
        }
        system.write("file.xml", "");
        let sets = theme_sets_in(&[
            system.path.clone(),
            home.path.clone(),
            "/nonexistent/dir".to_owned(),
        ]);
        let names: Vec<_> = sets.keys().map(String::as_str).collect();
        assert_eq!(names, ["a", "b", "shared"]);
        assert_eq!(sets["shared"].path, format!("{}/shared", home.path));
        assert_eq!(sets["a"].path, format!("{}/a", system.path));
        assert_eq!(
            sets["b"].get_theme_path("snes"),
            format!("{}/b.v2/snes/theme.xml", home.path)
        );
    }

    #[test]
    fn exception_set_files() {
        let mut e = ThemeException::new();
        e.set_files(&[
            "main.xml".to_owned(),
            "a.xml".to_owned(),
            "b.xml".to_owned(),
        ]);
        e.append("oops ").append(1.5).append('!');
        assert_eq!(
            e.to_string(),
            "from theme \"main.xml\"\n  (from included file \"a.xml\")\n  (from included file \"b.xml\")\n    oops 1.5!"
        );
        assert_eq!(ostream_float(6.0), "6");
        assert_eq!(ostream_float(0.1), "0.1");
        assert_eq!(ostream_float(1234567.0), "1.23457e+06");
    }
}
