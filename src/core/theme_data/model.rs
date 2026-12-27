//! The parsed data the `batocera` dialect adds to themes, views and
//! elements. Each lives behind an `Option<Box<...>>` that stays `None` for
//! a `retropie` theme: a RetroPie element, view or theme pays one null
//! pointer and nothing else.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::binding::Binding;
use super::environment::ThemeEnvironment;
use super::storyboard::Storyboard;
use super::{Property, ThemeElement};
use crate::core::utils::pugixml::XmlNodeRef;

/// Batocera's `ThemeElement::extra` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtraMode {
    /// A built-in element (`md_*`, `logo`, `gamelist`...).
    #[default]
    None,
    /// `extra="true"`, or a type that is always an extra (`container`,
    /// `stackpanel`, `rectangle`, `clock`...).
    Normal,
    /// `extra="static"`: in the system view, an extra that does not slide
    /// with the carousel.
    Static,
    /// An extra of a per-game theme file (`gameextras`).
    PerGame,
    /// The root of an `<itemTemplate>` or a `<groupTemplate>`.
    Template,
}

/// The data a `batocera` element has beyond ES's properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ElementExt {
    pub(crate) extra_mode: ExtraMode,
    /// `name_binding` properties: the property's binding expression.
    pub(crate) bindings: Vec<(Cow<'static, str>, Arc<Binding>)>,
    /// One storyboard per event, in definition order.
    pub(crate) storyboards: Vec<Arc<Storyboard>>,
    /// Themed child elements, item templates and shaders.
    pub(crate) children: Vec<(String, ThemeElement)>,
    /// Properties whose names are not in the element map: shader uniforms
    /// and `menuIcons` entries.
    pub(crate) dyn_properties: Vec<(Box<str>, Property)>,
}

/// `v.push(item)` without spare capacity: the lists of the `batocera`
/// extension are kept for the theme's life and hold a few entries (a
/// storyboard per event, a few bindings or children), so growing them one
/// entry at a time costs less than the capacity doubling leaves unused.
pub(crate) fn push_exact<T>(v: &mut Vec<T>, item: T) {
    v.reserve_exact(1);
    v.push(item);
}

/// A property name: one of the element map (static) or a free-form one
/// (shader uniforms, menu icons).
#[derive(Debug, Clone, Copy)]
pub(crate) enum PropName<'a> {
    Static(&'static str),
    Dyn(&'a str),
}

impl PropName<'_> {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            PropName::Static(s) => s,
            PropName::Dyn(s) => s,
        }
    }
}

/// What a `batocera` view has beyond its elements (Batocera's
/// `ThemeView`).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewInfo {
    /// The name shown in the view style menu (custom views; empty for a
    /// standard view that was not renamed).
    pub display_name: String,
    /// A custom view's root ancestor (`basic`, `detailed`, `grid`,
    /// `video`, `gamecarousel`...); empty when it inherits nothing (it
    /// behaves as `basic`).
    pub base_type: String,
    /// Every ancestor, nearest first.
    pub base_types: Vec<String>,
    /// Declared with `<customView>`.
    pub is_custom: bool,
    /// `extraTransition` (`fade`, `slide`, `fade & slide`, `instant`).
    pub extra_transition: String,
    /// `extraTransitionDirection` (`horizontal`, `vertical`).
    pub extra_transition_direction: String,
    /// `extraTransitionSpeed` in milliseconds, -1 when not set.
    pub extra_transition_speed: f32,
}

impl Default for ViewInfo {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            base_type: String::new(),
            base_types: Vec::new(),
            is_custom: false,
            extra_transition: String::new(),
            extra_transition_direction: String::new(),
            extra_transition_speed: -1.0,
        }
    }
}

impl ViewInfo {
    /// `isOfType`: the view is `view_type` or inherits it.
    #[cfg(test)]
    pub fn is_of_type(&self, view_type: &str) -> bool {
        self.base_type == view_type || self.base_types.iter().any(|t| t == view_type)
    }
}

/// A subset entry (Batocera's `Subset`): one selectable variant of a theme
/// option (`colorset`, `iconset`, `systemview`, `gamelistview`, `menu`,
/// `region` or a theme-defined name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Subset {
    /// The option (`colorset`...).
    pub subset: String,
    /// The variant (`dark`...).
    pub name: String,
    /// The variant's label (`displayName`, the name by default).
    pub display_name: String,
    /// Views the option applies to (`appliesTo`); empty for a theme-wide
    /// option.
    pub applies_to: Vec<String>,
    /// The option's label (`subSetDisplayName`).
    pub sub_set_display_name: String,
}

/// A shader attached to an element (`Renderer::ShaderInfo`): its file and
/// its uniforms.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShaderSpec {
    pub path: String,
    /// Uniform values as written.
    pub parameters: Vec<(String, String)>,
    /// Uniforms bound to an expression.
    pub bindings: Vec<(String, Arc<Binding>)>,
}

/// The theme-level data of a `batocera` theme.
#[derive(Debug, Clone)]
pub(crate) struct ThemeExt {
    pub(crate) env: Arc<ThemeEnvironment>,
    /// `mSystemThemeFolder` (`system.theme`, or `default` after a
    /// `$system` include fell back to it).
    pub(crate) system_theme_folder: String,
    /// `<theme defaultView>`.
    pub(crate) default_view: String,
    /// `<theme defaultTransition>`.
    pub(crate) default_transition: String,
    /// Registered subset entries, in encounter order.
    pub(crate) subsets: Vec<Subset>,
    /// `mSubsetDefault`.
    pub(crate) subset_defaults: Vec<(String, String)>,
    /// Variables whose last definition evaluated to a number (the typed
    /// value Batocera keeps in `mEvaluatorVariables`).
    pub(crate) numbers: HashMap<String, f64>,
    /// Set while a per-game theme file is appended.
    pub(crate) per_game_override: bool,
    /// Settings read during this load (subset selections), so each is
    /// looked up once.
    pub(crate) setting_cache: RefCell<Vec<(String, String)>>,
    /// The child elements open around the one being parsed (bounded, see
    /// `batocera::MAX_ELEMENT_DEPTH`).
    pub(crate) element_depth: usize,
    /// `mTemplates`: the `<template>`s by name.
    pub(crate) templates: Vec<(String, XmlNodeRef)>,
    /// The nodes made by the imports of this load (bounded, see
    /// `batocera::templates::MAX_IMPORTED_NODES`).
    pub(crate) imported_nodes: usize,
}

impl ThemeExt {
    pub(crate) fn new(env: Arc<ThemeEnvironment>, system_theme_folder: String) -> Self {
        Self {
            env,
            system_theme_folder,
            default_view: String::new(),
            default_transition: String::new(),
            subsets: Vec::new(),
            subset_defaults: Vec::new(),
            numbers: HashMap::new(),
            per_game_override: false,
            setting_cache: RefCell::new(Vec::new()),
            element_depth: 0,
            templates: Vec::new(),
            imported_nodes: 0,
        }
    }

    /// A string setting, empty when missing, read once per load.
    pub(crate) fn setting(&self, name: &str) -> String {
        if let Some((_, v)) = self.setting_cache.borrow().iter().find(|(k, _)| k == name) {
            return v.clone();
        }
        let value = self.env.setting_or_empty(name);
        self.setting_cache
            .borrow_mut()
            .push((name.to_owned(), value.clone()));
        value
    }
}
