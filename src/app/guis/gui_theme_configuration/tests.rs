//! Characterization of the theme configuration menus.

use std::rc::Rc;

use super::*;
use crate::app::guis::gui_menu::tests::{assert_rows, set_defaults, top_settings_labels};
use crate::app::guis::gui_settings::test_util::*;
use crate::app::system_data::{SystemData, SystemEnvironmentData};

/// A Batocera theme set `myset` in the test home: options (a color set
/// shown as "Colors", a system view option, a gamelist option) and a
/// custom view.
fn theme_set(env: &Env) {
    let dir = env.home.path().join(".emulationstation/themes/myset/snes");
    std::fs::create_dir_all(dir.join("colors")).unwrap();
    let theme =
        |body: &str| format!("<theme>\n<formatVersion>7</formatVersion>\n{body}\n</theme>\n");
    for name in ["dark", "light"] {
        std::fs::write(
            dir.join(format!("colors/{name}.xml")),
            theme(&format!("<variables><bg>{name}</bg></variables>")),
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("theme.xml"),
        theme(
            r#"<include subset="colorset" name="dark" displayName="Dark" subSetDisplayName="Colors">./colors/dark.xml</include>
            <include subset="colorset" name="light" displayName="Light">./colors/light.xml</include>
            <subset name="opts" displayName="Options" appliesTo="basic">
                <include name="one" displayName="One">./colors/dark.xml</include>
                <include name="two" displayName="Two">./colors/light.xml</include>
            </subset>
            <view name="basic"><text name="t"><text>${bg}</text></text></view>
            <customView name="Boxes" displayName="Big boxes" inherits="basic"/>"#,
        ),
    )
    .unwrap();
}

/// The `snes` system, its theme loaded from `myset`.
fn snes(env: &Env) -> crate::app::system_data::SystemDataRef {
    theme_set(env);
    settings::set_string("ThemeSet", "myset");
    let env_data = Rc::new(SystemEnvironmentData::default());
    let snes = SystemData::new("snes", "Super Nintendo", env_data, "snes", false);
    snes.load_theme();
    system_data::with_system_vector(|v| v.push(snes.clone()));
    snes
}

fn cleanup() {
    system_data::with_system_vector(Vec::clear);
    ext::take_log();
    reset_theme_choices();
    set_defaults();
}

#[test]
fn subset_setting_names() {
    assert_eq!(subset_setting_name("colorset"), "ThemeColorSet");
    assert_eq!(subset_setting_name("iconset"), "ThemeIconSet");
    assert_eq!(subset_setting_name("menu"), "ThemeMenu");
    assert_eq!(subset_setting_name("systemview"), "ThemeSystemView");
    assert_eq!(subset_setting_name("gamelistview"), "ThemeGamelistView");
    assert_eq!(subset_setting_name("region"), "ThemeRegionName");
    assert_eq!(subset_setting_name("opts"), "subset.opts");
}

#[test]
fn grid_sizes_are_stored_like_batocera() {
    assert_eq!(grid_size_setting("5x3"), "5 3");
    assert_eq!(grid_size_setting("automatic"), "");
    assert_eq!(grid_size_value("5 3"), "5x3");
    assert_eq!(grid_size_value("5.000000 3.000000"), "5x3");
    assert_eq!(grid_size_value(""), "automatic");
    assert_eq!(grid_size_value("0 0"), "automatic");
}

#[test]
fn view_styles_are_es_unless_the_theme_has_custom_views() {
    let env = Env::new();
    let es: Vec<(String, String)> = ES_VIEW_STYLES
        .iter()
        .map(|v| ((*v).to_owned(), (*v).to_owned()))
        .collect();
    assert_eq!(gamelist_view_styles(None), es);
    assert_eq!(gamelist_view_styles(Some(&ThemeData::new())), es);

    let snes = snes(&env);
    assert_eq!(
        gamelist_view_styles(Some(&snes.get_theme())),
        [
            ("automatic", "automatic"),
            ("basic", "basic"),
            ("Boxes", "Big boxes")
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
    cleanup();
}

#[test]
fn built_in_view_styles_are_translated() {
    use crate::core::locale::{self, Catalog};
    let _env = Env::new();
    let po = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n\
              msgid \"automatic\"\nmsgstr \"automatique\"\n\n\
              msgid \"detailed\"\nmsgstr \"détaillé\"\n";
    locale::set_catalog(Some(Box::leak(Box::new(Catalog::parse("fr", po)))));
    let styles = gamelist_view_styles(None);
    locale::set_catalog(None);
    // the values stay the views' names
    assert_eq!(
        styles[0],
        ("automatic".to_owned(), "automatique".to_owned())
    );
    assert_eq!(styles[2], ("detailed".to_owned(), "détaillé".to_owned()));
    assert_eq!(styles[1], ("basic".to_owned(), "basic".to_owned()));
    cleanup();
}

#[test]
fn theme_choices_are_kept_per_theme() {
    let env = Env::new();
    let snes = snes(&env);
    settings::set_string("ThemeColorSet", "light");
    settings::set_string("subset.opts", "two");
    settings::set_string("subset.snes.opts", "one");
    settings::set_string("GamelistViewStyle", "Boxes");
    settings::set_string("DefaultGridSize", "5 3");
    settings::set_string("snes.defaultView", "basic");

    save_subset_settings_of(&snes.get_theme(), "myset");
    let file = env
        .home
        .path()
        .join(".emulationstation/themesettings/myset.cfg");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "colorset=light\rsubset.opts=two\rsubset.snes.opts=one\rGamelistViewStyle=Boxes\r\
         DefaultGridSize=5 3\rsnes.defaultView=basic\r"
    );

    // a theme change resets the choices...
    reset_theme_choices();
    assert_eq!(settings::get_string("ThemeColorSet"), "");
    assert!(settings::string_keys_starting_with("subset.").is_empty());
    assert_eq!(settings::get_string("GamelistViewStyle"), "automatic");
    assert_eq!(get("DefaultGridSize"), "");
    assert_eq!(get("snes.defaultView"), "");

    // ...and coming back restores them
    load_subset_settings("myset");
    assert_eq!(settings::get_string("ThemeColorSet"), "light");
    assert_eq!(get("subset.opts"), "two");
    assert_eq!(get("subset.snes.opts"), "one");
    assert_eq!(settings::get_string("GamelistViewStyle"), "Boxes");
    assert_eq!(get("DefaultGridSize"), "5 3");
    assert_eq!(get("snes.defaultView"), "basic");

    // nothing to keep: no file
    reset_theme_choices();
    save_subset_settings_of(&snes.get_theme(), "myset");
    assert!(!file.exists());
    // an unknown theme has nothing to restore
    load_subset_settings("other");
    assert_eq!(settings::get_string("ThemeColorSet"), "");
    cleanup();
}

#[test]
fn theme_configuration_menu() {
    let env = Env::new();
    set_defaults();
    let _snes = snes(&env);
    ext::take_log();

    // the theme set row must be applied first
    open_theme_configuration(Some("another"));
    with_top(|m: &GuiMsgBox| {
        assert_eq!(
            m.msg().borrow().text(),
            "YOU MUST APPLY THE THEME BEFORE EDITING ITS CONFIGURATION"
        );
    });
    env.press(KEY_A);

    open_theme_configuration(Some("myset"));
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "THEME CONFIGURATION"
        );
    });
    // theme-wide options first, then those of views
    assert_rows(
        &top_settings_labels(),
        &["COLORS", "OPTIONS", "RESET CUSTOMIZATIONS"],
        &[],
    );
    with_top(|s: &GuiSettings| {
        assert_eq!(
            options::<String>(s.menu(), 0),
            (
                vec!["Dark".to_owned(), "Light".to_owned()],
                vec!["dark".to_owned()]
            )
        );
    });

    // Light; the default (first) value is not stored
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(settings::get_string("ThemeColorSet"), "light");
    assert_eq!(ext::take_log(), ["update systems list", "reload all true"]);

    // RESET CUSTOMIZATIONS
    settings::set_bool("snes.FavoritesFirst", true);
    system_conf::set_system_override("snes", "FavoritesFirst", "1");
    open_theme_configuration(Some("myset"));
    env.press(KEY_DOWN);
    env.press(KEY_DOWN);
    env.press(KEY_A);
    window::flush_deferred();
    assert_eq!(settings::get_string("ThemeColorSet"), "");
    assert!(system_conf::system_override("snes", "FavoritesFirst").is_none());
    assert_eq!(ext::take_log(), ["update systems list", "reload all true"]);
    assert_eq!(window::get_gui_stack_size(), 1);
    cleanup();
}

#[test]
fn view_customization_menu() {
    let env = Env::new();
    set_defaults();
    let snes = snes(&env);
    ext::take_log();

    open_view_customization(&snes, "basic");
    with_top(|s: &GuiSettings| {
        assert_eq!(
            s.menu().borrow().title().borrow().text(),
            "VIEW CUSTOMIZATION"
        );
    });
    let labels = top_settings_labels();
    // the options applying to the view, then the system's overrides
    assert_rows(
        &labels,
        &["OPTIONS"],
        &[
            "SHOW FAVORITES ON TOP",
            "SHOW HIDDEN FILES",
            "DIRECTORY DEPTH TO INDEX",
            "SHOW FOLDERS",
            "SHOW '..' PARENT FOLDER",
            "SHOW TAGS ICONS",
            "SHOW REGION FLAG",
            "SHOW SAVESTATE ICON",
            "SHOW MANUAL ICON",
            "SHOW MULTIPLE VERSIONS ICON",
            "SHOW RETROACHIEVEMENTS ICON",
            "SHOW GUN ICON",
            "SHOW WHEEL ICON",
            "SHOW TRACKBALL ICON",
            "SHOW SPINNER ICON",
            "SHOW FILENAMES INSTEAD",
        ],
    );

    // nothing changed: nothing stored, nothing reloaded
    env.press(KEY_B);
    assert!(ext::take_log().is_empty());
    assert!(settings::string_keys_starting_with("subset.").is_empty());

    // Options -> Two (per system), favorites on top -> YES
    open_view_customization(&snes, "basic");
    env.press(KEY_RIGHT);
    env.press(KEY_DOWN);
    env.press(KEY_RIGHT);
    env.press(KEY_B);
    assert_eq!(get("subset.snes.opts"), "two");
    assert_eq!(
        system_conf::system_override("snes", "FavoritesFirst").as_deref(),
        Some("1")
    );
    assert_eq!(ext::take_log(), ["reload view snes"]);

    // back to the default value: the override is removed
    open_view_customization(&snes, "basic");
    env.press(KEY_LEFT);
    env.press(KEY_B);
    assert_eq!(get("subset.snes.opts"), "");
    cleanup();
}

#[test]
fn show_tags_default_follows_the_theme_dialect() {
    // Batocera's default: before the name
    assert_eq!(show_tags_default_text("", true), "BEFORE NAME");
    assert_eq!(show_tags_default_text("auto", true), "BEFORE NAME");
    // Off with a RetroPie theme until set by hand
    assert_eq!(show_tags_default_text("", false), "NO");
    assert_eq!(show_tags_default_text("auto", false), "NO");
    assert_eq!(show_tags_default_text("0", false), "BEFORE NAME");
    for batocera in [true, false] {
        assert_eq!(show_tags_default_text("1", batocera), "AFTER NAME");
        assert_eq!(show_tags_default_text("2", batocera), "NO");
    }
}
