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
//! * XML is read with the pugixml parser port
//!   ([`pugixml`](super::utils::pugixml)), with ES's `parse_default`.
//!
//! `makeExtras` creates components (`ImageComponent`, `TextComponent`) that
//! live in later porting waves: they register a factory with
//! [`register_extra_factory`] (see that function).
//!
//! # Dialects
//!
//! Each root theme file is parsed in one of two dialects
//! ([`ThemeDialect`]):
//! * `retropie`: the strict port of ES's `ThemeData` above, unchanged;
//! * `batocera`: Batocera's theme format (filters, subsets, custom views,
//!   new views, elements and properties, bindings, storyboards...), see
//!   `theme_data/batocera.rs` and `docs/porting/batocera-theme.md`.
//!
//! The dialect comes from the `ThemeDialect` setting of the
//! [`ThemeEnvironment`]; `auto` (the default) picks `batocera` for a
//! `formatVersion` of 7 or more, a Batocera-only attribute on a node ES
//! reads, or a Batocera construct ES rejects, and `retropie` otherwise. In
//! MiSTer mode (`DialectSetting::AutoAny`) the Batocera-only constructs ES
//! silently ignores count too (see `docs/porting/batocera-theme.md`,
//! "Dialect selection").

mod batocera;
pub mod binding;
pub mod element_map;
pub mod environment;
pub mod expr;
pub mod html_color;
pub mod menu;
mod model;
mod shared;
pub mod storyboard;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Display, Write as _};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub use self::binding::{Binding, BindingSource, BoundValue};
pub use self::environment::{DialectSetting, ThemeEnvironment, environment, set_environment};
use self::model::{ElementExt, ThemeExt};
pub use self::model::{ExtraMode, ShaderSpec, ViewInfo};
use self::shared::{Dedup, Interner, PropertyList};
#[cfg(test)]
pub use self::storyboard::Easing;
pub use self::storyboard::{Animation, AnimationKind, AnimationValue, Storyboard};
use super::gui_component::{ComponentRef, GuiComponent};
use super::math::{Vec2, Vec4};
use super::settings;
use super::utils::file_system_util as fs;
use super::utils::pugixml::{self, XmlDocument, XmlNode};
use super::utils::string_util;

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
    /// `properties`, in insertion order (ES: a `std::map`; only looked up),
    /// shared with identical elements once the theme is loaded (see
    /// `theme_data/shared.rs`).
    properties: PropertyList,
    /// The `batocera` dialect's data (bindings, storyboards, children...);
    /// always `None` in the `retropie` dialect.
    ext: Option<Box<ElementExt>>,
}

impl ThemeElement {
    /// `has`.
    pub fn has(&self, prop: &str) -> bool {
        self.get_property(prop).is_some()
    }

    /// `properties.find(prop)` (also the free-form properties of the
    /// `batocera` dialect: shader uniforms, menu icons).
    pub fn get_property(&self, prop: &str) -> Option<&Property> {
        self.properties
            .as_slice()
            .iter()
            .find(|(name, _)| *name == prop)
            .map(|(_, p)| p)
            .or_else(|| {
                let ext = self.ext.as_deref()?;
                ext.dyn_properties
                    .iter()
                    .find(|(name, _)| &**name == prop)
                    .map(|(_, p)| p)
            })
    }

    /// `properties`: every parsed property of the element map with its
    /// name (see [`dyn_properties`](Self::dyn_properties) for the others).
    pub fn properties(&self) -> impl Iterator<Item = (&'static str, &Property)> {
        self.properties
            .as_slice()
            .iter()
            .map(|(name, p)| (*name, p))
    }

    // Batocera dialect ------------------------------------------------------

    /// Batocera's `extra` value ([`ExtraMode::Normal`] for ES's
    /// `extra="true"`).
    pub fn extra_mode(&self) -> ExtraMode {
        match &self.ext {
            Some(ext) => ext.extra_mode,
            None if self.extra => ExtraMode::Normal,
            None => ExtraMode::None,
        }
    }

    /// The binding of a property (`<prop>{game:name}</prop>`), if any:
    /// Batocera's `<prop>_binding`.
    pub fn binding(&self, prop: &str) -> Option<&Arc<Binding>> {
        let ext = self.ext.as_deref()?;
        ext.bindings
            .iter()
            .find(|(name, _)| name == prop)
            .map(|(_, b)| b)
    }

    /// Every bound property with its binding.
    pub fn bindings(&self) -> impl Iterator<Item = (&str, &Arc<Binding>)> {
        self.ext
            .iter()
            .flat_map(|ext| ext.bindings.iter().map(|(n, b)| (n.as_ref(), b)))
    }

    /// Whether any property is bound (the component must be re-bound on
    /// cursor changes).
    #[cfg(test)]
    pub fn has_bindings(&self) -> bool {
        self.ext
            .as_ref()
            .is_some_and(|ext| !ext.bindings.is_empty())
    }

    /// The storyboard started by `event` (`""` at theme application).
    #[cfg(test)]
    pub fn storyboard(&self, event: &str) -> Option<&Arc<Storyboard>> {
        let ext = self.ext.as_deref()?;
        ext.storyboards.iter().find(|sb| sb.event == event)
    }

    /// Every storyboard, in definition order.
    pub fn storyboards(&self) -> &[Arc<Storyboard>] {
        self.ext.as_deref().map_or(&[], |ext| &ext.storyboards)
    }

    /// Themed children (child elements, item templates, shaders), in
    /// definition order, keyed by name (or type when unnamed).
    pub fn children(&self) -> &[(String, ThemeElement)] {
        self.ext.as_deref().map_or(&[], |ext| &ext.children)
    }

    /// The `<itemTemplate>` of a `textlist`, `imagegrid`, `carousel` or
    /// `gamecarousel`.
    pub fn item_template(&self) -> Option<&ThemeElement> {
        self.template("itemTemplate")
    }

    /// The `<groupTemplate>` of an `imagegrid` or a `textlist` (a group's
    /// header).
    #[must_use]
    pub fn group_template(&self) -> Option<&ThemeElement> {
        self.template("groupTemplate")
    }

    fn template(&self, name: &str) -> Option<&ThemeElement> {
        self.children()
            .iter()
            .find(|(k, e)| k == name && e.extra_mode() == ExtraMode::Template)
            .map(|(_, e)| e)
    }

    /// Properties whose names are not in the element map (shader uniforms,
    /// `menuIcons` entries), in definition order.
    pub fn dyn_properties(&self) -> impl Iterator<Item = (&str, &Property)> {
        self.ext
            .iter()
            .flat_map(|ext| ext.dyn_properties.iter().map(|(n, p)| (&**n, p)))
    }

    /// `parseCustomShader`: the shader of the children of type
    /// `shader_type` (`shader`, `menuShader`, `fadeShader`) with a path,
    /// the last one winning.
    pub fn shader(&self, shader_type: &str) -> Option<ShaderSpec> {
        let mut spec = None;
        for (_, child) in self.children() {
            if child.r#type != shader_type || !child.has("path") {
                continue;
            }
            let path = child.get_string("path");
            if path.is_empty() {
                continue;
            }
            let mut s = ShaderSpec {
                path: path.to_owned(),
                ..Default::default()
            };
            for (name, p) in child.dyn_properties() {
                if matches!(name, "pos" | "path" | "size" | "zIndex") {
                    continue;
                }
                s.parameters.push((name.to_owned(), p.s.clone()));
            }
            for (name, b) in child.bindings() {
                s.bindings.push((name.to_owned(), b.clone()));
            }
            spec = Some(s);
        }
        spec
    }

    fn ext_mut(&mut self) -> &mut ElementExt {
        let extra = self.extra;
        self.ext.get_or_insert_with(|| {
            Box::new(ElementExt {
                extra_mode: if extra {
                    ExtraMode::Normal
                } else {
                    ExtraMode::None
                },
                ..Default::default()
            })
        })
    }

    /// Sets Batocera's `extra` value (and ES's `extra` flag with it).
    fn set_extra_mode(&mut self, mode: ExtraMode) {
        self.extra = mode != ExtraMode::None;
        if matches!(mode, ExtraMode::None | ExtraMode::Normal) && self.ext.is_none() {
            return;
        }
        self.ext_mut().extra_mode = mode;
    }

    /// `element.properties[name] = value` for any property name.
    fn set_any(&mut self, name: model::PropName<'_>, value: PropertyValue) {
        match name {
            model::PropName::Static(name) => self.set(name, value),
            model::PropName::Dyn(name) => {
                let props = &mut self.ext_mut().dyn_properties;
                let index = match props.iter().position(|(n, _)| &**n == name) {
                    Some(index) => index,
                    None => {
                        model::push_exact(props, (name.into(), Property::default()));
                        props.len() - 1
                    }
                };
                props[index].1.assign(value);
            }
        }
    }

    /// `element.properties.erase(name)`.
    fn remove_any(&mut self, name: &str) {
        if self.properties.as_slice().iter().any(|(n, _)| *n == name) {
            self.properties.to_mut().retain(|(n, _)| *n != name);
        }
        if let Some(ext) = self.ext.as_deref_mut() {
            ext.dyn_properties.retain(|(n, _)| &**n != name);
        }
    }

    /// `element.properties[name + "_binding"] = value`.
    fn set_binding(&mut self, name: model::PropName<'_>, binding: Binding) {
        let key: Cow<'static, str> = match name {
            model::PropName::Static(s) => Cow::Borrowed(s),
            model::PropName::Dyn(s) => Cow::Owned(s.to_owned()),
        };
        let bindings = &mut self.ext_mut().bindings;
        match bindings.iter_mut().find(|(n, _)| *n == key) {
            Some(entry) => entry.1 = Arc::new(binding),
            None => model::push_exact(bindings, (key, Arc::new(binding))),
        }
    }

    /// `element.properties.erase(name + "_binding")`.
    fn remove_binding(&mut self, name: &str) {
        if let Some(ext) = self.ext.as_deref_mut() {
            ext.bindings.retain(|(n, _)| n != name);
        }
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
        let properties = self.properties.to_mut();
        let index = match properties.iter().position(|(n, _)| *n == name) {
            Some(index) => index,
            None => {
                properties.push((name, Property::default()));
                properties.len() - 1
            }
        };
        properties[index].1.assign(value);
    }
}

/// `ThemeData::ThemeView`: `elements` and `orderedKeys` in one vector (the
/// keys of `elements` are exactly `orderedKeys`, in that order).
#[derive(Debug, Clone, Default)]
struct ThemeView {
    elements: Vec<(String, ThemeElement)>,
    /// The `batocera` dialect's view data; always `None` in `retropie`.
    info: Option<Box<ViewInfo>>,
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

/// The deepest chain of `<include>`s a theme may nest (not in ES): real
/// themes nest a few levels, a cycle reaches it at once.
pub const MAX_INCLUDE_DEPTH: usize = 100;

/// The most `<include>`s one theme load follows, nested or not (not in
/// ES): all the files of Batocera's carbon hold 156 `<include>`s.
pub const MAX_INCLUDES: usize = 2000;

/// The longest text a `${name}` substitution may produce, and the longest
/// variable value (not in ES): real values are colors, paths and short
/// texts.
pub const MAX_VARIABLE_SIZE: usize = 64 * 1024;

/// Appends the value of the variable `name` to a substitution's result,
/// unless that would make it longer than [`MAX_VARIABLE_SIZE`] (logged).
fn push_substitution(out: &mut String, name: &str, value: &str) {
    if out.len() + value.len() > MAX_VARIABLE_SIZE {
        log::error!(
            "Theme variable \"{name}\" left out: the text would be longer than \
             {MAX_VARIABLE_SIZE} bytes"
        );
        return;
    }
    out.push_str(value);
}

/// A variable value longer than [`MAX_VARIABLE_SIZE`] (logged): it is not
/// defined.
fn too_long(name: &str, value: &str) -> bool {
    if value.len() <= MAX_VARIABLE_SIZE {
        return false;
    }
    log::error!("Theme variable \"{name}\" ignored: longer than {MAX_VARIABLE_SIZE} bytes");
    true
}

/// `sElementMap.find(name)`.
fn find_element_type(name: &str) -> Option<(&'static str, PropertyTypeMap)> {
    ELEMENT_MAP.iter().copied().find(|(t, _)| *t == name)
}

// helpers ----------------------------------------------------------------

/// `std::ostream << float` (default precision 6, `%g`).
fn ostream_float(value: f32) -> String {
    crate::core::utils::c_num::ostream_float(value)
}

/// `(float)atof(s)` / `(float)strtod(s, 0)`.
fn atof(s: &str) -> f32 {
    pugixml::as_double(s) as f32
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

/// `resolveRelativePath(path, mPaths.back(), true)` for the theme file being
/// parsed (`theme_file`).
///
/// ES's `resolveRelativePath` first asks whether `theme_file` is a
/// directory (a `stat` for every path property and include: 58 per
/// RetroPie carbon system theme) to use its parent. `theme_file` was just
/// read by [`load_xml_file`], which only reads regular files, so the answer
/// is always no: its parent is used directly, without the `stat`. Same
/// result (`resolve_theme_relative_path_agrees_with_es` checks it).
fn resolve_theme_relative_path(path: &str, theme_file: &str) -> String {
    fs::resolve_relative_path(path, &fs::get_parent(theme_file), true, true)
}

/// `xml_document::load_file`: the document, or pugixml's description of
/// what failed. During a theme loading pass (a [`FileCacheScope`] alive on
/// this thread, see [`in_pass`]) each file is read and parsed once.
fn load_xml_file(path: &str) -> Result<Arc<XmlDocument>, &'static str> {
    let parse = || {
        let mut doc = XmlDocument::new();
        let res = doc.load_file(path);
        if res.ok() {
            Ok(Arc::new(doc))
        } else {
            Err(res.description())
        }
    };
    if !in_pass() {
        return parse();
    }

    // One slot per file: the first thread asking for it parses it (outside
    // the pass's lock: the threaded loading parses other files meanwhile),
    // the others asking for the same file wait for that parse instead of
    // reading and parsing it again.
    let key = file_cache_key(path);
    match with_pass(|p| p.files.entry(key.into_owned()).or_default().clone()) {
        Some(slot) => slot.get_or_init(parse).clone(),
        None => parse(),
    }
}

/// The key of the theme file `path` in the pass's cache: `path` without its
/// `folder/..` pairs when `folder` is a real folder (not a symbolic link),
/// which names the same file. Each RetroPie carbon system theme includes
/// `./../carbon.xml`, resolved to `.../carbon/<system>/../carbon.xml`: the
/// systems share one parse of `carbon.xml` (one `lstat` of the system's
/// folder instead of an open, a read and a parse). Any other path (relative,
/// with `.` or empty components, a link before `..`) is its own key.
fn file_cache_key(path: &str) -> Cow<'_, str> {
    if !path.starts_with('/') || !path.contains("/../") {
        return Cow::Borrowed(path);
    }

    let mut key = String::with_capacity(path.len());
    for part in path[1..].split('/') {
        match part {
            "" | "." => return Cow::Borrowed(path),
            ".." => {
                // `key/..` is the folder holding `key` when `key` is a real
                // folder
                if key.is_empty() || !is_real_folder(&key) {
                    return Cow::Borrowed(path);
                }
                let parent = key.rfind('/').unwrap_or(0);
                key.truncate(parent);
            }
            _ => {
                key.push('/');
                key.push_str(part);
            }
        }
    }
    if key.is_empty() {
        return Cow::Borrowed(path);
    }
    Cow::Owned(key)
}

/// `path` is a folder and not a symbolic link (`lstat`: the components
/// before it may be links). Asked once per folder during a loading pass.
fn is_real_folder(path: &str) -> bool {
    if let Some(Some(known)) = with_pass(|p| p.real_folders.get(path).copied()) {
        return known;
    }
    let real = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    with_pass(|p| p.real_folders.insert(path.to_owned(), real));
    real
}

/// `ResourceManager::fileExists(path)` for a path read from the theme file
/// being parsed. During a loading pass, a path with `folder/..` pairs is
/// answered through its [`file_cache_key`] spelling
/// ([`fs::exists_as`]): the files RetroPie carbon's `carbon.xml` names
/// (`.../carbon/<system>/../art/...`) are `stat`ed once for every system
/// instead of once per system. Same answer, and `path` is cached like ES's
/// `exists` does.
fn theme_file_exists(path: &str) -> bool {
    if in_pass() && !path.starts_with(":/") {
        let key = file_cache_key(path);
        if *key != *path {
            return fs::exists_as(path, &key);
        }
    }
    crate::core::resources::resource_manager::file_exists(path)
}

/// Canonical paths and symbolic link answers a loading pass keeps, each at
/// most (the map starts over when full): Batocera's carbon names about 120
/// files through `./..`, in about 30 folders.
const PASS_CANONICAL_PATHS_MAX: usize = 4096;

/// `getCanonicalPath(path)` for a path read from a theme file (Batocera's
/// `./..`, `././` and `~/` paths). During a loading pass, an absolute path
/// is canonicalized once per pass, and each folder's `lstat` (and
/// `readlink` for a link) is asked once: ES canonicalizes the path of every
/// property, one `lstat` per path component (Batocera's carbon: about 420
/// paths per system, 7 to 20 components each). Same result: the theme's
/// files and folders don't change during a pass, as for its other caches.
fn theme_canonical_path(path: &str) -> String {
    if !in_pass() || !fs::is_absolute(path) {
        return fs::get_canonical_path(path);
    }
    if let Some(Some(known)) = with_pass(|p| p.canonical_paths.get(path).cloned()) {
        return known;
    }
    let canonical = fs::get_canonical_path_with(path, pass_link_target);
    with_pass(|p| bounded_insert(&mut p.canonical_paths, path, canonical.clone()));
    canonical
}

/// The target of the symbolic link `path` (`None`: not a link), asked once
/// per loading pass (see [`theme_canonical_path`]).
fn pass_link_target(path: &str) -> Option<String> {
    if let Some(Some(known)) = with_pass(|p| p.link_targets.get(path).cloned()) {
        return known;
    }
    let target = fs::is_symlink(path).then(|| fs::resolve_symlink(path));
    with_pass(|p| bounded_insert(&mut p.link_targets, path, target.clone()));
    target
}

/// Inserts into a pass cache holding at most [`PASS_CANONICAL_PATHS_MAX`]
/// entries (cleared when full).
fn bounded_insert<V>(map: &mut HashMap<String, V>, key: &str, value: V) {
    if map.len() >= PASS_CANONICAL_PATHS_MAX && !map.contains_key(key) {
        map.clear();
    }
    map.insert(key.to_owned(), value);
}

/// A theme file of a loading pass: filled by the first thread that asks
/// for it (see [`load_xml_file`]).
type ParsedFileSlot = Arc<OnceLock<Result<Arc<XmlDocument>, &'static str>>>;

/// What a theme loading pass shares between its threads (see
/// [`FileCacheScope`]).
#[derive(Default)]
struct LoadingPass {
    /// The parsed theme files, by [`file_cache_key`].
    files: HashMap<String, ParsedFileSlot>,
    /// The folders [`is_real_folder`] checked.
    real_folders: HashMap<String, bool>,
    /// The canonical paths [`theme_canonical_path`] computed, by path.
    canonical_paths: HashMap<String, String>,
    /// The symbolic link targets it asked for (`None`: not a link).
    link_targets: HashMap<String, Option<String>>,
    /// The theme sets, with the folders they were listed from.
    theme_sets: Option<(Vec<String>, BTreeMap<String, ThemeSet>)>,
    /// The element properties of the themes loaded so far, shared with the
    /// next ones ([`ThemeData::share_elements`]).
    properties: Interner,
    /// Their storyboards and bindings, likewise.
    storyboards: Dedup,
}

/// The live [`FileCacheScope`]s of every thread (the threaded system
/// loading creates one per system on its workers, inside the main thread's
/// one).
static LIVE_SCOPES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The live [`FileCacheScope`]s of this thread.
    static THREAD_SCOPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether this thread takes part in the loading pass: it holds a
/// [`FileCacheScope`] (the threaded loading's workers hold one per
/// system). Other threads read the disk as ES does, so an unrelated load
/// on another thread never sees the pass's files.
fn in_pass() -> bool {
    THREAD_SCOPES.with(|n| n.get() > 0)
}

/// The current theme loading pass; dropped with the last scope.
static LOADING_PASS: Mutex<Option<LoadingPass>> = Mutex::new(None);

/// Runs `f` on the current loading pass; `None` (and `f` not run) when no
/// scope is alive anymore (checked under the lock, so nothing is kept after
/// the last scope is dropped).
fn with_pass<R>(f: impl FnOnce(&mut LoadingPass) -> R) -> Option<R> {
    let mut pass = LOADING_PASS.lock().unwrap_or_else(PoisonError::into_inner);
    if LIVE_SCOPES.load(Ordering::SeqCst) == 0 {
        return None;
    }
    Some(f(pass.get_or_insert_with(LoadingPass::default)))
}

/// A theme loading pass: while scopes are alive, the threads holding one
/// read and parse theme files once (Batocera's `ThemeFileCache`): the systems of a
/// theme set share their files (RetroPie carbon's `carbon.xml` is included
/// by 93 system themes, see [`file_cache_key`]; Batocera themes have one
/// root file for every system). Create one around the loading of every
/// system's theme (`SystemData::loadConfig`, the threaded loading's
/// workers, theme reloads); the cache is freed when the last scope is
/// dropped. Without a scope, each file is read and parsed at each use, like
/// ES.
///
/// The theme sets ([`ThemeData::get_theme_sets`]) are also listed once per
/// pass instead of once per system (ES lists the theme folders for each
/// system's theme path: 35 directory listings with 30 systems). Theme files
/// and sets changed during a pass are seen by the next pass.
pub struct FileCacheScope {
    _not_send: std::marker::PhantomData<*const ()>,
}

impl FileCacheScope {
    pub fn new() -> Self {
        // the pass is shared by every thread
        crate::core::test_lock::assert_held("theme_data::FileCacheScope");
        THREAD_SCOPES.with(|n| n.set(n.get() + 1));
        LIVE_SCOPES.fetch_add(1, Ordering::SeqCst);
        Self {
            _not_send: std::marker::PhantomData,
        }
    }
}

impl Default for FileCacheScope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FileCacheScope {
    fn drop(&mut self) {
        THREAD_SCOPES.with(|n| n.set(n.get() - 1));
        if LIVE_SCOPES.fetch_sub(1, Ordering::SeqCst) == 1 {
            *LOADING_PASS.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }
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

/// The theme dialect a theme was parsed in (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeDialect {
    /// ES's format and parser, unchanged.
    #[default]
    RetroPie,
    /// Batocera's format and parsing rules.
    Batocera,
}

/// The state of `auto` dialect detection during a strict parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Detection {
    /// Strict parse, no detection (`retropie` forced).
    #[default]
    Off,
    /// Strict parse watching for Batocera constructs ES reads or rejects
    /// (`auto`).
    Watching,
    /// Strict parse also watching for the Batocera-only constructs ES
    /// ignores (`auto` in MiSTer mode, `DialectSetting::AutoAny`).
    WatchingAll,
    /// A Batocera construct was met: the strict parse was aborted.
    Found,
}

impl Detection {
    fn watching(self) -> bool {
        matches!(self, Self::Watching | Self::WatchingAll)
    }
}

/// `class ThemeData`.
#[derive(Debug, Clone)]
pub struct ThemeData {
    paths: Vec<String>,
    /// The includes followed by the current load ([`MAX_INCLUDES`]).
    includes: usize,
    version: f32,
    resolution: Vec2,
    /// `mViews` (keys from [`SUPPORTED_VIEWS`] in the `retropie` dialect;
    /// custom view names too in `batocera`).
    views: Vec<(Cow<'static, str>, ThemeView)>,
    variables: HashMap<String, String>,
    dialect: ThemeDialect,
    detection: Detection,
    /// The `batocera` dialect's theme data; always `None` in `retropie`.
    ext: Option<Box<ThemeExt>>,
}

impl Default for ThemeData {
    fn default() -> Self {
        Self::new()
    }
}

thread_local! {
    /// Root theme files `auto` detection found to be `batocera` themes
    /// without a `formatVersion` of 7 (so later loads skip the aborted
    /// strict parse).
    static BATOCERA_ROOTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Adds variables to a theme's system variables (see
/// [`ThemeData::load_system_file`]).
pub type AddVariables<'a> = &'a dyn Fn(&mut BTreeMap<String, String>);

/// Forgets the dialects detected so far (theme reload, environment
/// change).
pub fn clear_dialect_cache() {
    BATOCERA_ROOTS.with(|r| r.borrow_mut().clear());
}

/// The Batocera-only attributes on nodes ES reads that make `auto` pick the
/// `batocera` dialect.
const BATOCERA_ATTRIBUTES: &[&str] = &[
    "subset",
    "ifSubset",
    "if",
    "lang",
    "region",
    "tinyScreen",
    "verticalScreen",
    "ifHelpPrompts",
    "ifCheevos",
    "ifArch",
    "ifNotArch",
    "appliesTo",
    "importProperties",
    "defaultView",
    "defaultTransition",
    "extraTransition",
    "extraTransitionSpeed",
    "extraTransitionDirection",
];

/// MiSTer mode (`DialectSetting::AutoAny`): undefined `${...}` variables
/// that only Batocera defines (its built-ins and `SystemData::loadTheme`
/// variables), by exact name...
const BATOCERA_VARIABLES: &[&str] = &[
    "lang",
    "region",
    "currentPath",
    "themePath",
    "root",
    "cheevos.username",
];

/// ...and by prefix (`system.*` beyond ES's three is checked apart).
const BATOCERA_VARIABLE_PREFIXES: &[&str] = &["global.", "screen.", "settings.", "subset."];

/// ES's system variables (`SystemData::loadTheme`): every other `system.*`
/// variable is Batocera's.
const ES_SYSTEM_VARIABLES: &[&str] = &["system.name", "system.theme", "system.fullName"];

/// MiSTer mode: an undefined variable only Batocera defines.
fn is_batocera_variable(name: &str) -> bool {
    BATOCERA_VARIABLES.contains(&name)
        || BATOCERA_VARIABLE_PREFIXES
            .iter()
            .any(|p| name.starts_with(p))
        || (name.starts_with("system.") && !ES_SYSTEM_VARIABLES.contains(&name))
}

/// MiSTer mode: a value using Batocera's `resolveSystemVariable` forms
/// (`$system`, `$language`, `$country`), which ES leaves as they are.
fn has_batocera_path_variable(value: &str) -> bool {
    value.contains('$')
        && ["$system", "$language", "$country"]
            .iter()
            .any(|v| value.contains(v))
}

/// MiSTer mode: the `sound` element names only Batocera reads (the system
/// view's theme music, `AudioManager::themeChanged`); ES reads `launch`,
/// `back` and `menuOpen`.
const BATOCERA_SOUNDS: &[&str] = &["bgsound", "directory"];

impl ThemeData {
    pub fn new() -> Self {
        Self {
            paths: Vec::new(),
            includes: 0,
            version: 0.0,
            resolution: Vec2::new(1.0, 1.0),
            views: Vec::new(),
            variables: HashMap::new(),
            dialect: ThemeDialect::RetroPie,
            detection: Detection::Off,
            ext: None,
        }
    }

    fn find_view(&self, view: &str) -> Option<&ThemeView> {
        self.views.iter().find(|(k, _)| *k == view).map(|(_, v)| v)
    }

    /// `auto` detection: `node` carries a Batocera-only attribute (or
    /// `extra="static"`). Only called while watching.
    fn has_batocera_attribute(node: XmlNode<'_>) -> bool {
        node.attributes().any(|a| {
            BATOCERA_ATTRIBUTES.contains(&a.name())
                || (a.name() == "extra" && a.value() == "static")
        })
    }

    /// `auto` detection: aborts the strict parse when watching and `found`
    /// (or when a Batocera construct was already found, see
    /// [`resolve_placeholders`](Self::resolve_placeholders)).
    fn detect(&mut self, found: impl FnOnce() -> bool) -> Result<(), ThemeException> {
        if self.detection.watching() && found() {
            self.detection = Detection::Found;
        }
        self.abort_if_found()
    }

    /// `auto` detection in MiSTer mode only: aborts the strict parse on a
    /// Batocera-only construct ES ignores (`found` is not evaluated
    /// otherwise, so ES's parse pays nothing for it).
    fn detect_ignored(&mut self, found: impl FnOnce() -> bool) -> Result<(), ThemeException> {
        if self.detection == Detection::WatchingAll && found() {
            self.detection = Detection::Found;
        }
        self.abort_if_found()
    }

    fn abort_if_found(&self) -> Result<(), ThemeException> {
        if self.detection == Detection::Found {
            return Err(ThemeException::new().with("batocera theme"));
        }
        Ok(())
    }

    /// `auto` detection at a strict parse error: the error is about a
    /// construct Batocera accepts.
    fn detect_error(&mut self, error: ThemeException, batocera: bool) -> ThemeException {
        if self.detection.watching() && batocera {
            self.detection = Detection::Found;
        }
        error
    }

    /// The dialect this theme was parsed in.
    #[cfg(test)]
    pub fn dialect(&self) -> ThemeDialect {
        self.dialect
    }

    /// Whether the theme was parsed in the `batocera` dialect.
    pub fn is_batocera(&self) -> bool {
        self.dialect == ThemeDialect::Batocera
    }

    /// `resolvePlaceholders`: replaces each `${name}` by the variable's value.
    ///
    /// ES quirk: `mVariables[name]` inserts an empty value for an undefined
    /// variable, so a later definition of that variable is ignored (variables
    /// are inserted without overwriting).
    ///
    /// ES bug fixed: a variable defined as `${v}${v}` doubles the previous
    /// one, so 30 such lines made a 2^34-byte value (the frontend ran out
    /// of memory at every start). A substitution that would make the
    /// result longer than [`MAX_VARIABLE_SIZE`] is left out.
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
                Some(value) => push_substitution(&mut out, replace, value),
                None => {
                    // auto dialect, MiSTer mode: a variable only Batocera
                    // defines (the parse stops at the next node)
                    if self.detection == Detection::WatchingAll && is_batocera_variable(replace) {
                        self.detection = Detection::Found;
                    }
                    self.variables.insert(replace.to_owned(), String::new());
                }
            }
            rest = &rest[variable_end + 1..];
        }
    }

    /// `loadFile`, in the dialect chosen by the current
    /// [`ThemeEnvironment`] (see the module documentation).
    pub fn load_file(
        &mut self,
        sys_data_map: &BTreeMap<String, String>,
        path: &str,
    ) -> Result<(), ThemeException> {
        let env = environment::environment();
        self.load_file_with(sys_data_map, path, env.dialect)
    }

    /// `loadFile` in a given dialect (`Auto`: detected).
    pub fn load_file_with(
        &mut self,
        sys_data_map: &BTreeMap<String, String>,
        path: &str,
        dialect: DialectSetting,
    ) -> Result<(), ThemeException> {
        let result = self.load_file_in(sys_data_map, path, dialect, None);
        self.share_elements();
        result
    }

    /// `loadFile` of a system's theme, in the current dialect: a theme
    /// parsed as a Batocera theme (the `batocera` dialect, or `auto` finding
    /// one) also gets the variables `batocera_vars` adds to `sys_data_map`
    /// (Batocera's `SystemData::loadTheme` variables), computed only then.
    /// With `auto`, a theme found to be a Batocera theme is parsed again
    /// with them, never without them (its `if` conditions read them).
    pub fn load_system_file(
        &mut self,
        sys_data_map: &BTreeMap<String, String>,
        batocera_vars: AddVariables<'_>,
        path: &str,
    ) -> Result<(), ThemeException> {
        let env = environment::environment();
        let result = self.load_file_in(sys_data_map, path, env.dialect, Some(batocera_vars));
        self.share_elements();
        result
    }

    /// Calls `f` on every element of every view, children included.
    fn for_each_element_mut(&mut self, f: &mut dyn FnMut(&mut ThemeElement)) {
        for (_, view) in &mut self.views {
            for (_, element) in &mut view.elements {
                element.for_each_mut(f);
            }
        }
    }

    /// Not in ES: writes `name` where a text is only `folder`, the name of
    /// the system whose theme a system borrows (`<text>ARCADE</text>`).
    pub fn rename_borrowed(&mut self, folder: &str, name: &str) {
        self.for_each_element_mut(&mut |e| {
            let named = |p: &Property| p.s.trim().eq_ignore_ascii_case(folder);
            if e.r#type == "text" && e.get_property("text").is_some_and(named) {
                e.set("text", PropertyValue::String(name.to_owned()));
            }
        });
    }

    /// Shares the identical data of the loaded elements (see
    /// `theme_data/shared.rs`): their properties, storyboards and bindings
    /// with the identical ones of the themes loaded before in the same
    /// loading pass (or of this theme outside a pass). Same elements, same
    /// answers; with Batocera's carbon, 426 of a system's 427 elements share
    /// their properties with the other systems'.
    fn share_elements(&mut self) {
        for (_, view) in &mut self.views {
            view.elements.shrink_to_fit();
        }

        if in_pass()
            && with_pass(|p| {
                let (interner, dedup) = (&mut p.properties, &mut p.storyboards);
                self.for_each_element_mut(&mut |e| {
                    dedup.share(e);
                    e.properties.freeze(interner);
                });
            })
            .is_some()
        {
            return;
        }
        let mut interner = Interner::default();
        let mut dedup = Dedup::default();
        self.for_each_element_mut(&mut |e| {
            dedup.share(e);
            e.properties.freeze(&mut interner);
        });
    }

    /// [`load_file_with`](Self::load_file_with) before the properties are
    /// shared; a Batocera parse adds `batocera_vars`' variables (see
    /// [`load_system_file`](Self::load_system_file)).
    fn load_file_in(
        &mut self,
        sys_data_map: &BTreeMap<String, String>,
        path: &str,
        dialect: DialectSetting,
        batocera_vars: Option<AddVariables<'_>>,
    ) -> Result<(), ThemeException> {
        self.includes = 0;
        let batocera_map = || {
            batocera_vars.map_or(Cow::Borrowed(sys_data_map), |add| {
                let mut map = sys_data_map.clone();
                add(&mut map);
                Cow::Owned(map)
            })
        };
        match dialect {
            DialectSetting::RetroPie => self.load_file_retropie(sys_data_map, path),
            DialectSetting::Batocera => {
                self.load_file_batocera(&batocera_map(), path, environment::environment())
            }
            DialectSetting::Auto | DialectSetting::AutoAny => {
                let known = BATOCERA_ROOTS.with(|r| r.borrow().iter().any(|p| p == path));
                if known {
                    return self.load_file_batocera(
                        &batocera_map(),
                        path,
                        environment::environment(),
                    );
                }
                self.detection = if dialect == DialectSetting::AutoAny {
                    Detection::WatchingAll
                } else {
                    Detection::Watching
                };
                let result = self.load_file_retropie(sys_data_map, path);
                let found = self.detection == Detection::Found;
                self.detection = Detection::Off;
                if !found {
                    return result;
                }
                log::debug!("ThemeData: \"{path}\" is a Batocera theme");
                BATOCERA_ROOTS.with(|r| r.borrow_mut().push(path.to_owned()));
                *self = ThemeData::new();
                self.load_file_batocera(&batocera_map(), path, environment::environment())
            }
        }
    }

    /// `loadFile` (ES's strict parser, the `retropie` dialect).
    fn load_file_retropie(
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

        match load_xml_file(path) {
            Ok(doc) => self.load_root(doc.root(), &error),
            Err(description) => Err(error.with("XML parsing error: \n    ").with(description)),
        }
    }

    /// The part of `loadFile` working on the parsed document.
    fn load_root(
        &mut self,
        doc: XmlNode<'_>,
        error: &ThemeException,
    ) -> Result<(), ThemeException> {
        let Some(root) = doc.child("theme") else {
            return Err(error.clone().with("Missing <theme> tag!"));
        };

        // parse version
        self.version = root
            .child("formatVersion")
            .map_or(-404.0, |n| n.text().as_float(-404.0));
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

        // auto dialect: Batocera's format version, or <theme defaultView>...
        let version = self.version;
        self.detect(|| version >= 7.0 || Self::has_batocera_attribute(root))?;

        // parse resolution
        let resolution = root.child("resolution").map_or("", |n| n.text().get());

        if !resolution.is_empty()
            && let Some(divider) = resolution.find(' ')
        {
            let w = &resolution[..divider];
            let h = &resolution[divider..];

            self.resolution.x = atof(w);
            self.resolution.y = atof(h);
        }

        self.parse_variables(root)?;
        self.parse_includes(root)?;
        self.parse_views(root)?;
        self.parse_features(root)
    }

    /// `parseIncludes`.
    fn parse_includes(&mut self, root: XmlNode<'_>) -> Result<(), ThemeException> {
        let mut error = ThemeException::from_files(&self.paths);
        let files_len = error.msg.len();

        for node in root.children_named("include") {
            // ES bug fixed: ES appends a `from included file "..."` line to
            // the same `error` for every include it processes, so an error
            // about a later include also named the earlier, already loaded
            // ones as if they were its parents. Each error names only its
            // own include chain (no allocation: the text is cut back).
            error.msg.truncate(files_len);
            self.detect(|| Self::has_batocera_attribute(node))?;
            let rel_path = self.resolve_placeholders(node.text().get());
            // auto dialect, MiSTer mode: an include of Batocera's
            // `$system` / `$language` / `$country` forms
            self.detect_ignored(|| has_batocera_path_variable(&rel_path))?;
            let back = self.paths.last().map_or("", String::as_str);
            let path = resolve_theme_relative_path(&rel_path, back);
            if !theme_file_exists(&path) {
                // auto dialect: Batocera skips a missing include
                let error = error
                    .with("Included file \"")
                    .with(&rel_path)
                    .with("\" not found! (resolved to \"")
                    .with(&path)
                    .with("\")");
                return Err(self.detect_error(error, true));
            }

            error
                .append("    from included file \"")
                .append(&rel_path)
                .append("\":\n    ");

            // ES bug fixed: ES follows includes without limit, so a theme
            // including itself (directly or through other files) recursed
            // until the stack overflowed (crash). Past MAX_INCLUDE_DEPTH
            // nested includes the theme fails to load with an error.
            if self.paths.len() > MAX_INCLUDE_DEPTH {
                return Err(error
                    .with("Too many nested includes (does the theme include itself?) at \"")
                    .with(&rel_path)
                    .with("\" (resolved to \"")
                    .with(&path)
                    .with("\")"));
            }
            // ES bug fixed: ES follows every include, so 30 files each
            // including the next one twice made 2^30 visits (the frontend
            // hung at every start). Past MAX_INCLUDES includes in one load
            // the theme fails to load with an error.
            self.includes += 1;
            if self.includes > MAX_INCLUDES {
                return Err(error
                    .with("Too many includes at \"")
                    .with(&rel_path)
                    .with("\" (resolved to \"")
                    .with(&path)
                    .with("\")"));
            }

            self.paths.push(path.clone());

            let include_doc = match load_xml_file(&path) {
                Ok(doc) => doc,
                Err(description) => {
                    return Err(error.with("Error parsing file: \n    ").with(description));
                }
            };

            let Some(theme) = include_doc.child("theme") else {
                return Err(error.clone().with("Missing <theme> tag!"));
            };

            // auto dialect, MiSTer mode: an included file of Batocera's
            // format version (ES reads only the root file's)
            self.detect_ignored(|| {
                theme
                    .child("formatVersion")
                    .is_some_and(|n| n.text().as_float(-404.0) >= 7.0)
            })?;

            self.parse_variables(theme)?;
            self.parse_includes(theme)?;
            self.parse_views(theme)?;
            self.parse_features(theme)?;

            self.paths.pop();
        }

        Ok(())
    }

    /// `parseFeatures`.
    fn parse_features(&mut self, root: XmlNode<'_>) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        for node in root.children_named("feature") {
            self.detect(|| Self::has_batocera_attribute(node))?;
            let Some(supported_attr) = node.attribute("supported").map(|a| a.value()) else {
                return Err(error.with("Feature missing \"supported\" attribute!"));
            };

            if SUPPORTED_FEATURES.contains(&supported_attr) {
                self.parse_views(node)?;
            } else {
                // auto dialect, MiSTer mode: one of Batocera's features
                self.detect_ignored(|| element_map::SUPPORTED_FEATURES.contains(&supported_attr))?;
            }
        }

        Ok(())
    }

    /// `parseVariables`.
    fn parse_variables(&mut self, root: XmlNode<'_>) -> Result<(), ThemeException> {
        let Some(variables) = root.child("variables") else {
            return Ok(());
        };

        // auto dialect: Batocera reads every <variables> block, filtered
        if self.detection == Detection::Watching {
            self.detect(|| {
                root.children_named("variables").any(|v| {
                    Self::has_batocera_attribute(v)
                        || v.children().any(Self::has_batocera_attribute)
                })
            })?;
        }

        for it in variables.children() {
            let key = it.name();
            // auto dialect, MiSTer mode: Batocera's
            // `<variable name="..." value="..."/>` form
            self.detect_ignored(|| key == "variable" && it.attribute("name").is_some())?;
            let val = self.resolve_placeholders(it.text().get());

            // ES bug fixed: see resolve_placeholders (a text too long)
            if !val.is_empty() && !self.variables.contains_key(key) && !too_long(key, &val) {
                self.variables.insert(key.to_owned(), val);
            }
        }

        Ok(())
    }

    /// `parseViews`.
    fn parse_views(&mut self, root: XmlNode<'_>) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        // parse views
        for node in root.children() {
            // ES walks `children("view")`: the same views, and the walk
            // notes the root elements only Batocera reads (auto dialect,
            // MiSTer mode)
            if node.name() != "view" {
                self.detect_ignored(|| matches!(node.name(), "customView" | "subset"))?;
                continue;
            }
            self.detect(|| Self::has_batocera_attribute(node))?;
            let Some(name_attr) = node.attribute("name").map(|a| a.value()) else {
                return Err(error.with("View missing \"name\" attribute!"));
            };

            for view_key in split_names(name_attr) {
                if let Some(&view_key) = SUPPORTED_VIEWS.iter().find(|v| **v == view_key) {
                    let index = match self.views.iter().position(|(k, _)| *k == view_key) {
                        Some(index) => index,
                        None => {
                            self.views
                                .push((Cow::Borrowed(view_key), ThemeView::default()));
                            self.views.len() - 1
                        }
                    };
                    let mut view = std::mem::take(&mut self.views[index].1);
                    let result = self.parse_view(node, &mut view);
                    self.views[index].1 = view;
                    result?;
                } else {
                    // auto dialect, MiSTer mode: one of Batocera's views
                    // (`menu`, `screen`, `splash`, `gamecarousel`)
                    self.detect_ignored(|| element_map::SUPPORTED_VIEWS.contains(&view_key))?;
                }
            }
        }

        Ok(())
    }

    /// `parseView`.
    fn parse_view(
        &mut self,
        root: XmlNode<'_>,
        view: &mut ThemeView,
    ) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        for node in root.children() {
            self.detect(|| Self::has_batocera_attribute(node))?;
            let Some(name_attr) = node.attribute("name").map(|a| a.value()) else {
                // auto dialect: Batocera skips an element without name
                let error = error
                    .with("Element of type \"")
                    .with(node.name())
                    .with("\" missing \"name\" attribute!");
                return Err(self.detect_error(error, true));
            };

            let Some((elem_type, type_map)) = find_element_type(node.name()) else {
                // auto dialect: one of Batocera's element types
                let batocera = element_map::find_element_type(node.name()).is_some();
                let error = error
                    .with("Unknown element of type \"")
                    .with(node.name())
                    .with("\"!");
                return Err(self.detect_error(error, batocera));
            };

            // auto dialect, MiSTer mode: the theme music only Batocera plays
            self.detect_ignored(|| {
                elem_type == "sound" && split_names(name_attr).any(|n| BATOCERA_SOUNDS.contains(&n))
            })?;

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
        root: XmlNode<'_>,
        root_name: &'static str,
        type_map: PropertyTypeMap,
        element: &mut ThemeElement,
    ) -> Result<(), ThemeException> {
        let error = ThemeException::from_files(&self.paths);

        element.r#type = root_name;
        element.extra = root.attribute("extra").is_some_and(|a| a.as_bool());

        for node in root.children() {
            self.detect(|| Self::has_batocera_attribute(node))?;
            let node_name = node.name();
            let Some(&(name, property_type)) = type_map.iter().find(|(n, _)| *n == node_name)
            else {
                // auto dialect: a property, storyboard, child element...
                // Batocera accepts for this type
                let batocera = batocera::accepts_child(root_name, node_name);
                let error = error
                    .with("Unknown property type \"")
                    .with(node_name)
                    .with("\" (for element of type ")
                    .with(root_name)
                    .with(").");
                return Err(self.detect_error(error, batocera));
            };

            let text = node.text().get();
            let str = self.resolve_placeholders(text);
            // auto dialect, MiSTer mode: Batocera's `$system` forms (and a
            // Batocera variable `resolve_placeholders` just met)
            self.detect_ignored(|| has_batocera_path_variable(&str))?;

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
                    let val = match parse_pair(&str) {
                        Some(val) => val,
                        None => {
                            let e = invalid_pair(&error, name, &str);
                            return Err(self.detect_error(e, batocera::is_single_number(&str)));
                        }
                    };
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
                    let val = match parse_pair(&str) {
                        Some(val) => val,
                        None => {
                            let e = invalid_pair(&error, name, &str);
                            return Err(self.detect_error(e, batocera::is_single_number(&str)));
                        }
                    };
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
                        resolve_theme_relative_path(&str, back)
                    };
                    if !theme_file_exists(&path) {
                        log::warn!("{}", missing_file_warning(&error, text, &path));
                    }
                    element.set(name, PropertyValue::String(path));
                }
                ElementPropertyType::Color => {
                    let color = match get_hex_color(&str) {
                        Ok(color) => color,
                        Err(e) => {
                            // auto dialect: an HTML color or a binding
                            let batocera = html_color::is_html_color(&str)
                                || str == "transparent"
                                || binding::is_binding(&str);
                            return Err(self.detect_error(e, batocera));
                        }
                    };
                    element.set(name, PropertyValue::UInt(color));
                }
                ElementPropertyType::Float => {
                    let float_val = atof(&str);
                    element.set(name, PropertyValue::Float(float_val));
                }
                ElementPropertyType::Boolean => {
                    // only look at first char
                    // 1*, t* (true), T* (True), y* (yes), Y* (YES)
                    let bool_val = pugixml::as_bool(&str);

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

    /// `makeExtras`: the components of the view's `extra="true"` elements,
    /// in theme order, themed with every property and a default z-index of
    /// 10. Components come from [`register_extra_factory`].
    pub fn make_extras(theme: &Rc<ThemeData>, view: &str) -> Vec<ComponentRef> {
        Self::make_extras_named(theme, view)
            .into_iter()
            .map(|(_, comp)| comp)
            .collect()
    }

    /// [`ThemeData::make_extras`] with each component's element name
    /// (Batocera's `getTag`).
    pub fn make_extras_named(theme: &Rc<ThemeData>, view: &str) -> Vec<(String, ComponentRef)> {
        Self::make_extras_prepared(theme, view, &mut |_| {})
    }

    /// [`ThemeData::make_extras_named`], `prepare` called on each component
    /// before it is themed (not in ES: the system view defers the loading
    /// of its image extras, see `ImageComponent::set_deferred`).
    pub fn make_extras_prepared(
        theme: &Rc<ThemeData>,
        view: &str,
        prepare: &mut dyn FnMut(&mut dyn GuiComponent),
    ) -> Vec<(String, ComponentRef)> {
        let mut comps = Vec::new();

        let Some(view_it) = theme.find_view(view) else {
            return comps;
        };

        for (key, elem) in &view_it.elements {
            if elem.extra {
                let t = elem.r#type;
                let comp = if t == "image" || t == "text" {
                    extra_factory(t)
                } else if theme.is_batocera() {
                    // Batocera's extras of any type (containers, rectangles,
                    // clocks...): the components register their factories
                    let factory = extra_factory(t);
                    if factory.is_none() {
                        log::debug!(
                            "ThemeData::makeExtras: no component yet for [{view}.{key}] of type \"{t}\""
                        );
                        continue;
                    }
                    factory
                } else {
                    None
                };
                // ES bug fixed: ES dereferences a NULL component for any
                // other type (crash); a missing factory is a wiring bug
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
                    prepare(&mut *c);
                    c.apply_theme(theme, view, key, theme_flags::ALL);
                }
                comps.push((key.clone(), comp));
            }
        }

        comps
    }

    /// `getThemeSets`: the folders of `/etc/emulationstation/themes` then
    /// `~/.emulationstation/themes`, by name (a set of the home folder
    /// replaces a system one with the same name).
    ///
    /// On a Batocera installation, Batocera's folders and order:
    /// `/userdata/themes`, `/usr/share/emulationstation/themes`, the
    /// configuration folder's `themes` and RetroPie's
    /// `/etc/emulationstation/themes`, each once, a later folder's set
    /// replacing an earlier one's (Batocera quirk: the system's sets
    /// replace the user's).
    pub fn get_theme_sets() -> BTreeMap<String, ThemeSet> {
        let paths = theme_set_folders();
        let paths = &paths[..];
        if !in_pass() {
            return theme_sets_in(paths);
        }

        // a theme loading pass (see FileCacheScope): listed once
        let cached = with_pass(|p| match &p.theme_sets {
            Some((listed, sets)) if listed[..] == paths[..] => Some(sets.clone()),
            _ => None,
        });
        if let Some(Some(sets)) = cached {
            return sets;
        }
        let sets = theme_sets_in(paths);
        with_pass(|p| p.theme_sets = Some((paths.to_vec(), sets.clone())));
        sets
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

/// The folders `getThemeSets` lists, in order (see
/// [`ThemeData::get_theme_sets`]).
fn theme_set_folders() -> Vec<String> {
    if !crate::core::installation::is_batocera() {
        return vec![
            "/etc/emulationstation/themes".to_owned(),
            fs::get_home_path() + "/.emulationstation/themes",
        ];
    }
    let p = crate::core::paths::get();
    let mut folders: Vec<String> = Vec::with_capacity(4);
    for folder in [
        p.user_themes.clone(),
        p.themes.clone(),
        p.user_emulation_station.clone() + "/themes",
        "/etc/emulationstation/themes".to_owned(),
    ] {
        if !folder.is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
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
            // Batocera: hidden folders (the theme installer's `.tmp`) are
            // not theme sets
            if fs::get_file_name(&it).starts_with('.') {
                continue;
            }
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
/// ES bug fixed: any other count of space-separated values leaves ES's
/// `Vector4f val` uninitialized (undefined behavior); it is zero here.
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

    /// These tests characterize ES's strict parser: the `retropie` dialect
    /// is forced (`auto` would re-parse ES's error cases as Batocera
    /// themes, see `auto_dialect_*`).
    trait Strict {
        fn load_strict(
            &mut self,
            sys: &BTreeMap<String, String>,
            path: &str,
        ) -> Result<(), ThemeException>;
    }

    impl Strict for ThemeData {
        fn load_strict(
            &mut self,
            sys: &BTreeMap<String, String>,
            path: &str,
        ) -> Result<(), ThemeException> {
            let r = self.load_file_with(sys, path, DialectSetting::RetroPie);
            assert_eq!(self.dialect(), ThemeDialect::RetroPie);
            r
        }
    }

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
        t.load_strict(&BTreeMap::new(), &path).map(|()| t)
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
        t.load_strict(&sys_map(), &path).unwrap();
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
        let e = t.load_strict(&BTreeMap::new(), &main).unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n  (from included file \"{a}\")\n  (from included file \"{b}\")\n    Unknown element of type \"bogus\"!"
            )
        );
    }

    #[test]
    fn self_including_themes_fail_to_load() {
        // ES bug fixed: ES recursed until the stack overflowed
        let dir = Dir::new();
        let main = dir.write("theme.xml", &theme("<include>./theme.xml</include>"));
        let mut t = ThemeData::new();
        let e = t.load_strict(&BTreeMap::new(), &main).unwrap_err();
        assert!(
            e.what().ends_with(&format!(
                "Too many nested includes (does the theme include itself?) at \"./theme.xml\" (resolved to \"{main}\")"
            )),
            "{}",
            e.what()
        );

        dir.write("a.xml", &theme("<include>./b.xml</include>"));
        dir.write("b.xml", &theme("<include>./a.xml</include>"));
        let main = dir.write("cycle.xml", &theme("<include>./a.xml</include>"));
        let mut t = ThemeData::new();
        let e = t.load_strict(&BTreeMap::new(), &main).unwrap_err();
        assert!(
            e.what().contains("Too many nested includes"),
            "{}",
            e.what()
        );

        // a deep but finite chain still loads
        for i in 0..MAX_INCLUDE_DEPTH - 1 {
            dir.write(
                &format!("d{i}.xml"),
                &theme(&format!("<include>./d{}.xml</include>", i + 1)),
            );
        }
        dir.write(&format!("d{}.xml", MAX_INCLUDE_DEPTH - 1), &theme(""));
        let main = dir.write("deep.xml", &theme("<include>./d0.xml</include>"));
        let mut t = ThemeData::new();
        assert!(t.load_strict(&BTreeMap::new(), &main).is_ok());
    }

    /// `levels` files, each including the next one twice: 2^(levels+1) - 2
    /// includes from `main.xml`.
    fn include_fan_out(dir: &Dir, levels: usize) -> String {
        for i in 0..levels {
            let next = format!("<include>./f{}.xml</include>", i + 1);
            dir.write(&format!("f{i}.xml"), &theme(&next.repeat(2)));
        }
        dir.write(&format!("f{levels}.xml"), &theme(""));
        dir.write("main.xml", &theme(&"<include>./f1.xml</include>".repeat(2)))
    }

    #[test]
    fn include_fan_out_is_bounded() {
        // ES bug fixed: every include was followed (2^n visits)
        let dir = Dir::new();
        // 2^10 - 2 includes: loads
        let main = include_fan_out(&dir, 9);
        let mut t = ThemeData::new();
        assert!(t.load_strict(&BTreeMap::new(), &main).is_ok());
        // 2^11 - 2: too many
        let main = include_fan_out(&dir, 10);
        let mut t = ThemeData::new();
        let e = t.load_strict(&BTreeMap::new(), &main).unwrap_err();
        assert!(e.what().contains("Too many includes at"), "{}", e.what());
        // the count is per load
        let main = include_fan_out(&dir, 9);
        let mut t = ThemeData::new();
        assert!(t.load_strict(&BTreeMap::new(), &main).is_ok());
        assert!(t.load_strict(&BTreeMap::new(), &main).is_ok());
    }

    #[test]
    fn variables_cannot_double_into_gigabytes() {
        // ES bug fixed: each `${v}${v}` doubled the previous variable
        let dir = Dir::new();
        let mut vars = String::from("<v0>abcdefgh</v0>");
        for i in 1..=30 {
            vars += &format!("<v{i}>${{v{}}}${{v{}}}</v{i}>", i - 1, i - 1);
        }
        let body = format!(
            "<variables>{vars}</variables><view name=\"basic\">\
             <text name=\"t\"><text>${{v30}}</text></text>\
             <text name=\"u\"><text>${{v13}}</text></text></view>"
        );
        let t = load(&dir, "theme.xml", &body).unwrap();
        let text = |name: &str| {
            t.get_element("basic", name, "text")
                .unwrap()
                .get_string("text")
                .len()
        };
        // 8 * 2^13 bytes: kept whole
        assert_eq!(text("u"), MAX_VARIABLE_SIZE);
        assert!(text("t") <= MAX_VARIABLE_SIZE);
        assert!(t.variables.values().all(|v| v.len() <= MAX_VARIABLE_SIZE));
    }

    #[test]
    fn include_errors_name_only_their_own_include_chain() {
        let dir = Dir::new();
        dir.write("ok.xml", &theme(""));
        let main = dir.write(
            "theme.xml",
            &theme("<include>./ok.xml</include><include>./missing.xml</include>"),
        );
        let mut t = ThemeData::new();
        let e = t.load_strict(&BTreeMap::new(), &main).unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n    Included file \"./missing.xml\" not found! (resolved to \"{}/missing.xml\")",
                dir.path
            )
        );

        // ES bug fixed: the earlier sibling includes are not listed; a
        // nested include's error still names its parents
        dir.write("notheme.xml", "<other/>");
        dir.write("nested.xml", &theme("<include>./missing.xml</include>"));
        let main = dir.write(
            "theme2.xml",
            &theme(
                "<include>./ok.xml</include><include>./ok.xml</include><include>./notheme.xml</include>",
            ),
        );
        let e = ThemeData::new()
            .load_strict(&BTreeMap::new(), &main)
            .unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n        from included file \"./notheme.xml\":\n    Missing <theme> tag!"
            )
        );
        let main = dir.write(
            "theme3.xml",
            &theme("<include>./ok.xml</include><include>./nested.xml</include>"),
        );
        let e = ThemeData::new()
            .load_strict(&BTreeMap::new(), &main)
            .unwrap_err();
        assert_eq!(
            e.what(),
            format!(
                "from theme \"{main}\"\n  (from included file \"{0}/nested.xml\")\n    Included file \"./missing.xml\" not found! (resolved to \"{0}/missing.xml\")",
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
            .load_strict(&BTreeMap::new(), &main)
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
            .load_strict(&BTreeMap::new(), &main)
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
        // `~` resolves through the process-wide home path, which other tests
        // change under this lock.
        let _home = fs::test_home_lock();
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
                .load_strict(&BTreeMap::new(), &path)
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
            .load_strict(&BTreeMap::new(), &missing)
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
            (&home, ".tmp/x"),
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
    fn resolve_theme_relative_path_agrees_with_es() {
        let _home = fs::test_home_lock();
        let dir = Dir::new();
        let file = dir.write("sub/theme.xml", "<theme/>");
        let link = format!("{}/link.xml", dir.path);
        std::os::unix::fs::symlink(&file, &link).unwrap();
        for theme_file in [&file, &link] {
            for path in [
                "./art/logo.png",
                "art/logo.png",
                "./../carbon.xml",
                "~/x.png",
                "/abs/x.png",
                "",
                ".",
                "./",
                "a//b/",
                "été/x.png",
            ] {
                assert_eq!(
                    resolve_theme_relative_path(path, theme_file),
                    fs::resolve_relative_path(path, theme_file, true, false),
                    "{path} from {theme_file}"
                );
            }
        }
    }

    #[test]
    fn file_cache_keys_name_the_same_file() {
        let dir = Dir::new();
        dir.write("carbon/snes/theme.xml", "");
        dir.write("carbon/carbon.xml", "");
        dir.write("other/x/y", "");
        dir.write("other/y", "");
        let root = &dir.path;
        // a link before `..`: `link/..` is the link target's parent
        std::os::unix::fs::symlink(format!("{root}/other/x"), format!("{root}/carbon/link"))
            .unwrap();
        let key = |p: &str| file_cache_key(p).into_owned();

        let carbon = format!("{root}/carbon/carbon.xml");
        assert_eq!(key(&format!("{root}/carbon/snes/../carbon.xml")), carbon);
        assert_eq!(
            key(&format!("{root}/carbon/snes/../../carbon/carbon.xml")),
            carbon
        );
        // kept as is: no `..`, a link or a missing folder before `..`,
        // `.` or empty components, relative paths
        for kept in [
            carbon.clone(),
            format!("{root}/carbon/link/../carbon.xml"),
            format!("{root}/carbon/missing/../carbon.xml"),
            format!("{root}/carbon/snes/theme.xml/../carbon.xml"),
            format!("{root}/carbon/./snes/../carbon.xml"),
            format!("{root}/carbon//snes/../carbon.xml"),
            "carbon/snes/../carbon.xml".to_owned(),
            "/..".to_owned(),
            "/../x".to_owned(),
        ] {
            assert_eq!(key(&kept), kept);
        }
        // every key names the file its path names
        let same = |a: &str, b: &str| {
            use std::os::unix::fs::MetadataExt;
            let (a, b) = (std::fs::metadata(a).unwrap(), std::fs::metadata(b).unwrap());
            (a.dev(), a.ino()) == (b.dev(), b.ino())
        };
        for path in [
            format!("{root}/carbon/snes/../carbon.xml"),
            format!("{root}/carbon/link/../y"),
        ] {
            assert!(same(&path, &key(&path)), "{path}");
        }
    }

    #[test]
    fn theme_file_exists_agrees_with_stat_in_a_pass() {
        let _lock = fs::test_home_lock();
        let dir = Dir::new();
        dir.write("art/x.png", "");
        dir.write("sys/theme.xml", "");
        let root = &dir.path;
        std::os::unix::fs::symlink(format!("{root}/art"), format!("{root}/link")).unwrap();
        let _pass = FileCacheScope::new();
        for rel in [
            "sys/../art/x.png",
            "sys/../art/missing.png",
            "missing/../art/x.png",
            "sys/theme.xml/../../art/x.png",
            "link/../art/x.png",
            "sys/../sys/../art/x.png",
            "art/x.png",
        ] {
            let path = format!("{root}/{rel}");
            let expected = std::fs::metadata(&path).is_ok();
            assert_eq!(theme_file_exists(&path), expected, "{path}");
            // cached under the theme's spelling, like ES's `exists`
            assert_eq!(fs::exists(&path), expected, "{path}");
        }
        assert!(theme_file_exists(":/frame.png"));
    }

    #[test]
    fn theme_canonical_paths_agree_with_es_and_last_one_pass() {
        let _lock = fs::test_home_lock();
        let dir = Dir::new();
        dir.write("real/art/x.png", "");
        dir.write("real/views/menu.xml", "");
        let root = &dir.path;
        let link = |target: &str, at: &str| {
            std::os::unix::fs::symlink(target, format!("{root}/{at}")).unwrap();
        };
        // the theme folder through a link (the harness's home), a relative
        // link, a link cycle and a dangling link
        link(&format!("{root}/real"), "theme");
        link("real/art", "art");
        link("loop_b", "loop_a");
        link("loop_a", "loop_b");
        link("nowhere", "dangling");
        let paths: Vec<String> = [
            "theme/views/../art/x.png",
            "theme/views/../../theme/art/x.png",
            "theme/views/./../art/missing.png",
            "art/../views/menu.xml",
            "real/views/../art/x.png",
            "loop_a/x/../y",
            "dangling/../x",
            "theme/views/../../../../../..",
        ]
        .iter()
        .map(|rel| format!("{root}/{rel}"))
        .chain(["relative/./x".to_owned(), ":/help.svg".to_owned()])
        .collect();

        // without a pass: ES's getCanonicalPath
        let es: Vec<String> = paths.iter().map(|p| fs::get_canonical_path(p)).collect();
        for (path, es) in paths.iter().zip(&es) {
            assert_eq!(theme_canonical_path(path), *es, "{path}");
        }
        assert_eq!(es[0], format!("{root}/real/art/x.png"));

        {
            let _pass = FileCacheScope::new();
            for _ in 0..2 {
                for (path, es) in paths.iter().zip(&es) {
                    assert_eq!(theme_canonical_path(path), *es, "{path}");
                }
            }
            // remembered for the pass: the link changed meanwhile is not
            // seen (the theme's files don't change during a pass)
            std::fs::remove_file(format!("{root}/theme")).unwrap();
            assert_eq!(theme_canonical_path(&paths[0]), es[0]);
            // a path not asked yet reuses the folders' answers
            assert_eq!(
                theme_canonical_path(&format!("{root}/theme/views/../art/y.png")),
                format!("{root}/real/art/y.png")
            );
            let kept = with_pass(|p| (p.canonical_paths.len(), p.link_targets.len())).unwrap();
            assert!(kept.0 <= paths.len() + 1 && kept.1 > 0, "{kept:?}");
        }
        // the next pass asks the file system again
        let _pass = FileCacheScope::new();
        assert_eq!(
            theme_canonical_path(&paths[0]),
            format!("{root}/theme/art/x.png")
        );
    }

    #[test]
    fn pass_caches_are_bounded() {
        let mut map = HashMap::new();
        for i in 0..PASS_CANONICAL_PATHS_MAX + 10 {
            bounded_insert(&mut map, &format!("/p{i}"), i);
            assert!(map.len() <= PASS_CANONICAL_PATHS_MAX);
        }
        // a known key never clears the map
        let len = map.len();
        bounded_insert(&mut map, &format!("/p{}", PASS_CANONICAL_PATHS_MAX + 9), 0);
        assert_eq!(map.len(), len);
    }

    #[test]
    fn a_loading_pass_shares_parsed_files_between_threads() {
        let _lock = fs::test_home_lock();
        let dir = Dir::new();
        dir.write(
            "carbon.xml",
            &theme(r#"<view name="basic"><text name="t"><text>one</text></text></view>"#),
        );
        for system in ["a", "b"] {
            dir.write(
                &format!("{system}/theme.xml"),
                &theme("<include>./../carbon.xml</include>"),
            );
        }
        let load_text = |system: &str| {
            let mut t = ThemeData::new();
            t.load_file_with(
                &BTreeMap::new(),
                &format!("{}/{system}/theme.xml", dir.path),
                DialectSetting::RetroPie,
            )
            .unwrap();
            t.get_element("basic", "t", "text")
                .unwrap()
                .get_string("text")
                .to_owned()
        };
        {
            let _pass = FileCacheScope::new();
            assert_eq!(load_text("a"), "one");
            dir.write(
                "carbon.xml",
                &theme(r#"<view name="basic"><text name="t"><text>two</text></text></view>"#),
            );
            // another system, on another thread: the pass's parse
            let other = std::thread::scope(|s| {
                s.spawn(|| {
                    let _worker = FileCacheScope::new();
                    load_text("b")
                })
                .join()
                .unwrap()
            });
            assert_eq!(other, "one");
        }
        // the next pass reads it again
        assert_eq!(load_text("b"), "two");
        assert!(LOADING_PASS.lock().unwrap().is_none());
    }

    #[test]
    fn threads_asking_for_a_file_together_share_one_parse() {
        let _lock = fs::test_home_lock();
        let dir = Dir::new();
        let path = dir.write("carbon.xml", &theme(r#"<view name="basic"/>"#));
        let missing = format!("{}/missing.xml", dir.path);
        let missing_error = load_xml_file(&missing).err().unwrap();
        let _pass = FileCacheScope::new();
        let start = std::sync::Barrier::new(8);
        let docs = std::thread::scope(|s| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        let _worker = FileCacheScope::new();
                        start.wait();
                        (load_xml_file(&path), load_xml_file(&missing))
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        let first = docs[0].0.as_ref().unwrap();
        for (doc, missing) in &docs {
            // the same document: one read and parse for every thread
            assert!(Arc::ptr_eq(doc.as_ref().unwrap(), first));
            assert_eq!(missing.as_ref().err(), Some(&missing_error));
        }
        assert!(Arc::ptr_eq(&load_xml_file(&path).unwrap(), first));
    }

    #[test]
    fn batocera_installation_lists_batocera_s_theme_folders() {
        let _home = fs::test_home_lock();
        let home = Dir::new();
        let system = format!("{}/system", home.path);
        fs::set_home_path(&system);
        assert_eq!(
            theme_set_folders(),
            [
                "/etc/emulationstation/themes".to_owned(),
                format!("{system}/.emulationstation/themes")
            ]
        );
        crate::core::installation::set_batocera_for_test(true);
        assert_eq!(
            theme_set_folders(),
            [
                format!("{}/themes", home.path),
                "/usr/share/emulationstation/themes".to_owned(),
                format!("{system}/configs/emulationstation/themes"),
                "/etc/emulationstation/themes".to_owned(),
            ]
        );
        // the user's sets: /userdata/themes
        home.write("themes/NeoGeo/theme.xml", "");
        let sets = ThemeData::get_theme_sets();
        assert_eq!(sets["NeoGeo"].path, format!("{}/themes/NeoGeo", home.path));
    }

    #[test]
    fn theme_sets_are_listed_once_per_loading_pass() {
        let _home = fs::test_home_lock();
        let home = Dir::new();
        fs::set_home_path(&home.path);
        home.write(".emulationstation/themes/a/x", "");
        let names = || {
            ThemeData::get_theme_sets()
                .into_keys()
                .collect::<Vec<_>>()
                .join(",")
        };

        // no pass: listed at each call, like ES
        assert_eq!(names(), "a");
        home.write(".emulationstation/themes/b/x", "");
        assert_eq!(names(), "a,b");

        {
            let _pass = FileCacheScope::new();
            assert_eq!(names(), "a,b");
            home.write(".emulationstation/themes/c/x", "");
            // the pass keeps its listing, on every thread
            assert_eq!(names(), "a,b");
            let other_thread = std::thread::scope(|s| {
                s.spawn(|| {
                    let _worker = FileCacheScope::new();
                    names()
                })
                .join()
                .unwrap()
            });
            assert_eq!(other_thread, "a,b");
            // still alive after the worker's scope
            assert_eq!(names(), "a,b");

            // another home is listed again
            let other = Dir::new();
            other.write(".emulationstation/themes/z/x", "");
            fs::set_home_path(&other.path);
            assert_eq!(names(), "z");
            fs::set_home_path(&home.path);
        }

        // the next pass lists again
        assert_eq!(names(), "a,b,c");
        let _pass = FileCacheScope::new();
        assert_eq!(names(), "a,b,c");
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
