//! Batocera's theme configuration menus (`GuiMenu.cpp`
//! `openThemeConfiguration`, `saveSubsetSettings`, `loadSubsetSettings`),
//! re-implemented from Batocera's behavior; not part of RetroPie ES.
//!
//! * THEME CONFIGURATION (UI SETTINGS, themes with options or a grid
//!   view): the theme's subsets (color set, icon set, menu, system and
//!   gamelist views, region, `subset.<name>`), the default grid size and
//!   RESET CUSTOMIZATIONS.
//! * VIEW CUSTOMIZATION (a system's view options): the options applying
//!   to the system's view, its grid size, and per-system overrides of the
//!   gamelist options, icons and file extensions.
//! * Per-theme memory: the choices of a theme are written to
//!   `<user>/themesettings/<theme>.cfg` when the user switches away from
//!   it, and read back when switching to it again.
//! * GAMELIST VIEW STYLE values: the views of the theme, custom
//!   views included.
//!
//! Cost: nothing until a menu opens or the theme set changes; then one
//! small file written and one read.

use std::rc::Rc;

use super::gui_menu::ext;
use super::gui_settings::GuiSettings;
use super::menu_stubs::{MenuFlags, MenuFlagsRef};
use crate::app::file_data::versions;
use crate::app::system_data::{self, SystemDataRef};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{n_, tr};
use crate::core::settings;
use crate::core::system_conf;
use crate::core::theme_data::ThemeData;
use crate::core::utils::string_util;
use crate::core::window;

/// `GuiGamelistOptions::gridSizes`.
pub const GRID_SIZES: &[&str] = &[
    "automatic",
    "1x1",
    "1x2",
    "1x3",
    "1x4",
    "1x5",
    "1x6",
    "1x7",
    "2x1",
    "2x2",
    "2x3",
    "2x4",
    "2x5",
    "2x6",
    "2x7",
    "3x1",
    "3x2",
    "3x3",
    "3x4",
    "3x5",
    "3x6",
    "3x7",
    "4x1",
    "4x2",
    "4x3",
    "4x4",
    "4x5",
    "4x6",
    "4x7",
    "5x1",
    "5x2",
    "5x3",
    "5x4",
    "5x5",
    "5x6",
    "5x7",
    "6x1",
    "6x2",
    "6x3",
    "6x4",
    "6x5",
    "6x6",
    "6x7",
    "7x1",
    "7x2",
    "7x3",
    "7x4",
    "7x5",
    "7x6",
    "7x7",
];

/// ES's GAMELIST VIEW STYLE values.
const ES_VIEW_STYLES: &[&str] = &["automatic", "basic", "detailed", "video", "grid"];

/// The setting holding a theme option's choice: Batocera's dedicated keys
/// for its well-known options, `subset.<name>` for the others.
pub fn subset_setting_name(subset: &str) -> String {
    match subset {
        "colorset" => "ThemeColorSet".to_owned(),
        "iconset" => "ThemeIconSet".to_owned(),
        "menu" => "ThemeMenu".to_owned(),
        "systemview" => "ThemeSystemView".to_owned(),
        "gamelistview" => "ThemeGamelistView".to_owned(),
        "region" => "ThemeRegionName".to_owned(),
        _ => format!("subset.{subset}"),
    }
}

/// The label of the view style `view` named `name`: Batocera's
/// translated names of the built-in views (`_("automatic")`,
/// `_("basic")`...), a theme's own view as the theme names it.
fn view_style_label(view: &str, name: &str) -> String {
    match view {
        "automatic" => tr("automatic"),
        "basic" => tr("basic"),
        "detailed" => tr("detailed"),
        "video" => tr("video"),
        "grid" => tr("grid"),
        "gamecarousel" => tr("gamecarousel"),
        _ => name,
    }
    .to_owned()
}

/// The GAMELIST VIEW STYLE values `(value, label)`: ES's list,
/// unless the theme has custom views (`batocera` themes): then
/// "automatic" and the theme's views, custom views with their display
/// names. The built-in views' labels are translated (Batocera).
pub fn gamelist_view_styles(theme: Option<&ThemeData>) -> Vec<(String, String)> {
    if let Some(theme) = theme {
        let views = theme.get_views_of_theme();
        if views.iter().any(|(view, _)| theme.is_custom_view(view)) {
            let mut styles = vec![(
                "automatic".to_owned(),
                view_style_label("automatic", "automatic"),
            )];
            styles.extend(
                views
                    .into_iter()
                    .map(|(view, name)| (view.to_owned(), view_style_label(view, name))),
            );
            return styles;
        }
    }
    let mut styles: Vec<(String, String)> = ES_VIEW_STYLES
        .iter()
        .map(|v| ((*v).to_owned(), view_style_label(v, v)))
        .collect();
    // Batocera: the game carousel of a theme having it
    if theme.is_some_and(|t| t.has_view("gamecarousel")) {
        styles.push((
            "gamecarousel".to_owned(),
            view_style_label("gamecarousel", "gamecarousel"),
        ));
    }
    styles
}

/// `<user>/themesettings`.
fn theme_settings_dir() -> String {
    format!(
        "{}/themesettings",
        crate::core::paths::get().user_emulation_station
    )
}

/// A string setting, without creating it when unset.
fn get(name: &str) -> String {
    settings::get_string_or(name, "")
}

/// Sets a string setting, removing it when empty; returns whether it
/// changed.
fn set(name: &str, value: &str) -> bool {
    if get(name) == value {
        return false;
    }
    settings::set_string_unless_default(name, value, "");
    true
}

/// `saveSubsetSettings`: writes the theme choices of `theme_set` (the
/// theme being left) to `themesettings/<theme>.cfg` (Batocera's format:
/// `name=value` records ended by `\r`), or removes the file when there
/// is nothing to keep.
pub fn save_subset_settings(theme_set: &str) {
    if let Some(theme) = ext::current_theme() {
        save_subset_settings_of(&theme, theme_set);
    }
}

/// [`save_subset_settings`] with the options of `theme` (the current
/// system's theme).
fn save_subset_settings_of(theme: &ThemeData, theme_set: &str) {
    let systems = system_data::system_vector();

    let mut file_data = String::new();
    for subset in theme.get_sub_set_names("") {
        let setting = subset_setting_name(subset);
        let name = if setting.starts_with("subset.") {
            setting.as_str()
        } else {
            subset
        };
        let value = get(&setting);
        if !value.is_empty() {
            file_data += &format!("{name}={value}\r");
        }

        for system in &systems {
            let key = format!("subset.{}.{subset}", system.get_theme_folder());
            let value = get(&key);
            if !value.is_empty() {
                file_data += &format!("{key}={value}\r");
            }
        }
    }

    let style = get("GamelistViewStyle");
    if !style.is_empty() && style != "automatic" {
        file_data += &format!("GamelistViewStyle={style}\r");
    }
    let grid = get("DefaultGridSize");
    if !grid.is_empty() {
        file_data += &format!("DefaultGridSize={grid}\r");
    }

    for system in &systems {
        for suffix in ["defaultView", "gridSize"] {
            let key = format!("{}.{suffix}", system.get_name());
            let value = get(&key);
            if !value.is_empty() {
                file_data += &format!("{key}={value}\r");
            }
        }
    }

    let dir = theme_settings_dir();
    let file_name = format!("{dir}/{theme_set}.cfg");
    if file_data.is_empty() {
        let _ = std::fs::remove_file(&file_name);
    } else if let Err(e) =
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file_name, file_data))
    {
        log::error!("Unable to write {file_name}: {e}");
    }
}

/// The settings a theme change resets (Batocera: "theme changed without
/// setting options, forcing options to avoid crash/blank theme"): the
/// theme options, the view style and grid size, and each system's view.
pub fn reset_theme_choices() {
    for key in [
        "ThemeRegionName",
        "ThemeColorSet",
        "ThemeIconSet",
        "ThemeMenu",
        "ThemeSystemView",
        "ThemeGamelistView",
        "DefaultGridSize",
    ] {
        set(key, "");
    }
    // ES's default view style (Batocera stores an empty value)
    settings::set_string("GamelistViewStyle", "automatic");

    for key in settings::string_keys_starting_with("subset.") {
        set(&key, "");
    }

    // setSystemViewMode("automatic", Vector2f(0, 0))
    for system in system_data::system_vector() {
        set(&format!("{}.defaultView", system.get_name()), "");
        set(&format!("{}.gridSize", system.get_name()), "");
    }
}

/// `loadSubsetSettings(themeName)`: restores the choices kept for
/// `theme_set`, if any. Records are ended by `\r` (Batocera) or a new
/// line; `#` and `;` start comments.
pub fn load_subset_settings(theme_set: &str) {
    let file_name = format!("{}/{theme_set}.cfg", theme_settings_dir());
    let Ok(data) = std::fs::read_to_string(&file_name) else {
        return;
    };

    for (name, value) in string_util::key_value_lines(&data, true) {
        let key = match name {
            "colorset" | "iconset" | "menu" | "systemview" | "gamelistview" | "region" => {
                subset_setting_name(name)
            }
            "GamelistViewStyle" | "DefaultGridSize" => name.to_owned(),
            _ if name.contains(".defaultView")
                || name.contains(".gridSize")
                || name.starts_with("subset.") =>
            {
                name.to_owned()
            }
            _ => continue,
        };
        settings::set_string(&key, value);
    }
}

/// A theme option row being built: the setting it saves to, the subset
/// and its list.
struct ThemeOption {
    setting: String,
    default_setting: String,
    subset: String,
    component: Rc<std::cell::RefCell<OptionListComponent<String>>>,
}

/// THEME CONFIGURATION, from UI SETTINGS: `selected_theme_set` is the
/// THEME SET row's value, which must be the applied theme.
pub fn open_theme_configuration(selected_theme_set: Option<&str>) {
    if selected_theme_set.is_some_and(|t| t != settings::get_string("ThemeSet")) {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr(
            "YOU MUST APPLY THE THEME BEFORE EDITING ITS CONFIGURATION",
        ))));
        return;
    }
    let Some(system) = ext::current_system() else {
        return;
    };
    open(&system, None);
}

/// VIEW CUSTOMIZATION of `system`, whose game list view is `view_name`
/// (the game list options menu's entry).
pub fn open_view_customization(system: &SystemDataRef, view_name: &str) {
    open(system, Some(view_name));
}

/// `openThemeConfiguration(window, s, theme_set, systemTheme)`: global
/// without `view_name`, the system's view customization with it.
fn open(system: &SystemDataRef, view_name: Option<&str>) {
    let theme = system.get_theme();
    let per_system = view_name.is_some();
    let system_theme = system.get_theme_folder().to_owned();

    let mut s = GuiSettings::new(if per_system {
        tr("VIEW CUSTOMIZATION")
    } else {
        tr("THEME CONFIGURATION")
    });
    let flags = MenuFlagsRef::default();
    let reset_theme = Rc::new(std::cell::Cell::new(false));

    let view = view_name.unwrap_or("");
    let show_grid_features = match view_name {
        Some(v) => v == "grid" || theme.get_custom_view_base_type(v) == "grid",
        None => true,
    };
    let has_grid = show_grid_features && theme.has_view("grid");

    // Default grid size
    let mut grid_size = None;
    if has_grid {
        s.add_group(tr("GAMELIST STYLE"));
        let current = if per_system {
            get(&format!("{}.gridSize", system.get_name()))
        } else {
            get("DefaultGridSize")
        };
        let current = grid_size_value(&current);
        let list = OptionListComponent::<String>::new(tr("DEFAULT GRID SIZE"), false);
        {
            let mut l = list.borrow_mut();
            let found = GRID_SIZES.contains(&current.as_str());
            for (i, size) in GRID_SIZES.iter().enumerate() {
                l.add(
                    size,
                    (*size).to_owned(),
                    *size == current || (!found && i == 0),
                );
            }
        }
        s.add_with_label(tr("DEFAULT GRID SIZE"), list.clone());
        grid_size = Some(list);
    }

    // theme options: those without `appliesTo` first
    let subsets = theme.subsets();
    let mut subset_names: Vec<&str> = theme.get_sub_set_names(view);
    subset_names.sort_by_key(|name| {
        ThemeData::get_sub_set(subsets, name)
            .first()
            .is_some_and(|s| !s.applies_to.is_empty())
    });

    let mut options: Vec<ThemeOption> = Vec::new();
    let mut has_theme_option_group = false;
    let mut has_apply_to_group = false;
    for subset in subset_names {
        let setting_name = subset_setting_name(subset);
        let per_system_setting = per_system.then(|| format!("subset.{system_theme}.{subset}"));
        let entries = ThemeData::get_sub_set(subsets, subset);
        let Some(first) = entries.first() else {
            continue;
        };

        let mut selected_name = match &per_system_setting {
            Some(key) => get(key),
            None => get(&setting_name),
        };
        if per_system_setting.is_some() && selected_name.is_empty() {
            selected_name = get(&setting_name);
        }

        let display_name = first.sub_set_display_name.clone();
        let label = if display_name.is_empty() {
            format!("THEME {}", string_util::to_upper(subset))
        } else {
            display_name.clone()
        };
        let list = OptionListComponent::<String>::new(&label, false);

        let mut default_name = String::new();
        {
            let mut l = list.borrow_mut();
            let found = entries.iter().any(|e| e.name == selected_name);
            for (i, entry) in entries.iter().enumerate() {
                if per_system {
                    let mut default_value = get(&setting_name);
                    if default_value.is_empty() {
                        default_value = theme.get_default_sub_set_value(subset).to_owned();
                    }
                    if entry.name == default_value {
                        default_name = string_util::to_upper(&entry.display_name);
                    }
                }
                l.add(
                    &entry.display_name,
                    entry.name.clone(),
                    entry.name == selected_name || (!found && i == 0),
                );
            }
        }

        if display_name.is_empty() {
            if !has_theme_option_group {
                has_theme_option_group = true;
                s.add_group(tr("THEME OPTIONS"));
            }
            s.add_with_label(&label, list.clone());
        } else {
            let has_apply_to = !first.applies_to.is_empty();
            let mut prefix = String::new();
            if !per_system {
                for applies in &first.applies_to {
                    let pfx = theme.get_view_display_name(applies, str::to_owned);
                    if !pfx.is_empty() {
                        if !prefix.is_empty() {
                            prefix += ", ";
                        }
                        prefix += &pfx;
                    }
                }
                prefix = string_util::to_upper(&prefix);
            }

            if has_apply_to && !has_apply_to_group {
                has_apply_to_group = true;
                s.add_group(tr("GAMELIST THEME OPTIONS"));
            } else if !has_apply_to && !has_theme_option_group {
                has_theme_option_group = true;
                s.add_group(tr("THEME OPTIONS"));
            }

            if display_name == "-" && entries.len() <= 1 {
                // a separator
                s.add_group("");
            } else if !prefix.is_empty() {
                s.add_with_description(
                    &display_name,
                    &prefix,
                    Some(list.clone()),
                    None,
                    false,
                    false,
                );
            } else if !default_name.is_empty() {
                s.add_with_description(
                    &display_name,
                    &format!("{} : {default_name}", tr("DEFAULT VALUE")),
                    Some(list.clone()),
                    None,
                    false,
                    false,
                );
            } else {
                s.add_with_label(&display_name, list.clone());
            }
        }

        options.push(ThemeOption {
            setting: per_system_setting.unwrap_or_else(|| setting_name.clone()),
            default_setting: setting_name,
            subset: subset.to_owned(),
            component: list,
        });
    }

    if per_system {
        add_system_options(&mut s, &flags, system);
    } else {
        s.add_group(tr("TOOLS"));
        let reset = reset_theme.clone();
        let id = s.id();
        s.add_entry(
            tr("RESET CUSTOMIZATIONS"),
            false,
            Some(Rc::new(move || {
                reset.set(true);
                super::gui_settings::delete_gui(id);
            })),
            false,
            false,
        );
    }

    // theme_colorset, theme_iconset, theme_menu, theme_systemview,
    // theme_gamelistview, theme_region
    let system = system.clone();
    s.add_save_func(move || {
        let theme = system.get_theme();
        let mut reload = false;
        for opt in &options {
            let mut value = opt.component.borrow().get_selected();
            if per_system && !value.is_empty() {
                let mut default_value = get(&opt.default_setting);
                if default_value.is_empty() {
                    default_value = theme.get_default_sub_set_value(&opt.subset).to_owned();
                }
                if value == default_value {
                    value.clear();
                }
            } else if !per_system && value == theme.get_default_sub_set_value(&opt.subset) {
                value.clear();
            }
            reload |= set(&opt.setting, &value);
        }

        let grid = grid_size.as_ref().map_or_else(String::new, |l| {
            grid_size_setting(&l.borrow().get_selected())
        });
        if per_system {
            reload |= set(&format!("{}.gridSize", system.get_name()), &grid);
        } else {
            reload |= set("DefaultGridSize", &grid);
        }

        if reset_theme.get() {
            reset_customizations();
            flags.reload_all.set(true);
        }

        if reload || flags.reload_all.get() || flags.reload_games.get() {
            apply(&flags, per_system.then_some(&system));
        }
    });

    window::push_gui(gui_component::make(s));
}

/// The reload after a theme configuration change: the games when the
/// files shown changed, else every view (global), else the system's view.
fn apply(flags: &MenuFlags, system: Option<&SystemDataRef>) {
    let reload_games = flags.reload_games.take();
    flags.reload_all.set(false);
    if reload_games {
        ext::reload_all_games(false);
    } else if let Some(system) = system {
        ext::reload_game_list_view(system);
    } else {
        ext::update_systems_list();
        ext::reload_all(true);
    }
}

/// RESET CUSTOMIZATIONS: the theme choices, the per-system gamelist
/// options, and the theme's memory file.
fn reset_customizations() {
    reset_theme_choices();
    for system in system_data::system_vector() {
        for name in [
            "FavoritesFirst",
            "ShowHiddenFiles",
            "IndexDirectoryDepth",
            "FolderViewMode",
            "ShowFilenames",
            "ShowParentFolder",
        ] {
            system_conf::set_system_override(system.get_name(), name, "");
        }
    }
    settings::save_file();
    let path = format!(
        "{}/{}.cfg",
        theme_settings_dir(),
        settings::get_string("ThemeSet")
    );
    let _ = std::fs::remove_file(path);
}

/// The grid size row value of a stored size (`"5 3"`, Batocera's
/// `Vector2f::toString` without decimals): `5x3`, `automatic` when unset.
fn grid_size_value(stored: &str) -> String {
    let mut it = stored
        .split_whitespace()
        .map(|v| v.parse::<f32>().unwrap_or(0.0));
    let (x, y) = (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0));
    if x == 0.0 && y == 0.0 {
        "automatic".to_owned()
    } else {
        format!("{}x{}", x as i32, y as i32)
    }
}

/// The stored size of a grid size row value: `5x3` is `"5 3"`,
/// `automatic` is empty.
fn grid_size_setting(value: &str) -> String {
    match value.split_once('x') {
        Some((x, y)) => {
            let (x, y) = (
                x.parse::<f32>().unwrap_or(0.0),
                y.parse::<f32>().unwrap_or(0.0),
            );
            if x == 0.0 && y == 0.0 {
                String::new()
            } else {
                format!("{} {}", x as i32, y as i32)
            }
        }
        None => String::new(),
    }
}

/// A per-system override row: AUTO (the global value, shown as the
/// description) and `values`; a value set by hand stays selectable.
#[allow(clippy::too_many_arguments)]
fn add_override(
    s: &mut GuiSettings,
    flags: &MenuFlagsRef,
    system: &str,
    title: &str,
    name: &str,
    values: &[(&str, &str)],
    default_text: &str,
    reload_games: bool,
) {
    let current = system_conf::system_override(system, name).unwrap_or_default();
    let list = OptionListComponent::<String>::new(title, false);
    {
        let mut l = list.borrow_mut();
        let mut found = current.is_empty();
        l.add(tr("AUTO"), String::new(), current.is_empty());
        for (label, value) in values {
            let selected = !current.is_empty() && current == *value;
            found |= selected;
            l.add(tr(label), (*value).to_owned(), selected);
        }
        if !found {
            l.add(&current, current.clone(), true);
        }
    }
    s.add_with_description(
        title,
        &format!("{} : {}", tr("DEFAULT VALUE"), tr(default_text)),
        Some(list.clone()),
        None,
        false,
        false,
    );
    let flags = flags.clone();
    let system = system.to_owned();
    let name = name.to_owned();
    s.add_save_func(move || {
        let selected = list.borrow().get_selected();
        if system_conf::system_override(&system, &name).unwrap_or_default() != selected
            && system_conf::set_system_override(&system, &name, &selected)
        {
            flags.reload_all.set(true);
            if reload_games {
                flags.reload_games.set(true);
            }
        }
    });
}

/// "YES" / "NO" for a bool setting.
fn yes_no(name: &str) -> &'static str {
    if settings::get_bool(name) {
        n_("YES")
    } else {
        n_("NO")
    }
}

const YES_NO: &[(&str, &str)] = &[(n_("YES"), "1"), (n_("NO"), "0")];

/// SHOW TAGS ICONS's default value for the global `ShowTags`. With a
/// RetroPie theme the tags show only when set by hand (Batocera's default,
/// before the name, is off there).
fn show_tags_default_text(value: &str, batocera_theme: bool) -> &'static str {
    match value {
        "1" => n_("AFTER NAME"),
        "2" => n_("NO"),
        "" | "auto" if !batocera_theme => n_("NO"),
        _ => n_("BEFORE NAME"),
    }
}

/// VIEW CUSTOMIZATION's per-system overrides: gamelist options, icons,
/// file names, file extensions.
fn add_system_options(s: &mut GuiSettings, flags: &MenuFlagsRef, system: &SystemDataRef) {
    let name = system.get_name();

    s.add_group(tr("GAMELIST OPTIONS"));
    add_override(
        s,
        flags,
        name,
        tr("SHOW FAVORITES ON TOP"),
        "FavoritesFirst",
        YES_NO,
        yes_no("FavoritesFirst"),
        false,
    );
    add_override(
        s,
        flags,
        name,
        tr("SHOW HIDDEN FILES"),
        "ShowHiddenFiles",
        YES_NO,
        yes_no("ShowHiddenFiles"),
        false,
    );
    let depth = settings::get_int("IndexDirectoryDepth");
    let depth_text = if depth <= 0 {
        n_("UNLIMITED").to_owned()
    } else {
        depth.to_string()
    };
    let depths: Vec<String> = (1..=10).map(|i| i.to_string()).collect();
    let mut depth_values: Vec<(&str, &str)> = vec![(n_("UNLIMITED"), "0")];
    depth_values.extend(depths.iter().map(|d| (d.as_str(), d.as_str())));
    add_override(
        s,
        flags,
        name,
        tr("DIRECTORY DEPTH TO INDEX"),
        "IndexDirectoryDepth",
        &depth_values,
        &depth_text,
        true,
    );
    let folder_view = string_util::to_upper(&settings::get_string("FolderViewMode"));
    add_override(
        s,
        flags,
        name,
        tr("SHOW FOLDERS"),
        "FolderViewMode",
        &[
            (n_("always"), "always"),
            (n_("never"), "never"),
            (n_("having multiple games"), "having multiple games"),
        ],
        &folder_view,
        false,
    );
    add_override(
        s,
        flags,
        name,
        tr("SHOW '..' PARENT FOLDER"),
        "ShowParentFolder",
        YES_NO,
        yes_no("ShowParentFolder"),
        false,
    );

    s.add_group(tr("ICONS"));
    let tags = show_tags_default_text(
        &settings::get_string("ShowTags"),
        system.get_theme().is_batocera(),
    );
    add_override(
        s,
        flags,
        name,
        tr("SHOW TAGS ICONS"),
        "ShowTags",
        &[
            (n_("BEFORE NAME"), "0"),
            (n_("AFTER NAME"), "1"),
            (n_("NO"), "2"),
        ],
        tags,
        false,
    );
    let flags_text = match settings::get_string("ShowFlags").as_str() {
        "1" => n_("BEFORE NAME"),
        "2" => n_("AFTER NAME"),
        _ => n_("NO"),
    };
    add_override(
        s,
        flags,
        name,
        tr("SHOW REGION FLAG"),
        "ShowFlags",
        &[
            (n_("NO"), "0"),
            (n_("BEFORE NAME"), "1"),
            (n_("AFTER NAME"), "2"),
        ],
        flags_text,
        false,
    );
    for (title, key) in [
        (tr("SHOW SAVESTATE ICON"), "ShowSaveStates"),
        (tr("SHOW MANUAL ICON"), "ShowManualIcon"),
        (tr("SHOW MULTIPLE VERSIONS ICON"), versions::ICON),
        (tr("SHOW RETROACHIEVEMENTS ICON"), "ShowCheevosIcon"),
        (tr("SHOW GUN ICON"), "ShowGunIconOnGames"),
        (tr("SHOW WHEEL ICON"), "ShowWheelIconOnGames"),
        (tr("SHOW TRACKBALL ICON"), "ShowTrackballIconOnGames"),
        (tr("SHOW SPINNER ICON"), "ShowSpinnerIconOnGames"),
        (tr("SHOW FILENAMES INSTEAD"), "ShowFilenames"),
    ] {
        add_override(s, flags, name, title, key, YES_NO, yes_no(key), false);
    }

    // File extensions
    if !system.is_collection() && system.is_game_system() {
        let key = format!("{name}.HiddenExt");
        let hidden = get(&key);
        let hidden: Vec<&str> = hidden.split(';').collect();
        let list = OptionListComponent::<String>::new(tr("FILE EXTENSIONS"), true);
        let ext_id = |ext: &str| string_util::to_lower(&ext.replace('.', ""));
        {
            let mut l = list.borrow_mut();
            for ext in system.get_extensions() {
                let id = ext_id(ext);
                l.add(ext, id.clone(), !hidden.contains(&id.as_str()));
            }
        }
        s.add_with_label(tr("FILE EXTENSIONS"), list.clone());
        let flags = flags.clone();
        let system = system.clone();
        s.add_save_func(move || {
            let selected = list.borrow().get_selected_objects();
            let hidden: Vec<String> = system
                .get_extensions()
                .iter()
                .map(|e| ext_id(e))
                .filter(|id| !selected.contains(id))
                .collect();
            if set(&key, &hidden.join(";")) {
                settings::save_file();
                flags.reload_all.set(true);
                flags.reload_games.set(true);
            }
        });
    }
}

#[cfg(test)]
mod tests;
