//! The values theme bindings read for a game (feature V12): Batocera's
//! `FileData::getProperty` (the `game` namespace), the game's system
//! (`SystemData::getProperty`, the `system` namespace) and Batocera's
//! `GlobalBinding` and `SettingsBinding` (`global`, `settings`), behind
//! the parsed-data API's [`BindingSource`]; and the folder breadcrumb
//! (`FileData::getBreadCrumbPath`, feature V8).
//!
//! Not an ES file: re-implemented from Batocera's behavior. Nothing here
//! runs for a RetroPie theme (it has no bindings); for a Batocera theme,
//! a value is computed only when a bound property asks for it, once per
//! cursor change.

use std::rc::Rc;

use crate::app::collection_system_manager;
use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::file_filter_index::{GameTrait, game_has_trait};
use crate::app::meta_data::{self, MetaDataType};
use crate::app::system_data::SystemDataRef;
use crate::app::views::gamelist::game_name_formatter::GameNameFormatter;
use crate::app::views::gamelist::hooks;
use crate::core::theme_data::{BindingSource, BoundValue, environment};
use crate::core::utils::{file_system_util, string_util, time_util};
use crate::core::{renderer, settings, system_conf};

/// A [`BindingSource`] for the selected game of a view (or none: every
/// binding then resolves to an empty text, Batocera's null bindable).
pub struct GameBindingSource {
    game: Option<FileDataRef>,
}

impl GameBindingSource {
    /// The bindings of `game` (and its system).
    pub fn new(game: Option<FileDataRef>) -> Self {
        Self { game }
    }
}

impl BindingSource for GameBindingSource {
    fn has_item(&self) -> bool {
        self.game.is_some()
    }

    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue> {
        match namespace {
            "game" => game_property(self.game.as_ref()?, path),
            // the bindable parent of a game: its system
            "system" => {
                let game = self.game.as_ref()?;
                system_property(&bindable_system(game), path)
            }
            "global" => global_property(path),
            "settings" => settings_property(path),
            _ => None,
        }
    }
}

/// A [`BindingSource`] for an item template instance of a game (the game
/// carousel's items, V1) or of a system (the system view's grid and text
/// list): Batocera's `GridTemplateBinding`, the `grid` namespace (`label`:
/// the item's decorated name; `h` / `y`: the height to width and width to
/// height ratios of the item), then the item's own (`S`).
pub struct TemplateBindingSource<'a, S = GameBindingSource> {
    item: S,
    label: &'a str,
    size: crate::core::math::Vec2,
}

impl<'a> TemplateBindingSource<'a> {
    pub fn new(game: FileDataRef, label: &'a str, size: crate::core::math::Vec2) -> Self {
        Self {
            item: GameBindingSource::new(Some(game)),
            label,
            size,
        }
    }
}

impl<'a> TemplateBindingSource<'a, SystemBindingSource> {
    pub fn of_system(system: SystemDataRef, label: &'a str, size: crate::core::math::Vec2) -> Self {
        Self {
            item: SystemBindingSource::new(system),
            label,
            size,
        }
    }
}

impl<S: BindingSource> BindingSource for TemplateBindingSource<'_, S> {
    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue> {
        if namespace != "grid" {
            return self.item.get(namespace, path);
        }
        match path {
            "label" => s(self.label),
            "h" => Some(BoundValue::Float(if self.size.x != 0.0 {
                f64::from(self.size.y / self.size.x)
            } else {
                1.0
            })),
            "y" => Some(BoundValue::Float(if self.size.y != 0.0 {
                f64::from(self.size.x / self.size.y)
            } else {
                1.0
            })),
            _ => None,
        }
    }
}

/// A [`BindingSource`] for the selected system of the system view
/// (Batocera's `BindingManager::updateBindings(extra, system)`): the
/// `system`, `global` and `settings` namespaces; a `{game:...}` binding is
/// left unresolved.
pub struct SystemBindingSource {
    system: SystemDataRef,
}

impl SystemBindingSource {
    pub fn new(system: SystemDataRef) -> Self {
        Self { system }
    }
}

impl BindingSource for SystemBindingSource {
    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue> {
        match namespace {
            "system" => system_property(&self.system, path),
            "global" => global_property(path),
            "settings" => settings_property(path),
            _ => None,
        }
    }
}

/// The system a game's `{system:...}` bindings read: the system of its
/// source (a collection entry reads its game's system).
fn bindable_system(game: &FileDataRef) -> SystemDataRef {
    game.get_source_file_data().get_system()
}

/// `SystemData::getProperty`, with `a:b` chains (`{game:system:name}`) and
/// an object alone meaning its `name`.
fn system_property(system: &SystemDataRef, path: &str) -> Option<BoundValue> {
    system.get_property(if path.is_empty() { "name" } else { path })
}

fn s(v: impl Into<String>) -> Option<BoundValue> {
    Some(BoundValue::Str(v.into()))
}

fn p(v: impl Into<String>) -> Option<BoundValue> {
    Some(BoundValue::Path(v.into()))
}

fn b(v: bool) -> Option<BoundValue> {
    Some(BoundValue::Bool(v))
}

/// Batocera's `FileData::getProperty(name)`.
pub fn game_property(file: &FileDataRef, path: &str) -> Option<BoundValue> {
    // objects: {game:system:name}, {game:collection:name}
    if let Some((object, rest)) = path.split_once(':') {
        return match object {
            "system" => system_property(&bindable_system(file), rest),
            "collection" => collection_system(file).and_then(|sys| system_property(&sys, rest)),
            _ => None,
        };
    }

    match path {
        "name" => return s(file.get_name()),
        "rom" => return s(file_system_util::get_file_name(file.get_path())),
        "stem" => return s(file_system_util::get_stem(file.get_path())),
        "path" => return p(file.get_path()),
        "image" => return p(file.get_shown_image_path()),
        "thumbnail" => return p(file.get_shown_thumbnail_path()),
        "video" => return p(file.get_video_path()),
        "marquee" => return p(file.get_marquee_path()),
        "favorite" => return b(file.is_favorite()),
        "hidden" => return b(file.is_hidden()),
        "kidGame" => return b(file.metadata.borrow().get_opt("kidgame") == Some("true")),
        // the arcade and controller tables (D34), looked up once per game
        "gunGame" => return b(game_has_trait(file, GameTrait::Lightgun)),
        "wheelGame" => return b(game_has_trait(file, GameTrait::Wheel)),
        "trackballGame" => return b(game_has_trait(file, GameTrait::Trackball)),
        "spinnerGame" => return b(game_has_trait(file, GameTrait::Spinner)),
        "cheevos" => {
            let id = file
                .metadata
                .borrow()
                .get_opt("cheevosId")
                .unwrap_or("")
                .to_owned();
            return b(string_util::to_integer(&id) > 0);
        }
        // a game of the RomM server that is not downloaded
        "remote" => return b(file.is_remote()),
        // Batocera's `getGenre()`: the genres in the UI language
        "genre" => return s(crate::app::genres::display_genre(&file.metadata.borrow())),
        // a pad-to-keyboard file of the game (Batocera installation only:
        // false elsewhere, without a file check)
        "hasKeyboardMapping" => {
            return b(crate::app::keyboard_mapping::game_has_keyboard_mapping(
                file,
            ));
        }
        "systemName" => return s(bindable_system(file).get_full_name()),
        // GameNameFormatter (V4): the decorated name (bindings are only in
        // `batocera` themes); a text has no image, so no region flag
        "fullName" | "fullNameNoFavorite" | "fullNameNoTags" => {
            let formatter = GameNameFormatter::batocera(&file.get_system());
            let (folder_icon, favorite, tags) = match path {
                "fullName" => (true, true, true),
                "fullNameNoFavorite" => (false, false, true),
                _ => (false, false, false),
            };
            return s(formatter.get_display_text(file, folder_icon, favorite, tags));
        }
        "nameShort" => {
            let name = file.get_name();
            let end = name.find(['(', '[']).unwrap_or(name.len());
            return s(&name[..end]);
        }
        "nameExtra" => {
            let name = file.get_name();
            return s(name.find(['(', '[']).map_or("", |i| &name[i..]));
        }
        "collection" => {
            return collection_system(file).map(|sys| BoundValue::Str(sys.get_name().to_owned()));
        }
        "system" => return s(bindable_system(file).get_name()),
        "directory" => return s(directory(file)),
        "type" => {
            return s(match file.get_type() {
                FileType::Folder => "folder",
                FileType::Placeholder => "placeholder",
                FileType::Game => "game",
            });
        }
        "stars" => {
            let rating = meta_data::atof(file.metadata.borrow().get("rating")) as f32;
            let stars = (rating.clamp(0.0, 1.0) * 5.0).round() as usize;
            return s("\u{F005}".repeat(stars));
        }
        "folder" | "isFolder" => return b(file.get_type() == FileType::Folder),
        "virtualfolder" => return b(is_parent_folder_entry(file)),
        "placeHolder" | "isPlaceHolder" | "placeholder" => {
            return b(file.get_type() == FileType::Placeholder);
        }
        "playerCount" | "playercount" => {
            let value = file.metadata.borrow().get("players").to_owned();
            if let Some(i) = value.rfind('+') {
                return s(&value[..i]);
            }
            if let Some(i) = value.rfind('-') {
                return s(&value[i + 1..]);
            }
            return Some(BoundValue::Int(i64::from(
                string_util::to_integer(&value).clamp(1, 9),
            )));
        }
        "hasManual" | "hasmanual" => {
            let md = file.metadata.borrow();
            let (manual, magazine) = (md.get("manual"), md.get("magazine"));
            if settings::get_bool("PreloadMedias") {
                return b(!manual.is_empty() || !magazine.is_empty());
            }
            return b(file_system_util::exists(manual) || file_system_util::exists(magazine));
        }
        "hasSaveState" | "hassavestate" | "savestate" => return b(hooks::has_save_states(file)),
        "releaseyear" | "releaseYear" => {
            let date = file.metadata.borrow().get("releasedate").to_owned();
            if date.is_empty() {
                return s("");
            }
            let t = time_util::string_to_time(&date, time_util::DEFAULT_FORMAT);
            if t == 0 {
                return s("");
            }
            return s(time_util::time_to_string(t, "%Y"));
        }
        _ => {}
    }

    metadata_property(file, path)
}

/// The metadata value of `key`, typed by its declaration.
fn metadata_property(file: &FileData, key: &str) -> Option<BoundValue> {
    let md = file.metadata.borrow();
    let decl = md
        .get_mdd()
        .iter()
        .chain(meta_data::get_extended_mdd())
        .find(|d| d.key == key)?;
    let value = md.get(key);
    Some(match decl.r#type {
        MetaDataType::MdPath => BoundValue::Path(value.to_owned()),
        MetaDataType::MdInt => BoundValue::Int(i64::from(string_util::to_integer(value))),
        MetaDataType::MdRating => BoundValue::Float(meta_data::atof(value)),
        MetaDataType::MdBool => BoundValue::Bool(value == "1" || value == "true"),
        MetaDataType::MdTime | MetaDataType::MdDate => {
            if value.is_empty() || value == "0" {
                BoundValue::Str(String::new())
            } else {
                let t = time_util::string_to_time(value, time_util::DEFAULT_FORMAT);
                let format = if decl.r#type == MetaDataType::MdTime {
                    "%Y%m%dT%H%M%S"
                } else {
                    "%Y%m%d"
                };
                BoundValue::Str(time_util::time_to_string(t, format))
            }
        }
        _ => BoundValue::Str(value.to_owned()),
    })
}

/// `{game:collection}`: the collection the entry is shown in.
fn collection_system(file: &FileDataRef) -> Option<SystemDataRef> {
    let system = file.get_system();
    system.is_collection().then_some(system)
}

/// `{game:directory}`: the breadcrumb of the folder holding the game, when
/// folders are shown.
fn directory(file: &FileDataRef) -> String {
    let system = file.get_system();
    if system.get_folder_view_mode() == "never" {
        return String::new();
    }
    let Some(parent) = file.get_parent() else {
        return String::new();
    };
    if system.get_folder_view_mode() == "having multiple games"
        && parent
            .get_children()
            .iter()
            .filter(|c| c.get_type() == FileType::Game)
            .count()
            == 1
    {
        return String::new();
    }
    if system.is_collection() && Rc::ptr_eq(&parent, system.get_root_folder()) {
        return String::new();
    }
    bread_crumb_path(&parent)
}

/// The `..` entry of a sub-folder (feature V7).
pub fn is_parent_folder_entry(file: &FileData) -> bool {
    file.get_type() == FileType::Placeholder && file.get_path() == ".."
}

/// `FileData::getBreadCrumbPath()`: the names of the folders from the
/// system's root down to `file` (a folder) or to the folder of `file` (a
/// game), joined with `" > "`.
pub fn bread_crumb_path(file: &FileDataRef) -> String {
    let mut paths = Vec::new();
    let bundle = collection_system_manager::get_custom_collections_bundle();

    let mut parent = if file.get_type() == FileType::Game {
        file.get_parent()
    } else {
        Some(file.clone())
    };
    while let Some(folder) = parent {
        let system = folder.get_system();
        if Rc::ptr_eq(&folder, system.get_root_folder()) && !system.is_collection() {
            break;
        }
        if bundle
            .as_ref()
            .is_some_and(|b| b.get_name() == system.get_name())
        {
            break;
        }
        paths.push(folder.get_name());
        parent = folder.get_parent();
    }

    paths.reverse();
    paths.join(" > ")
}

/// Batocera's `GlobalBinding::getProperty`.
fn global_property(name: &str) -> Option<BoundValue> {
    let env = environment();
    match name {
        "help" => b(env.show_help_prompts),
        "clock" => b(env.draw_clock),
        "architecture" => s(env.arch.clone()),
        "cheevos" => b(system_conf::get_bool("global.retroachievements", false)),
        "cheevosUser" => {
            if system_conf::get_bool("global.retroachievements", false) {
                s(system_conf::get("global.retroachievements.username"))
            } else {
                s("")
            }
        }
        // netplay: Batocera's values on a Batocera installation and in
        // plain ES mode, not supported on a MiSTer
        "netplay" => s(if crate::app::file_data::netplay::is_enabled() {
            "true"
        } else {
            "false"
        }),
        "netplay.username" => {
            if crate::app::file_data::netplay::is_enabled() {
                s(system_conf::get("global.netplay.nickname"))
            } else {
                s("")
            }
        }
        "screenWidth" | "width" => Some(BoundValue::Int(i64::from(renderer::get_screen_width()))),
        "screenHeight" | "height" => {
            Some(BoundValue::Int(i64::from(renderer::get_screen_height())))
        }
        "screenRatio" | "ratio" => {
            let (w, h) = (renderer::get_screen_width(), renderer::get_screen_height());
            Some(BoundValue::Float(if h == 0 {
                0.0
            } else {
                f64::from(w) / f64::from(h)
            }))
        }
        "vertical" => b(renderer::get_screen_height() > renderer::get_screen_width()),
        _ => None,
    }
}

/// Batocera's `SettingsBinding::getProperty`: the setting's value
/// (booleans as booleans), without creating a missing setting.
fn settings_property(name: &str) -> Option<BoundValue> {
    let value = environment().setting(name)?;
    Some(match value.as_str() {
        "true" => BoundValue::Bool(true),
        "false" => BoundValue::Bool(false),
        _ => BoundValue::Str(value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    const GAMELIST: &str = "<gameList>\
        <game><path>./Sonic (Europe) [b].nes</path><name>Sonic (Europe) [b]</name>\
        <rating>0.8</rating><releasedate>19910623T000000</releasedate><players>1-4</players>\
        <favorite>true</favorite><playcount>3</playcount><image>./sonic.png</image></game>\
        </gameList>";

    #[test]
    fn game_properties() {
        let env = setup();
        env.write("nes/gamelist.xml", GAMELIST);
        let s = add_system(&env, "nes", &["Sonic (Europe) [b].nes", "sub/b.nes"]);
        let game = s
            .get_root_folder()
            .get_children()
            .iter()
            .find(|c| c.get_type() == FileType::Game)
            .unwrap()
            .clone();
        let src = GameBindingSource::new(Some(game.clone()));
        let get = |path: &str| src.get("game", path);
        let str_ = |v: &str| Some(BoundValue::Str(v.to_owned()));

        assert!(src.has_item());
        assert_eq!(get("name"), str_("Sonic (Europe) [b]"));
        assert_eq!(get("nameShort"), str_("Sonic "));
        assert_eq!(get("nameExtra"), str_("(Europe) [b]"));
        assert_eq!(get("rom"), str_("Sonic (Europe) [b].nes"));
        assert_eq!(get("stem"), str_("Sonic (Europe) [b]"));
        assert_eq!(get("favorite"), Some(BoundValue::Bool(true)));
        assert_eq!(get("type"), str_("game"));
        assert_eq!(get("stars"), str_(&"\u{F005}".repeat(4)));
        assert_eq!(get("playerCount"), str_("4"));
        assert_eq!(get("releaseYear"), str_("1991"));
        assert_eq!(get("playcount"), Some(BoundValue::Int(3)));
        assert_eq!(get("rating"), Some(BoundValue::Float(0.8)));
        assert_eq!(get("releasedate"), str_("19910623"));
        assert!(matches!(get("image"), Some(BoundValue::Path(p)) if p.ends_with("sonic.png")));
        assert_eq!(get("hasSaveState"), Some(BoundValue::Bool(false)));
        assert_eq!(get("nosuchproperty"), None);
        // the system, directly or through the game
        assert_eq!(get("system"), str_("nes"));
        assert_eq!(get("system:fullName"), str_("nes full"));
        assert_eq!(src.get("system", "fullName"), str_("nes full"));
        assert_eq!(get("systemName"), str_("nes full"));
        assert_eq!(get("collection"), None);

        // no game: nothing is bound
        assert!(!GameBindingSource::new(None).has_item());
        assert_eq!(GameBindingSource::new(None).get("game", "name"), None);

        // V4: the decorated names
        let sonic = "Sonic (Europe) [b]";
        assert_eq!(get("fullName"), str_(&format!("\u{F006} {sonic}  ")));
        assert_eq!(get("fullNameNoFavorite"), str_(&format!("{sonic}  ")));
        assert_eq!(get("fullNameNoTags"), str_(&format!("{sonic}  ")));

        // an item template: the `grid` namespace, then the game's
        let t = TemplateBindingSource::new(
            game.clone(),
            "label!",
            crate::core::math::Vec2::new(200.0, 100.0),
        );
        assert_eq!(t.get("grid", "label"), str_("label!"));
        assert_eq!(t.get("grid", "h"), Some(BoundValue::Float(0.5)));
        assert_eq!(t.get("grid", "y"), Some(BoundValue::Float(2.0)));
        assert_eq!(t.get("grid", "x"), None);
        assert_eq!(t.get("game", "name"), str_(sonic));
    }

    #[test]
    fn breadcrumbs() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "sub/deep/e.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let root = s.get_root_folder();
        let sub = root
            .get_children()
            .iter()
            .find(|c| c.get_type() == FileType::Folder)
            .unwrap()
            .clone();
        let deep = sub.get_children()[0].clone();
        let e = deep.get_children()[0].clone();
        assert_eq!(bread_crumb_path(&e), "sub > deep");
        assert_eq!(bread_crumb_path(&deep), "sub > deep");
        assert_eq!(bread_crumb_path(&sub), "sub");
        assert_eq!(bread_crumb_path(root), "");
    }

    #[test]
    fn global_and_settings() {
        let _env = setup();
        let src = GameBindingSource::new(None);
        assert_eq!(src.get("global", "netplay"), s("false"));
        assert!(matches!(
            src.get("global", "width"),
            Some(BoundValue::Int(_))
        ));
        assert_eq!(src.get("global", "nosuch"), None);
        assert_eq!(src.get("nosuch", "x"), None);
    }
}
