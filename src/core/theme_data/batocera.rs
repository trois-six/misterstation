//! The `batocera` theme dialect: Batocera's `ThemeData` loading rules
//! (`loadFile`, `parseTheme`, filters, subsets, includes, custom views,
//! elements, properties), re-implemented from Batocera's behavior on the
//! port's data model, with Batocera's bugs fixed where
//! `docs/porting/batocera-theme.md` says so.
//!
//! Everything here runs at theme load time only. A `retropie` theme never
//! reaches this module.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use super::binding::{self, Binding};
use super::element_map::{self, AUTO_EXTRA_TYPES};
use super::environment::{self, ThemeEnvironment};
use super::expr::{self, Scope, Value};
use super::model::{ExtraMode, PropName, Subset, ThemeExt, ViewInfo};
use super::storyboard::{self, Storyboard};
use super::{
    CURRENT_THEME_FORMAT_VERSION, ElementPropertyType, MAX_INCLUDE_DEPTH, MAX_INCLUDES,
    MINIMUM_THEME_FORMAT_VERSION, PropertyTypeMap, PropertyValue, ThemeData, ThemeDialect,
    ThemeElement, ThemeException, ThemeView, atof, html_color, load_xml_file, ostream_float,
    push_substitution, split_names, theme_canonical_path, too_long,
};
use crate::core::math::{Vec2, Vec4};
use crate::core::resources::resource_manager;
use crate::core::utils::file_system_util as fs;
use crate::core::utils::pugixml::{self, XmlDocument, XmlNode};

/// The deepest nesting of child elements (and item templates) below a
/// view's element (not in Batocera): real themes nest a few levels.
pub const MAX_ELEMENT_DEPTH: usize = 32;

/// `auto` detection: an unknown property of `type_name` in ES is something
/// Batocera accepts (a property of its map or of a base type, a
/// storyboard, an item template, a shader, a child element).
pub(super) fn accepts_child(type_name: &str, child: &str) -> bool {
    if child.is_empty() {
        return false;
    }
    if let Some((_, map)) = element_map::find_element_type(type_name)
        && element_map::find_property(map, child).is_some()
    {
        return true;
    }
    child == "storyboard"
        || child == "shader"
        || element_map::find_template(type_name, child).is_some()
        || element_map::find_property_from_base_class(type_name, child).is_some()
        || element_map::find_element_type(child).is_some()
}

/// `auto` detection: a pair written as one number (Batocera uses it for
/// both coordinates; ES rejects it).
pub(super) fn is_single_number(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !t.contains(' ') && t.parse::<f64>().is_ok()
}

/// Batocera's `Utils::String::trim` (spaces, tabs, CR, LF).
fn b_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

fn bool_text(b: bool) -> String {
    if b { "true" } else { "false" }.to_owned()
}

/// Batocera's `resolveRelativePath`: `./` and `~/` are expanded (with a
/// canonical path for `./..` and `././`, remembered during a loading pass:
/// [`theme_canonical_path`]), `.` is the folder, anything else
/// is kept as is (so `{game:image}` stays a binding).
fn resolve_relative_path(path: &str, relative_to: &str) -> String {
    let b = path.as_bytes();
    if b.is_empty() {
        return String::new();
    }
    if path == "." {
        return fs::get_generic_path(relative_to);
    }
    if b[0] == b'.' && matches!(b.get(1), Some(b'/' | b'\\')) {
        if b.get(2) == Some(&b'.') && matches!(b.get(3), Some(b'.' | b'/' | b'\\')) {
            return theme_canonical_path(&format!("{relative_to}{}", &path[1..]));
        }
        return fs::get_generic_path(&format!("{relative_to}{}", &path[1..]));
    }
    if b[0] == b'~' && matches!(b.get(1), Some(b'/' | b'\\')) {
        return theme_canonical_path(&format!("{}{}", fs::get_home_path(), &path[1..]));
    }
    fs::get_generic_path(path)
}

/// `subset` attributes forced by an enclosing `<subset>` element
/// (Batocera rewrites the child includes' attributes).
struct SubsetOverride<'a> {
    subset: &'a str,
    applies_to: Option<&'a str>,
    sub_set_display_name: Option<String>,
}

/// The variables an `if` filter or an expression variable reads.
struct ThemeScope<'a>(&'a ThemeData);

impl Scope for ThemeScope<'_> {
    fn variable(&self, name: &str) -> Option<Value> {
        self.0.typed_variable(name)
    }

    /// A theme expression's `{name}` (themes write `if="{screen.ratio} ==
    /// '16/9'"`, `if="{system.collection}"`): Batocera's `MathExpr` reads
    /// `name`, `${name}` and `{name}` alike from the theme's variables
    /// (bindings to games and systems are a component's, not the theme
    /// parser's).
    fn binding(&self, key: &str) -> Option<Value> {
        self.0.typed_variable(key)
    }

    fn translate(&self, text: &str) -> String {
        self.0.bext().env.tr(text)
    }

    fn translate_plural(&self, singular: &str, plural: &str, n: u64) -> String {
        self.0.bext().env.tr_plural(singular, plural, n)
    }

    fn clock_mode_12(&self) -> bool {
        self.0.bext().env.clock_mode_12
    }
}

impl ThemeData {
    fn bext(&self) -> &ThemeExt {
        self.ext.as_deref().expect("batocera theme data")
    }

    fn bext_mut(&mut self) -> &mut ThemeExt {
        self.ext.as_deref_mut().expect("batocera theme data")
    }

    /// The folder of the file being parsed.
    fn current_folder(&self) -> String {
        self.paths
            .last()
            .map_or_else(String::new, |p| fs::get_parent(p))
    }

    // Variables -------------------------------------------------------------

    /// A built-in variable, resolved on demand (Batocera inserts all of
    /// them, every setting included, before parsing each system's theme).
    fn builtin_variable(&self, name: &str) -> Option<String> {
        let ext = self.ext.as_deref()?;
        let env = &ext.env;
        Some(match name {
            "lang" => env.short_language(),
            "global.language" => env.language_and_region(),
            "currentPath" => fs::get_parent(self.paths.last()?),
            "themePath" | "root" => fs::get_parent(self.paths.first()?),
            "region" => env.region_or_default().to_owned(),
            "screen.width" => env.screen_width.to_string(),
            "screen.height" => env.screen_height.to_string(),
            "screen.ratio" => {
                environment::aspect_ratio(env.screen_width, env.screen_height).to_owned()
            }
            "screen.vertical" => bool_text(env.screen_height > env.screen_width),
            "global.help" => bool_text(env.show_help_prompts),
            "global.clock" => bool_text(env.draw_clock),
            "global.architecture" => env.arch.clone(),
            _ => {
                let setting = name.strip_prefix("settings.")?;
                if setting.contains('.') {
                    return None;
                }
                return env.setting(setting);
            }
        })
    }

    /// A variable's text: the theme's (or the system map's), then the
    /// built-ins.
    fn variable_value(&self, name: &str) -> Option<Cow<'_, str>> {
        if let Some(v) = self.variables.get(name) {
            return Some(Cow::Borrowed(v));
        }
        self.builtin_variable(name).map(Cow::Owned)
    }

    /// A variable as an expression value (`mEvaluatorVariables`): numbers
    /// computed by expressions, `true` / `false` as 1 / 0, the screen size
    /// as numbers, other texts as strings.
    fn typed_variable(&self, name: &str) -> Option<Value> {
        if let Some(n) = self.ext.as_deref().and_then(|e| e.numbers.get(name)) {
            return Some(Value::Number(*n));
        }
        let v = self.variable_value(name)?;
        Some(match (name, v.as_ref()) {
            ("screen.width" | "screen.height", s) => Value::Number(pugixml::as_double(s)),
            (_, "true") => Value::Number(1.0),
            (_, "false") => Value::Number(0.0),
            (_, s) => Value::Str(s.to_owned()),
        })
    }

    /// Batocera's `resolvePlaceholders`: an undefined variable is replaced
    /// by nothing and, unlike ES, not defined.
    ///
    /// Batocera bug fixed (as in the retropie dialect): a substitution
    /// that would make the result longer than `MAX_VARIABLE_SIZE` is left
    /// out, so variables cannot double each other into gigabytes.
    fn resolve_b(&self, input: &str) -> String {
        let mut result = String::with_capacity(input.len());
        let mut pos = 0;
        loop {
            let Some(start) = input[pos..].find("${").map(|s| pos + s) else {
                result.push_str(&input[pos..]);
                return result;
            };
            result.push_str(&input[pos..start]);
            let Some(end) = input[start + 2..].find('}').map(|e| start + 2 + e) else {
                result.push_str(&input[start..]);
                return result;
            };
            let name = &input[start + 2..end];
            if let Some(v) = self.variable_value(name) {
                push_substitution(&mut result, name, &v);
            }
            pos = end + 1;
        }
    }

    /// `resolveSystemVariable`: `$country`, `$language` and `$system` (with
    /// Batocera's folder aliases when the path does not exist).
    fn resolve_system_variable(&self, folder: &str, path: &str) -> String {
        if !path.contains('$') {
            return path.to_owned();
        }
        let ext = self.bext();
        let mut result = path.replacen("$country", ext.env.region_or_default(), 1);
        result = result.replacen("$language", &ext.env.short_language(), 1);
        if let Some(start) = result.find("$system") {
            let before = result.clone();
            result.replace_range(start..start + 7, folder);
            if !fs::exists(&result) {
                let compatible = match folder {
                    "sg-1000" => "sg1000",
                    "msx" => "msx1",
                    "atarilynx" => "lynx",
                    "atarijaguar" => "jaguar",
                    "gameandwatch" => "gw",
                    "amiga" | "amiga500" => "amiga600",
                    "auto-favorites" => "favorites",
                    "thomson" => "to8",
                    "prboom" => "doom",
                    _ => folder,
                };
                if compatible != folder {
                    result = before;
                    result.replace_range(start..start + 7, compatible);
                }
            }
        }
        result
    }

    // Loading ---------------------------------------------------------------

    /// `loadFile` in the `batocera` dialect.
    pub(super) fn load_file_batocera(
        &mut self,
        sys_data_map: &BTreeMap<String, String>,
        path: &str,
        env: Arc<ThemeEnvironment>,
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
        self.dialect = ThemeDialect::Batocera;
        let folder = sys_data_map
            .get("system.theme")
            .cloned()
            .unwrap_or_default();
        self.ext = Some(Box::new(ThemeExt::new(env, folder)));

        for (k, v) in sys_data_map {
            self.variables.insert(k.clone(), v.clone());
        }

        // Batocera bug fixed: Batocera ignores XML errors (uses the part of
        // the document read so far); a malformed root fails as in ES
        let doc = match load_xml_file(path) {
            Ok(doc) => doc,
            Err(description) => {
                return Err(error.with("XML parsing error: \n    ").with(description));
            }
        };
        let Some(root) = doc.child("theme") else {
            return Err(error.with("Missing <theme> tag!"));
        };

        // parse version
        self.version = root
            .child("formatVersion")
            .map_or(-404.0, |n| n.text().as_float(-404.0));
        if self.version == -404.0 {
            return Err(error
                .with("<formatVersion> tag missing!\n   It's either out of date or you need to add <formatVersion>")
                .with(CURRENT_THEME_FORMAT_VERSION)
                .with("</formatVersion> inside your <theme> tag."));
        }
        if self.version < MINIMUM_THEME_FORMAT_VERSION as f32 {
            return Err(error
                .with("Theme uses format version ")
                .with(ostream_float(self.version))
                .with(". Minimum supported version is ")
                .with(MINIMUM_THEME_FORMAT_VERSION)
                .with("."));
        }

        // ES's <resolution> is kept in both dialects (Batocera has none)
        let resolution = root.child("resolution").map_or("", |n| n.text().get());
        if let Some(divider) = resolution.find(' ') {
            self.resolution.x = atof(&resolution[..divider]);
            self.resolution.y = atof(&resolution[divider..]);
        }

        self.parse_subsets_defaults(root);
        self.parse_variables_b(root);
        self.parse_theme_b(&doc, root);

        // Batocera's theme name rule: these themes' system carousels
        // default to the "fade & slide" transition
        let theme_name = self.bext().env.theme_set.to_ascii_lowercase();
        if (theme_name.contains("next-pixel") || theme_name.contains("alekfull"))
            && let Some((_, view)) = self.views.iter_mut().find(|(k, _)| *k == "system")
            && let Some((_, carousel)) = view
                .elements
                .iter_mut()
                .find(|(k, _)| k == "systemcarousel")
        {
            let current = carousel
                .get_property("defaultTransition")
                .map(|p| p.s.as_str());
            if current.is_none() || current == Some("instant") {
                carousel.set(
                    "defaultTransition",
                    PropertyValue::String("fade & slide".to_owned()),
                );
            }
        }

        Ok(())
    }

    /// `parseTheme`: the `<theme>` attributes, then the includes, views,
    /// custom views and features (format version 6 or less), or the
    /// templates and every child in document order (version 7 or more).
    fn parse_theme_b(&mut self, doc: &Arc<XmlDocument>, root: XmlNode<'_>) {
        if let Some(a) = root.attribute("defaultView") {
            self.bext_mut().default_view = a.value().to_owned();
        }
        if let Some(a) = root.attribute("defaultTransition") {
            self.bext_mut().default_transition = a.value().to_owned();
        }

        if self.version <= 6.0 {
            for node in root.children_named("include") {
                self.parse_include(node, None);
            }
            for node in root.children_named("view") {
                self.parse_view_element(node);
            }
            for node in root.children_named("customView") {
                self.parse_custom_view(node);
            }
            for node in root.children_named("feature") {
                self.parse_feature(node);
            }
        } else {
            self.parse_subsets_defaults(root);
            self.parse_templates(doc, root);

            for node in root.children() {
                if !self.parse_filter_attributes(node) {
                    continue;
                }
                match node.name() {
                    "include" => self.parse_include(node, None),
                    "view" => self.parse_view_element(node),
                    "customView" => self.parse_custom_view(node),
                    "subset" => self.parse_subset_element(node),
                    "feature" => self.parse_feature(node),
                    _ => {}
                }
            }
        }
    }

    /// `parseVariables`: every `<variables>` block, filtered.
    fn parse_variables_b(&mut self, root: XmlNode<'_>) {
        for variables in root.children_named("variables") {
            if !self.parse_filter_attributes(variables) {
                continue;
            }
            for it in variables.children() {
                self.parse_variable(it);
            }
        }
    }

    /// `parseVariable`: the last definition wins; a value containing `${`,
    /// `=`, `<` or `>` is evaluated as an expression (a number is stored
    /// as `%f`), falling back to `${}` substitution when it does not
    /// evaluate.
    fn parse_variable(&mut self, node: XmlNode<'_>) {
        let mut key = node.name();
        if key.is_empty() {
            return;
        }
        if !self.parse_filter_attributes(node) {
            return;
        }

        let mut val = node.text().get().to_owned();
        if key == "variable"
            && let (Some(name), Some(value)) = (node.attribute("name"), node.attribute("value"))
        {
            key = name.value();
            val = self.resolve_b(value.value());
        }

        let (text, number) = if val == "true" || val == "false" {
            (val, None)
        } else if val.contains("${") || val.contains('=') || val.contains('>') || val.contains('<')
        {
            match expr::evaluate(&val, &ThemeScope(self)) {
                Ok(Value::Str(s)) => (s, None),
                Ok(v) => {
                    let n = v.to_number();
                    (expr::std_to_string(n), v.is_number().then_some(n))
                }
                Err(_) => (self.resolve_b(&val), None),
            }
        } else {
            (self.resolve_b(&val), None)
        };

        // Batocera bug fixed: see resolve_b (`${a}+${a}` expressions too)
        if too_long(key, &text) {
            return;
        }
        let key = key.to_owned();
        let ext = self.bext_mut();
        match number {
            Some(n) => {
                ext.numbers.insert(key.clone(), n);
            }
            None => {
                ext.numbers.remove(&key);
            }
        }
        self.variables.insert(key, text);
    }

    // Filters -----------------------------------------------------------------

    /// `parseFilterAttributes`: whether `node` is kept (`region`, `lang`,
    /// `if`, `tinyScreen`, `verticalScreen`, `ifHelpPrompts`, `ifCheevos`,
    /// `ifArch`, `ifNotArch`, `ifSubset`, in that order).
    fn parse_filter_attributes(&mut self, node: XmlNode<'_>) -> bool {
        if node.first_attribute().is_none() {
            return true;
        }

        if !self.parse_region(node) || !self.parse_language(node) {
            return false;
        }

        if let Some(a) = node.attribute("if") {
            let condition = a.value();
            if !condition.is_empty() {
                match expr::evaluate(condition, &ThemeScope(self)) {
                    Ok(v) => {
                        if v.to_number() as f32 == 0.0 {
                            return false;
                        }
                    }
                    Err(e) => {
                        log::error!("if \"{condition}\" expression is invalid : {e}");
                        return false;
                    }
                }
            }
        }

        let env = self.bext().env.clone();
        let flag = |attr: &str, actual: bool| -> bool {
            match node.attribute(attr).map(|a| a.value()) {
                Some("true") => actual,
                Some("false") => !actual,
                _ => true,
            }
        };
        if !flag("tinyScreen", env.small_screen)
            || !flag("verticalScreen", env.screen_height > env.screen_width)
            || !flag("ifHelpPrompts", env.show_help_prompts)
        {
            return false;
        }
        let cheevos = self
            .variable_value("system.cheevos")
            .is_some_and(|v| v == "true");
        if !flag("ifCheevos", cheevos) {
            return false;
        }

        if !env.arch.is_empty() {
            let arch_list = |attr: &str| -> Option<Vec<String>> {
                let value = node.attribute(attr)?.value().to_ascii_lowercase();
                Some(
                    b_trim(&value)
                        .split([',', '|'])
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect(),
                )
            };
            if let Some(values) = arch_list("ifArch")
                && !values.iter().any(|v| *v == env.arch)
            {
                return false;
            }
            if let Some(values) = arch_list("ifNotArch")
                && values.iter().any(|v| *v == env.arch)
            {
                return false;
            }
        }

        if let Some(a) = node.attribute("ifSubset") {
            for subset in a.value().split(',').filter(|s| !s.is_empty()) {
                let splits: Vec<&str> = b_trim(subset)
                    .split(':')
                    .filter(|s| !s.is_empty())
                    .collect();
                let [find, value] = splits.as_slice() else {
                    continue;
                };
                let find = b_trim(find);
                let value = b_trim(value);
                let selected = self.selected_subset(find);
                if selected.is_empty() {
                    // an unknown selection passes the whole attribute
                    return true;
                }
                if !value
                    .split('|')
                    .filter(|s| !s.is_empty())
                    .any(|v| v == selected)
                {
                    return false;
                }
            }
        }

        true
    }

    /// The selection `ifSubset` compares with: the per-system setting, the
    /// global one, else the subset's default.
    fn selected_subset(&self, subset: &str) -> String {
        let ext = self.bext();
        let mut selected = ext.setting(&format!("subset.{}.{subset}", ext.system_theme_folder));
        if selected.is_empty() {
            selected = match subset {
                "systemview" => ext.setting("ThemeSystemView"),
                "gamelistview" => ext.setting("ThemeGamelistView"),
                "iconset" => ext.setting("ThemeIconSet"),
                "colorset" => ext.setting("ThemeColorSet"),
                _ => ext.setting(&format!("subset.{subset}")),
            };
        }
        if selected.is_empty()
            && let Some((_, v)) = ext.subset_defaults.iter().find(|(k, _)| k == subset)
        {
            selected = v.clone();
        }
        selected
    }

    /// `parseRegion`: also registers the `region` subset entry (Batocera
    /// quirk kept: it feeds the region menu).
    fn parse_region(&mut self, node: XmlNode<'_>) -> bool {
        let Some(a) = node.attribute("region") else {
            return true;
        };
        let name_attr = a.value().to_ascii_lowercase();
        if name_attr.is_empty() || name_attr == "default" {
            return true;
        }

        let ext = self.bext_mut();
        if !ext
            .subsets
            .iter()
            .any(|s| s.subset == "region" && s.name == name_attr)
        {
            ext.subsets.push(Subset {
                subset: "region".to_owned(),
                name: name_attr.clone(),
                display_name: name_attr.clone(),
                applies_to: Vec::new(),
                sub_set_display_name: "region".to_owned(),
            });
        }

        let region = ext.env.region_or_default();
        split_names(&name_attr).any(|r| r == region)
    }

    /// `parseLanguage`.
    ///
    /// Batocera bug fixed: the full language (`fr_fr`) never matched
    /// because Batocera compares the lower-cased attribute with the setting
    /// as written (`fr_FR`); both are lower-cased here.
    fn parse_language(&self, node: XmlNode<'_>) -> bool {
        let Some(a) = node.attribute("lang") else {
            return true;
        };
        let name_attr = a.value().to_ascii_lowercase();
        if name_attr.is_empty() || name_attr == "default" {
            return true;
        }
        let env = &self.bext().env;
        let short = env.short_language();
        let full = env.language_and_region().to_ascii_lowercase();
        split_names(&name_attr).any(|l| l == short || l == full)
    }

    // Subsets ---------------------------------------------------------------

    /// `parseSubsetsDefaults`: the default of each `<subset>` for
    /// `ifSubset`, the name of its first include passing its filters
    /// (`undefined` when the subset itself is filtered out).
    fn parse_subsets_defaults(&mut self, root: XmlNode<'_>) {
        for node in root.children_named("subset") {
            let name = node.attribute("name").map_or("", |a| a.value());
            if name.is_empty() {
                continue;
            }
            if !self.parse_filter_attributes(node) {
                let ext = self.bext_mut();
                if !ext.subset_defaults.iter().any(|(k, _)| k == name) {
                    ext.subset_defaults
                        .push((name.to_owned(), "undefined".to_owned()));
                }
                continue;
            }
            for child in node.children_named("include") {
                if !self.parse_filter_attributes(child) {
                    continue;
                }
                let default = child.attribute("name").map_or("", |a| a.value());
                if !default.is_empty() {
                    let ext = self.bext_mut();
                    match ext.subset_defaults.iter_mut().find(|(k, _)| k == name) {
                        Some(entry) => entry.1 = default.to_owned(),
                        None => ext
                            .subset_defaults
                            .push((name.to_owned(), default.to_owned())),
                    }
                    break;
                }
            }
        }
    }

    /// `parseSubsetElement`: a `<subset>`'s includes, each an entry of the
    /// subset.
    fn parse_subset_element(&mut self, root: XmlNode<'_>) {
        if !self.parse_filter_attributes(root) {
            return;
        }
        let name = root.attribute("name").map_or("", |a| a.value());
        let display_name = self.resolve_b(root.attribute("displayName").map_or("", |a| a.value()));
        let applies_to = root.attribute("appliesTo").map_or("", |a| a.value());

        for node in root.children_named("include") {
            let overrides = SubsetOverride {
                subset: name,
                applies_to: (!applies_to.is_empty()).then_some(applies_to),
                sub_set_display_name: (!display_name.is_empty()).then(|| display_name.clone()),
            };
            self.parse_include(node, Some(&overrides));
        }
    }

    /// `isFirstSubset`: `name` is the first registered entry of `subset`.
    fn is_first_subset(&self, subset: &str, name: &str) -> bool {
        self.bext()
            .subsets
            .iter()
            .find(|s| s.subset == subset)
            .is_some_and(|s| s.name == name)
    }

    /// `parseSubset`: registers the include's subset entry and tells
    /// whether it is the selected one (an include without `subset` is
    /// always kept). The selection is exported as variable `subset.<name>`.
    fn parse_subset(&mut self, node: XmlNode<'_>, overrides: Option<&SubsetOverride<'_>>) -> bool {
        let subset_raw = match overrides {
            Some(o) => o.subset,
            None => match node.attribute("subset") {
                Some(a) => a.value(),
                None => return true,
            },
        };
        let attr = |name: &str| node.attribute(name).map_or("", |a| a.value());

        let subset = self.resolve_b(subset_raw);
        let name = self.resolve_b(attr("name"));

        if !subset.is_empty() {
            let mut display_name = self.resolve_b(attr("displayName"));
            if display_name.is_empty() {
                display_name = name.clone();
            }
            let mut sub_set_display_name =
                match overrides.and_then(|o| o.sub_set_display_name.clone()) {
                    Some(s) => s,
                    None => self.resolve_b(attr("subSetDisplayName")),
                };
            if sub_set_display_name.is_empty()
                && let Some(v) = self.variables.get(&format!("subset.{subset}"))
            {
                sub_set_display_name = v.clone();
            }
            let applies_to_raw = overrides
                .and_then(|o| o.applies_to)
                .unwrap_or_else(|| attr("appliesTo"));
            let applies_to: Vec<String> = self
                .resolve_b(applies_to_raw)
                .split([',', ' '])
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();

            let ext = self.bext_mut();
            if !ext
                .subsets
                .iter()
                .any(|s| s.subset == subset && s.name == name)
            {
                ext.subsets.push(Subset {
                    subset: subset.clone(),
                    name: name.clone(),
                    display_name,
                    applies_to,
                    sub_set_display_name,
                });
            }
        }

        let ext = self.bext();
        let folder = &ext.system_theme_folder;
        let global = match subset.as_str() {
            "colorset" => Some("ThemeColorSet"),
            "iconset" => Some("ThemeIconSet"),
            "menu" => Some("ThemeMenu"),
            "systemview" => Some("ThemeSystemView"),
            "gamelistview" => Some("ThemeGamelistView"),
            _ => None,
        };
        let per_system = !matches!(subset.as_str(), "menu" | "systemview");

        let selected = 'selected: {
            if per_system {
                let per_system_name = ext.setting(&format!("subset.{folder}.{subset}"));
                if !per_system_name.is_empty() {
                    break 'selected name == per_system_name;
                }
            }
            let set_id = match global {
                Some(setting) => ext.setting(setting),
                None => ext.setting(&format!("subset.{subset}")),
            };
            name == set_id || (set_id.is_empty() && self.is_first_subset(&subset, &name))
        };

        if selected {
            self.variables.insert(format!("subset.{subset}"), name);
        }
        selected
    }

    /// The registered subset entries, in encounter order.
    pub fn subsets(&self) -> &[Subset] {
        self.ext.as_deref().map_or(&[], |e| &e.subsets)
    }

    /// `hasSubsets`.
    pub fn has_subsets(&self) -> bool {
        !self.subsets().is_empty()
    }

    /// `getSubSet`: the entries of one subset.
    pub fn get_sub_set(subsets: &[Subset], subset: &str) -> Vec<Subset> {
        subsets
            .iter()
            .filter(|s| s.subset == subset)
            .cloned()
            .collect()
    }

    /// `getSubSetNames`: the subset names, in encounter order; with a view,
    /// only the subsets whose `appliesTo` lists it.
    pub fn get_sub_set_names(&self, of_view: &str) -> Vec<&str> {
        let mut ret: Vec<&str> = Vec::new();
        for s in self.subsets() {
            if ret.contains(&s.subset.as_str()) {
                continue;
            }
            if of_view.is_empty() || s.applies_to.iter().any(|v| v == of_view) {
                ret.push(&s.subset);
            }
        }
        ret
    }

    /// `getDefaultSubSetValue`: the first entry of a subset.
    pub fn get_default_sub_set_value(&self, subset: &str) -> &str {
        self.subsets()
            .iter()
            .find(|s| s.subset == subset)
            .map_or("", |s| &s.name)
    }

    // Includes ---------------------------------------------------------------

    /// `parseInclude`: filters, subset selection, then the file; a missing
    /// file is skipped with a warning (debug level when the path uses a
    /// variable: such includes are optional by design). A `$system` path
    /// falls back to the `default` folder.
    fn parse_include(&mut self, node: XmlNode<'_>, overrides: Option<&SubsetOverride<'_>>) {
        if !self.parse_filter_attributes(node) {
            return;
        }
        if !self.parse_subset(node, overrides) {
            return;
        }

        let text = node.text().get();
        let rel_path = self.resolve_b(text);
        if rel_path.is_empty() {
            return;
        }

        let folder = self.bext().system_theme_folder.clone();
        let current = self.current_folder();
        let mut path =
            resolve_relative_path(&self.resolve_system_variable(&folder, &rel_path), &current);

        if !resource_manager::file_exists(&path) {
            let mut found = false;
            if rel_path.contains('$') && !rel_path.contains("${") {
                path = resolve_relative_path(
                    &self.resolve_system_variable("default", &rel_path),
                    &current,
                );
                if resource_manager::file_exists(&path) {
                    found = true;
                    if self.paths.len() == 1 {
                        self.bext_mut().system_theme_folder = "default".to_owned();
                    }
                }
            }
            if !found {
                if text.contains("${") {
                    log::debug!("Included file \"{rel_path}\" not found! (resolved to \"{path}\")");
                } else {
                    log::warn!("Included file \"{rel_path}\" not found! (resolved to \"{path}\")");
                }
                return;
            }
        }

        self.append_file(&path, false);
    }

    /// `appendFile`: parses a theme file into this theme (an include, or a
    /// per-game theme file whose extras are marked [`ExtraMode::PerGame`]).
    /// A file that cannot be parsed is skipped with a warning.
    pub fn append_file(&mut self, path: &str, per_game_override: bool) -> bool {
        if self.ext.is_none() {
            return false;
        }
        // ES bug fixed (as in the retropie dialect): a cycle of includes
        // would recurse until the stack overflows
        if self.paths.len() > MAX_INCLUDE_DEPTH {
            log::warn!("Too many nested includes (does the theme include itself?) at \"{path}\"");
            return false;
        }
        // Batocera bug fixed (as in the retropie dialect): 30 files each
        // including the next one twice made 2^30 visits
        self.includes += 1;
        if self.includes > MAX_INCLUDES {
            log::warn!("Too many includes at \"{path}\"");
            return false;
        }

        let doc = match load_xml_file(path) {
            Ok(doc) => doc,
            Err(description) => {
                // Batocera bug fixed: Batocera parses what it can of a
                // malformed include; it is skipped here
                log::warn!("Error parsing file: \"{path}\": {description}");
                return false;
            }
        };
        let Some(theme) = doc.child("theme") else {
            log::warn!("Missing <theme> tag!    from included file \"{path}\":\n    ");
            return false;
        };

        self.paths.push(path.to_owned());
        let previous = std::mem::replace(&mut self.bext_mut().per_game_override, per_game_override);
        self.parse_variables_b(theme);
        self.parse_theme_b(&doc, theme);
        self.bext_mut().per_game_override = previous;
        self.paths.pop();
        true
    }

    /// `parseFeature`.
    fn parse_feature(&mut self, node: XmlNode<'_>) {
        let Some(supported) = node.attribute("supported").map(|a| a.value()) else {
            log::warn!("Feature missing \"supported\" attribute!");
            return;
        };
        if !self.parse_filter_attributes(node) {
            return;
        }
        if supported == "manufacturer"
            && self
                .variable_value("system.manufacturer")
                .is_none_or(|v| v.is_empty())
        {
            return;
        }
        if element_map::SUPPORTED_FEATURES.contains(&supported) {
            for view in node.children_named("view") {
                self.parse_view_element(view);
            }
        }
    }

    // Views -----------------------------------------------------------------

    fn view_index(&self, key: &str) -> Option<usize> {
        self.views.iter().position(|(k, _)| *k == key)
    }

    /// `mViews.insert(key, ThemeView())`: the index of the (existing or
    /// new) view.
    fn view_index_or_insert(&mut self, key: &str) -> usize {
        if let Some(index) = self.view_index(key) {
            return index;
        }
        let name = match element_map::SUPPORTED_VIEWS.iter().find(|v| **v == key) {
            Some(v) => Cow::Borrowed(*v),
            None => Cow::Owned(key.to_owned()),
        };
        self.views.push((name, ThemeView::default()));
        self.views.len() - 1
    }

    fn parse_view_at(&mut self, node: XmlNode<'_>, index: usize) {
        let mut view = std::mem::take(&mut self.views[index].1);
        self.parse_view_b(node, &mut view);
        self.views[index].1 = view;
    }

    /// `parseViewElement`: a `<view>` applies to each named supported view,
    /// and to the custom views based on it.
    fn parse_view_element(&mut self, node: XmlNode<'_>) {
        let Some(name_attr) = node.attribute("name").map(|a| a.value()) else {
            log::warn!("View missing \"name\" attribute!");
            return;
        };
        for view_key in split_names(name_attr) {
            if !element_map::SUPPORTED_VIEWS.contains(&view_key) {
                continue;
            }
            let index = self.view_index_or_insert(view_key);
            self.parse_view_at(node, index);

            let custom: Vec<usize> = self
                .views
                .iter()
                .enumerate()
                .filter(|(_, (_, v))| {
                    v.info
                        .as_ref()
                        .is_some_and(|i| i.is_custom && i.base_type == view_key)
                })
                .map(|(i, _)| i)
                .collect();
            for i in custom {
                self.parse_view_at(node, i);
            }
        }
    }

    /// `parseCustomView`: `<customView name="x" inherits="y"
    /// displayName="...">`, or, with several names and no `inherits`, a
    /// patch of existing views.
    fn parse_custom_view(&mut self, node: XmlNode<'_>) {
        let Some(view_key) = node.attribute("name").map(|a| a.value()) else {
            return;
        };
        if !self.parse_filter_attributes(node) {
            return;
        }
        let inherits = node.attribute("inherits").map_or("", |a| a.value());
        let display_name = node
            .attribute("displayName")
            .map(|a| self.resolve_b(a.value()));

        if view_key.contains(',') && inherits.is_empty() {
            for name in view_key.split(',').filter(|s| !s.is_empty()) {
                let name = b_trim(name);
                if let Some(index) = self.view_index(name) {
                    if let Some(display_name) = &display_name {
                        self.views[index]
                            .1
                            .info
                            .get_or_insert_with(Default::default)
                            .display_name = display_name.clone();
                    }
                    self.parse_view_at(node, index);
                }
            }
            return;
        }

        let index = self.view_index_or_insert(view_key);
        let info = self.views[index]
            .1
            .info
            .get_or_insert_with(Default::default);
        match display_name {
            Some(display_name) => info.display_name = display_name,
            None if info.display_name.is_empty() => info.display_name = view_key.to_owned(),
            None => {}
        }
        info.is_custom = true;

        if !inherits.is_empty() {
            self.parse_custom_view_base_class(index, inherits);
        }
        self.parse_view_at(node, index);
    }

    /// `parseCustomViewBaseClass`: copies the elements of `base_class` (and
    /// of its own ancestors first) into the custom view, which ends up
    /// based on the root ancestor. Cycles are ignored.
    fn parse_custom_view_base_class(&mut self, index: usize, base_class: &str) {
        let Some(base_index) = self.view_index(base_class) else {
            return;
        };

        {
            let info = self.views[index]
                .1
                .info
                .get_or_insert_with(Default::default);
            if info.base_types.iter().any(|t| t == base_class) {
                return;
            }
            info.base_type = base_class.to_owned();
            info.base_types.push(base_class.to_owned());
        }

        let base_base = self.views[base_index]
            .1
            .info
            .as_ref()
            .map(|i| i.base_type.clone())
            .unwrap_or_default();
        if !base_base.is_empty() {
            self.parse_custom_view_base_class(index, &base_base);
        }

        let elements = self.views[base_index].1.elements.clone();
        let view = &mut self.views[index].1;
        for (key, element) in elements {
            match view.elements.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 = element,
                None => view.elements.push((key, element)),
            }
        }
    }

    /// `parseView`: the view's filters and transition attributes, then
    /// each element (unknown types and elements without name are skipped
    /// with a warning).
    fn parse_view_b(&mut self, root: XmlNode<'_>, view: &mut ThemeView) {
        if !self.parse_filter_attributes(root) {
            return;
        }

        for (attr, slot) in [
            ("extraTransition", 0),
            ("extraTransitionSpeed", 1),
            ("extraTransitionDirection", 2),
        ] {
            if let Some(a) = root.attribute(attr) {
                let info = view.info.get_or_insert_with(Default::default);
                match slot {
                    0 => info.extra_transition = a.value().to_owned(),
                    1 => info.extra_transition_speed = atof(a.value()),
                    _ => info.extra_transition_direction = a.value().to_owned(),
                }
            }
        }

        for node in root.children() {
            if node.name() == "import" {
                if let Some(imported) = self.import_template(node)
                    && let Some(element) = imported.first_child()
                {
                    self.parse_view_child(element, view);
                }
                continue;
            }
            self.parse_view_child(node, view);
        }
    }

    /// One element of a view.
    fn parse_view_child(&mut self, node: XmlNode<'_>, view: &mut ThemeView) {
        let Some(name_attr) = node.attribute("name").map(|a| a.value()) else {
            log::warn!(
                "Element of type \"{}\" missing \"name\" attribute!",
                node.name()
            );
            return;
        };
        let Some((elem_type, type_map)) = element_map::find_element_type(node.name()) else {
            log::warn!("Unknown element of type \"{}\"!", node.name());
            return;
        };
        if !self.parse_filter_attributes(node) {
            return;
        }
        for elem_key in split_names(name_attr) {
            let index = view.insert(elem_key);
            let mut element = std::mem::take(&mut view.elements[index].1);
            self.parse_element_b(node, elem_type, type_map, &mut element, view);
            view.elements[index].1 = element;
        }
    }

    // Elements --------------------------------------------------------------

    /// `parseElement` in the `batocera` dialect.
    fn parse_element_b(
        &mut self,
        root: XmlNode<'_>,
        root_name: &'static str,
        type_map: PropertyTypeMap,
        element: &mut ThemeElement,
        view: &ThemeView,
    ) {
        // a <control> keeps the type of the element it overrides
        if element.r#type.is_empty() || root_name != "control" {
            element.r#type = root_name;
        }

        if let Some(a) = root.attribute("extra") {
            let extra = a.value().to_ascii_lowercase();
            let mut mode = element.extra_mode();
            if extra == "true" {
                mode = ExtraMode::Normal;
            } else if extra == "static" {
                mode = ExtraMode::Static;
            }
            if mode != ExtraMode::None && self.bext().per_game_override {
                mode = ExtraMode::PerGame;
            }
            element.set_extra_mode(mode);
        } else if element.extra_mode() == ExtraMode::None
            && AUTO_EXTRA_TYPES.contains(&element.r#type)
        {
            element.set_extra_mode(ExtraMode::Normal);
        }

        // Import properties from another element of the view
        if let Some(a) = root.attribute("importProperties") {
            let imports = a.value().to_ascii_lowercase();
            if let Some(source) = view.find(&imports) {
                for (name, prop) in source.properties() {
                    if let Some((name, _)) = element_map::find_property(type_map, name) {
                        element.set_property(name, prop.clone());
                    }
                }
                if !source.storyboards().is_empty() {
                    let storyboards = source.storyboards().to_vec();
                    let ext = element.ext_mut();
                    for sb in storyboards {
                        ext.storyboards.retain(|s| s.event != sb.event);
                        super::model::push_exact(&mut ext.storyboards, sb);
                    }
                }
            }
        }

        // Properties written as attributes
        for attribute in root.attributes() {
            let name = attribute.name();
            if matches!(
                name,
                "extra"
                    | "name"
                    | "ifSubset"
                    | "lang"
                    | "region"
                    | "verticalScreen"
                    | "tinyScreen"
                    | "ifHelpPrompts"
                    | "ifCheevos"
                    | "if"
            ) {
                continue;
            }
            let found = element_map::find_property(type_map, name)
                .or_else(|| element_map::find_property_from_base_class(root.name(), name));
            if let Some((name, ty)) = found {
                self.process_element(root, element, PropName::Static(name), attribute.value(), ty);
            }
        }

        for node in root.children() {
            if node.name() == "import" {
                if let Some(imported) = self.import_template(node)
                    && let Some(child) = imported.first_child()
                {
                    self.parse_element_child(root, child, root_name, type_map, element, view);
                }
                continue;
            }
            self.parse_element_child(root, node, root_name, type_map, element, view);
        }
    }

    /// One child of the element `root`: a property, a storyboard, a
    /// template of items or a child element.
    fn parse_element_child(
        &mut self,
        root: XmlNode<'_>,
        node: XmlNode<'_>,
        root_name: &'static str,
        type_map: PropertyTypeMap,
        element: &mut ThemeElement,
        view: &ThemeView,
    ) {
        if !self.parse_filter_attributes(node) {
            return;
        }
        let name = node.name();

        let mut found = element_map::find_property(type_map, name);
        if found.is_none()
            && root_name == "control"
            && element.r#type != "control"
            && let Some((_, map)) = element_map::find_element_type(element.r#type)
        {
            found = element_map::find_property(map, name);
        }

        // <text><text>...</text></text>: a property without element
        // children, a child text element with them
        if element.r#type == "text"
            && name == "text"
            && found.is_some()
            && node.first_child().is_some_and(|c| !c.name().is_empty())
        {
            found = None;
        }

        if let Some((name, ty)) = found {
            self.process_element(root, element, PropName::Static(name), node.text().get(), ty);
            return;
        }

        if name == "storyboard" {
            self.parse_storyboard(node, type_map, element);
            return;
        }

        if element.r#type == "menuIcons" {
            // menu icons are free-form paths
            self.process_element(
                root,
                element,
                PropName::Dyn(name),
                node.text().get(),
                ElementPropertyType::Path,
            );
            return;
        }

        if element_map::SHADER_TYPES.contains(&element.r#type) {
            // shader uniforms are free-form strings, except the path
            let (prop, ty) = if name == "path" {
                (PropName::Static("path"), ElementPropertyType::Path)
            } else {
                (PropName::Dyn(name), ElementPropertyType::String)
            };
            self.process_element(root, element, prop, node.text().get(), ty);
            return;
        }

        if let Some(template) = element_map::find_template(root_name, name) {
            if self.too_deep(node) {
                return;
            }
            let mut item = ThemeElement::default();
            item.set_extra_mode(ExtraMode::Template);
            if let Some((_, control)) = element_map::find_element_type("control") {
                self.parse_child_element(node, template, control, &mut item, view);
            }
            super::model::push_exact(&mut element.ext_mut().children, (template.to_owned(), item));
            return;
        }

        if name == "shader"
            || ((name == "menuShader" || name == "fadeShader") && root_name == "menuBackground")
        {
            let shader_type = element_map::static_type_name(name).unwrap_or("shader");
            let text = node.text().get();
            if text.is_empty() && self.too_deep(node) {
                return;
            }
            let mut item = ThemeElement::default();
            item.set_extra_mode(ExtraMode::Normal);
            if text.is_empty() {
                self.parse_child_element(node, shader_type, &[], &mut item, view);
            } else {
                item.r#type = shader_type;
                self.process_element(
                    root,
                    &mut item,
                    PropName::Static("path"),
                    text,
                    ElementPropertyType::Path,
                );
            }
            super::model::push_exact(&mut element.ext_mut().children, (name.to_owned(), item));
            return;
        }

        if let Some((name, ty)) = element_map::find_property_from_base_class(root.name(), name) {
            self.process_element(root, element, PropName::Static(name), node.text().get(), ty);
            return;
        }

        // a child element
        let Some((child_type, child_map)) = element_map::find_element_type(name) else {
            log::warn!("Unknown property : {}.{name}", root.name());
            return;
        };
        if !self.parse_filter_attributes(node) {
            return;
        }
        log::debug!(
            "Processing child element \"{name}\" found in element {}",
            root.name()
        );
        if self.too_deep(node) {
            return;
        }
        let key = node
            .attribute("name")
            .map_or(name, |a| a.value())
            .to_owned();
        let mut item = ThemeElement::default();
        item.set_extra_mode(ExtraMode::Normal);
        self.parse_child_element(node, child_type, child_map, &mut item, view);
        super::model::push_exact(&mut element.ext_mut().children, (key, item));
    }

    /// Whether the child element `node` is nested deeper than
    /// [`MAX_ELEMENT_DEPTH`] levels below its view's element (logged: it
    /// is skipped).
    ///
    /// Batocera bug fixed: Batocera recurses into nested elements without
    /// limit, so a theme of deeply nested `<image>`s overflowed the stack.
    fn too_deep(&self, node: XmlNode<'_>) -> bool {
        if self.bext().element_depth < MAX_ELEMENT_DEPTH {
            return false;
        }
        log::warn!(
            "Element \"{}\" nested deeper than {MAX_ELEMENT_DEPTH} levels: skipped",
            node.name()
        );
        true
    }

    /// `parseElement` of a child element (see [`too_deep`](Self::too_deep)).
    fn parse_child_element(
        &mut self,
        node: XmlNode<'_>,
        root_name: &'static str,
        type_map: PropertyTypeMap,
        element: &mut ThemeElement,
        view: &ThemeView,
    ) {
        self.bext_mut().element_depth += 1;
        self.parse_element_b(node, root_name, type_map, element, view);
        self.bext_mut().element_depth -= 1;
    }

    /// A `<storyboard>`: replaces the element's storyboard of the same
    /// event; an empty one deletes it.
    fn parse_storyboard(
        &self,
        node: XmlNode<'_>,
        type_map: PropertyTypeMap,
        element: &mut ThemeElement,
    ) {
        let event = self.resolve_b(node.attribute("event").map_or("", |a| a.value()));
        if node.first_child().is_none() {
            if let Some(ext) = element.ext.as_deref_mut() {
                ext.storyboards.retain(|s| s.event != event);
            }
            return;
        }
        let folder = self.current_folder();
        match Storyboard::from_xml(node, type_map, &folder, &|s: &str| self.resolve_b(s)) {
            Some(sb) => {
                let ext = element.ext_mut();
                ext.storyboards.retain(|s| s.event != sb.event);
                super::model::push_exact(&mut ext.storyboards, std::sync::Arc::new(sb));
            }
            None => {
                if let Some(ext) = element.ext.as_deref_mut() {
                    ext.storyboards.retain(|s| s.event != event);
                }
                log::warn!("Storyboard \"storyboard\" has no <animation> items !");
            }
        }
    }

    /// `processElement`: one property value, with Batocera's value rules
    /// (bindings, lenient pairs and rects, HTML colors, path fallbacks).
    fn process_element(
        &self,
        elem_node: XmlNode<'_>,
        element: &mut ThemeElement,
        name: PropName<'_>,
        value: &str,
        ty: ElementPropertyType,
    ) {
        use ElementPropertyType as T;

        let mut str = self.resolve_b(value);
        if str.contains('$') {
            str = self.resolve_system_variable(&self.bext().system_theme_folder, &str);
        }
        let bound = binding::is_binding(&str);
        let prop = name.as_str();

        match ty {
            T::String => {
                if bound {
                    element.set_binding(name, Binding::new(&str, false));
                } else {
                    element.remove_binding(prop);
                    element.set_any(name, PropertyValue::String(str));
                }
            }
            T::Float | T::ResolutionFloat => {
                if bound {
                    element.set_binding(name, Binding::new(&str, false));
                } else {
                    element.remove_binding(prop);
                    let mut v = atof(&str);
                    if ty == T::ResolutionFloat {
                        v /= self.resolution.y;
                    }
                    element.set_any(name, PropertyValue::Float(v));
                }
            }
            T::NormalizedRect => {
                element.set_any(
                    name,
                    PropertyValue::Rect(storyboard::parse_rect_lenient(&str)),
                );
            }
            T::ResolutionRect => {
                let r = self.resolution;
                let v = storyboard::parse_rect_lenient(&str) / Vec4::new(r.x, r.y, r.x, r.y);
                element.set_any(name, PropertyValue::Rect(v));
            }
            T::NormalizedPair => {
                element.set_any(
                    name,
                    PropertyValue::Pair(storyboard::parse_pair_lenient(&str)),
                );
            }
            T::ResolutionPair => {
                let v = storyboard::parse_pair_lenient(&str) / self.resolution;
                element.set_any(name, PropertyValue::Pair(v));
            }
            T::Color => {
                if bound {
                    element.set_binding(name, Binding::new(&str, true));
                } else {
                    element.remove_binding(prop);
                    element.set_any(name, PropertyValue::UInt(html_color::parse(&str)));
                }
            }
            T::Boolean => {
                if bound {
                    element.set_binding(name, Binding::new(&str, false));
                    element.set_any(name, PropertyValue::Bool(true));
                } else {
                    element.remove_binding(prop);
                    element.set_any(name, PropertyValue::Bool(expr::to_boolean(&str)));
                    if prop == "centerSelection" && element.r#type == "imagegrid" {
                        // Batocera's string values (`partial`)
                        element.set_any(name, PropertyValue::String(str));
                    }
                }
            }
            T::Path => self.process_path(elem_node, element, name, &str, value),
        }
    }

    /// A PATH property: `none` removes it, a binding is kept as is, an
    /// existing file is stored; a missing one is retried relative to the
    /// root theme file, else **not stored** (an earlier value stays, so
    /// several `<path>` form a fallback chain).
    fn process_path(
        &self,
        elem_node: XmlNode<'_>,
        element: &mut ThemeElement,
        name: PropName<'_>,
        str: &str,
        value: &str,
    ) {
        if str.is_empty() {
            return;
        }
        let prop = name.as_str();
        let path = resolve_relative_path(str, &self.current_folder());

        if path.starts_with("{random") {
            let parent = elem_node.parent();
            let in_system_view = parent.is_some_and(|p| {
                p.name() == "view" && p.attribute("name").is_some_and(|a| a.value() == "system")
            });
            if !element.extra {
                log::warn!("random is only supported in extras");
            } else if element.r#type != "image" && element.r#type != "video" {
                log::warn!("random is only supported in video or image elements");
            } else if !in_system_view {
                log::warn!("random is only supported in systemview");
            } else if element.r#type == "video" && path != "{random}" {
                log::warn!("video element only supports {{random}} element");
            } else if element.r#type == "image"
                && !matches!(
                    path.as_str(),
                    "{random}"
                        | "{random:thumbnail}"
                        | "{random:marquee}"
                        | "{random:image}"
                        | "{random:fanart}"
                        | "{random:titleshot}"
                )
            {
                log::warn!("unknow random element {path}");
            } else {
                element.set_any(name, PropertyValue::String(path));
            }
            return;
        }

        if path == "none" {
            element.remove_any(prop);
            return;
        }

        if binding::is_binding(&path) {
            element.set_binding(name, Binding::new(&path, false));
            element.set_any(name, PropertyValue::String(path));
            return;
        }
        element.remove_binding(prop);

        if resource_manager::file_exists(&path) {
            element.set_any(name, PropertyValue::String(path));
            return;
        }
        if (str.starts_with('.') || str.starts_with('~')) && self.paths.len() > 1 {
            let root_folder = fs::get_parent(&self.paths[0]);
            let root_path = resolve_relative_path(str, &root_folder);
            if root_path != path && resource_manager::file_exists(&root_path) {
                element.set_any(name, PropertyValue::String(root_path));
                return;
            }
        }
        log::debug!("Warning : could not find file \"{value}\" (which resolved to \"{path}\") ");
    }

    // Public API --------------------------------------------------------------

    /// `getDefaultView`: `<theme defaultView>`, the gamelist view to use
    /// when the user's view style is `automatic`.
    pub fn default_view(&self) -> &str {
        self.ext.as_deref().map_or("", |e| &e.default_view)
    }

    /// `getDefaultTransition`: `<theme defaultTransition>`, the view
    /// transition when the user's transition style is `auto`.
    pub fn default_transition(&self) -> &str {
        self.ext.as_deref().map_or("", |e| &e.default_transition)
    }

    /// `getSystemThemeFolder`: the system's theme folder (`default` when a
    /// `$system` include fell back to it).
    pub fn system_theme_folder(&self) -> &str {
        self.ext.as_deref().map_or("", |e| &e.system_theme_folder)
    }

    /// A view's custom view data and transition attributes (`batocera`
    /// dialect; `None` for views without any).
    pub fn view_info(&self, view: &str) -> Option<&ViewInfo> {
        self.find_view(view)?.info.as_deref()
    }

    /// `isCustomView`.
    pub fn is_custom_view(&self, view: &str) -> bool {
        self.view_info(view).is_some_and(|i| i.is_custom)
    }

    /// `getCustomViewBaseType`: the root ancestor of a custom view.
    pub fn get_custom_view_base_type(&self, view: &str) -> &str {
        self.view_info(view).map_or("", |i| &i.base_type)
    }

    /// `getViewDisplayName`: the name of a view for the view style menu;
    /// `translate` is applied to views without a display name.
    pub fn get_view_display_name(&self, view: &str, translate: impl Fn(&str) -> String) -> String {
        if self.find_view(view).is_none() {
            return view.to_owned();
        }
        match self.view_info(view) {
            Some(i) if !i.display_name.is_empty() => i.display_name.clone(),
            _ => translate(view),
        }
    }

    /// `getViewsOfTheme`: the gamelist views (standard and custom) with
    /// their display names, in definition order (`menu`, `system`,
    /// `screen` and `splash` excluded).
    ///
    /// Batocera bug fixed: `controlcenter`, the control center's card, was
    /// offered as a gamelist view.
    pub fn get_views_of_theme(&self) -> Vec<(&str, &str)> {
        self.views
            .iter()
            .filter(|(k, _)| {
                !matches!(
                    k.as_ref(),
                    "menu" | "system" | "screen" | "splash" | "controlcenter"
                )
            })
            .map(|(k, v)| {
                let display = v
                    .info
                    .as_deref()
                    .map(|i| i.display_name.as_str())
                    .filter(|d| !d.is_empty())
                    .unwrap_or(k);
                (k.as_ref(), display)
            })
            .collect()
    }

    /// `getElementNames`: the elements of a view with a given type, in
    /// definition order.
    pub fn get_element_names(&self, view: &str, expected_type: &str) -> Vec<&str> {
        self.find_view(view).map_or_else(Vec::new, |v| {
            v.elements
                .iter()
                .filter(|(_, e)| e.r#type == expected_type)
                .map(|(k, _)| k.as_str())
                .collect()
        })
    }

    /// A variable like Batocera's `getVariable`: the theme's, the system
    /// map's, then (`batocera` dialect) the built-ins (`lang`, `screen.*`,
    /// `global.*`, `settings.*`...).
    #[cfg(test)]
    pub fn get_variable_with_builtins(&self, name: &str) -> Option<Cow<'_, str>> {
        self.variable_value(name)
    }

    /// `clone(viewName)`: a theme with the same variables, subsets and
    /// settings and only `view` (every view when empty), for per-game
    /// theme files ([`append_file`](Self::append_file)).
    pub fn clone_view(&self, view: &str) -> ThemeData {
        let mut theme = ThemeData::new();
        theme.paths = self.paths.first().cloned().into_iter().collect();
        theme.version = self.version;
        theme.resolution = self.resolution;
        theme.variables = self.variables.clone();
        theme.dialect = self.dialect;
        theme.ext = self.ext.as_ref().map(|e| {
            let mut e = e.as_ref().clone();
            e.per_game_override = false;
            e.imported_nodes = 0;
            Box::new(e)
        });
        if view.is_empty() {
            theme.views = self.views.clone();
        } else if let Some((k, v)) = self.views.iter().find(|(k, _)| *k == view) {
            theme.views.push((k.clone(), v.clone()));
        }
        theme
    }
}

impl ThemeElement {
    /// `element.properties[name] = prop` (a whole property, for
    /// `importProperties`).
    fn set_property(&mut self, name: &'static str, prop: super::Property) {
        let properties = self.properties.to_mut();
        match properties.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = prop,
            None => properties.push((name, prop)),
        }
    }
}

mod templates;

#[cfg(test)]
mod tests;
