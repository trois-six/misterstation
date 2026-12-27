//! Batocera's `GameNameFormatter`: the decorations of a game's name in the
//! game lists (favorite and folder marks, tag icons, region flag, gun /
//! wheel / trackball / spinner, achievements, save state and manual icons,
//! and the value of the sort: `[genre]`, `[year]`, rating stars,
//! `[mm:ss]`...). Re-implemented from Batocera's behavior, never copied.
//!
//! Batocera draws every decoration as a glyph of its fonts. Here the icons
//! are glyphs of the bundled icon font (`:/fonts/icons.ttf`, Font Awesome
//! 4.7), and the region flag is an image (`:/flags/<code>.svg`, from the
//! MIT flag-icons set) the text list draws next to the text at the text's
//! height: [`DisplayName`] carries the text without the flag, and the flag
//! with its place.
//!
//! With a `batocera` theme every decoration applies, with Batocera's
//! defaults. With a RetroPie theme only the decorations Batocera leaves
//! off by default apply, once the user turns them on (`ShowFlags`,
//! `ShowTags`, `ShowSaveStates`, `ShowManualIcon`): the ones on by default
//! (the favorite star, the folder icon, the two trailing spaces, the gun /
//! wheel / trackball / spinner and achievement icons, the sort's value,
//! the system's place, tag icons before the name) would change the game
//! list of a RetroPie theme, which keeps ES's names (see
//! `docs/porting/batocera-views.md`).
//!
//! Cost: one formatter (a few setting reads) per list populate, then per
//! entry a few string concatenations; the icons and flags that are off
//! cost nothing, the gun / wheel lookups are cached per game, the region of
//! a game is detected once and only with flags on. With a RetroPie theme
//! and the opt-in decorations off, [`GameNameFormatter::for_list`] gives no
//! formatter: the list takes ES's names as they are.

use crate::app::file_data::{FileData, FileDataRef, FileType, ShowFilenamesMemo, versions};
use crate::app::file_sorts::sort_id;
use crate::app::file_tag;
use crate::app::lang_parser;
use crate::app::meta_data;
use crate::app::system_data::SystemData;
use crate::app::views::folder_options;
use crate::core::locale::tr;
use crate::core::settings;
use crate::core::system_conf;
use crate::core::utils::string_util;

use super::hooks;
use super::name_tags::NameTags;

/// `FOLDERICON`.
pub const FOLDER_ICON: &str = "\u{F07C} ";
/// `FAVORITEICON`.
pub const FAVORITE_ICON: &str = "\u{F006} ";

const CHEEVOS_ICON: &str = "\u{F091}";
const SAVESTATE_ICON: &str = "\u{F0C7}";
const MANUAL_ICON: &str = "\u{F02D}";
/// The entry of a game with several versions (copies).
const VERSIONS_ICON: &str = "\u{F0C5}";
/// A game of the RomM server that is not downloaded.
const REMOTE_ICON: &str = "\u{F0C2}";

const GUN_ICON: &str = "\u{F05B}";
const WHEEL_ICON: &str = "\u{F1B9}";
const TRACKBALL_ICON: &str = "\u{F111}";
const SPINNER_ICON: &str = "\u{F10C}";

const RATING_STAR: &str = "\u{F005}";
const SEPARATOR_BEFORE: &str = "[";
const SEPARATOR_AFTER: &str = "] ";

/// The flags Batocera's fonts have (`langFlag`), by `LangInfo::getFlag`
/// code. The files keep Batocera's codes: `uk` is the United Kingdom's
/// flag (`gb` in flag-icons), `sw` Sweden's (`se`), `wr` (world) the
/// United Nations' (`un`).
const REGION_FLAG_CODES: [&str; 22] = [
    "au", "br", "ca", "ch", "de", "es", "eu", "fr", "gr", "in", "it", "jp", "kr", "nl", "no", "pt",
    "ru", "sw", "uk", "us", "wr", "pl",
];

/// The images of the flags, in `REGION_FLAG_CODES` order: what a text
/// list draws for a flag index (`EntryIcon`).
pub const REGION_FLAG_PATHS: [&str; 22] = [
    ":/flags/au.svg",
    ":/flags/br.svg",
    ":/flags/ca.svg",
    ":/flags/ch.svg",
    ":/flags/de.svg",
    ":/flags/es.svg",
    ":/flags/eu.svg",
    ":/flags/fr.svg",
    ":/flags/gr.svg",
    ":/flags/in.svg",
    ":/flags/it.svg",
    ":/flags/jp.svg",
    ":/flags/kr.svg",
    ":/flags/nl.svg",
    ":/flags/no.svg",
    ":/flags/pt.svg",
    ":/flags/ru.svg",
    ":/flags/sw.svg",
    ":/flags/uk.svg",
    ":/flags/us.svg",
    ":/flags/wr.svg",
    ":/flags/pl.svg",
];

/// The index of a flag code in [`REGION_FLAG_PATHS`], `None` for a code
/// Batocera has no flag for.
pub fn region_flag_index(code: &str) -> Option<u8> {
    REGION_FLAG_CODES
        .iter()
        .position(|c| *c == code)
        .map(|i| i as u8)
}

/// `getLangFlag(lang)`: the image of a flag code, `None` for a code
/// Batocera has no flag for.
#[cfg(test)]
pub fn region_flag_path(code: &str) -> Option<&'static str> {
    region_flag_index(code).map(|i| REGION_FLAG_PATHS[usize::from(i)])
}

/// The flag of `file`'s languages and region (detected from its file name
/// when its metadata has none), as an index of [`REGION_FLAG_PATHS`].
pub fn file_region_flag(file: &FileData) -> Option<u8> {
    file.detect_language_and_region(false);
    let md = file.metadata.borrow();
    region_flag_index(&lang_parser::get_flag(md.get("lang"), md.get("region")))
}

/// The badges of a version in the list of a game's versions (Batocera's
/// `getVersionBadges`): favorite, language or region, save states,
/// achievements. The flag is its code (`US`, `JP`): the menus' text has no
/// images.
pub fn version_badges(file: &FileDataRef) -> String {
    let mut badges = Vec::new();
    if file.is_favorite() {
        badges.push(FAVORITE_ICON.trim_end().to_owned());
    }
    if let Some(flag) = file_region_flag(file) {
        badges.push(string_util::to_upper(REGION_FLAG_CODES[usize::from(flag)]));
    }
    if hooks::has_save_states(file) {
        badges.push(SAVESTATE_ICON.to_owned());
    }
    if file.has_cheevos() {
        badges.push(CHEEVOS_ICON.to_owned());
    }
    badges.join("  ")
}

/// Where a name's region flag goes (`ShowFlags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagPlace {
    /// `1`: before everything.
    Before,
    /// `2`: after the name and its icons.
    After,
}

/// A region flag of a name: its image (an index of
/// [`REGION_FLAG_PATHS`]) and its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionFlag {
    pub index: u8,
    pub place: FlagPlace,
}

impl RegionFlag {
    /// The flag's image.
    #[cfg(test)]
    pub fn path(&self) -> &'static str {
        REGION_FLAG_PATHS[usize::from(self.index)]
    }
}

/// A decorated name: Batocera's text without the flag glyph, and the flag
/// image drawn at the glyph's place (the text keeps the spaces around it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayName {
    pub text: String,
    pub flag: Option<RegionFlag>,
}

/// `valueOrDefault(value, defaultValue = _("Unknown"))`.
fn value_or_default(value: &str, default_value: &str) -> String {
    if value.is_empty() {
        return default_value.to_owned();
    }
    value.to_owned()
}

/// The first `n` bytes of `s` (`substr(0, n)`), moved to a character
/// boundary.
fn prefix(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut end = n;
    while !s.is_char_boundary(end) {
        end += 1;
    }
    &s[..end]
}

/// The plain name of an entry: a collection entry's name without ES's
/// ` [SYSTEM]` suffix (the formatter places the system itself).
fn plain_name(fd: &FileDataRef, names: &ShowFilenamesMemo, show_parenthesis: bool) -> String {
    if !fd.is_collection_file_data() {
        return fd.get_name_with(names);
    }
    let source_name = fd.get_source_file_data().get_name_with(names);
    if show_parenthesis {
        source_name
    } else {
        string_util::remove_parenthesis(&source_name)
    }
}

/// `class GameNameFormatter`.
#[derive(Debug, Clone)]
pub struct GameNameFormatter {
    /// Batocera's decorations (a `batocera` theme); else (a RetroPie theme)
    /// only the ones Batocera leaves off by default, when turned on.
    batocera: bool,
    sort_id: u32,
    show_cheevos_icon: bool,
    show_favorite_icon: bool,

    show_system_name: bool,
    show_year: bool,
    show_system_first: bool,
    show_system_after_year: bool,
    show_game_time: bool,

    show_manual_icon: bool,
    show_versions_icon: bool,
    show_save_states: bool,

    show_gun_icon: bool,
    show_wheel_icon: bool,
    show_trackball_icon: bool,
    show_spinner_icon: bool,

    show_flags: i32,
    show_tags: i32,

    /// Not in Batocera (performance): `CollectionsShowParenthesisData`,
    /// and the `ShowFilenames` of the entries' systems, read once per
    /// formatter (a list's populate) instead of once per entry.
    collections_show_parenthesis: bool,
    names: ShowFilenamesMemo,

    /// Degauss's GAME NAME DISPLAY of the list's folder.
    tags_shown: NameTags,
}

impl GameNameFormatter {
    /// `GameNameFormatter(system)`, in the dialect of the system's theme.
    pub fn new(system: &SystemData) -> Self {
        Self::with_dialect(system, system.get_theme().is_batocera())
    }

    /// `GameNameFormatter(system)` with every Batocera decoration: what a
    /// `batocera` theme's bindings (`fullName`...) show, whatever the
    /// bound game's system.
    pub fn batocera(system: &SystemData) -> Self {
        Self::with_dialect(system, true)
    }

    /// `GameNameFormatter(system)` for the list of `folder` (its GAME NAME
    /// DISPLAY).
    pub fn for_folder(system: &SystemData, folder: &FileData) -> Self {
        Self {
            tags_shown: folder_options::name_tags(folder),
            ..Self::new(system)
        }
    }

    /// The formatter of the names of `system`'s list of `folder`, `None`
    /// when it would change no name (a RetroPie theme with the opt-in
    /// decorations off and the full names): the list then takes ES's names
    /// as they are, at no cost per entry.
    pub fn for_list(system: &SystemData, folder: &FileData) -> Option<Self> {
        let formatter = Self::for_folder(system, folder);
        (formatter.batocera
            || formatter.has_opt_in_decorations()
            || formatter.tags_shown != NameTags::Full)
            .then_some(formatter)
    }

    /// Whether the names get Batocera's decorations (a `batocera` theme):
    /// the favorite mark is then in the name, instead of ES's heart.
    pub fn is_batocera(&self) -> bool {
        self.batocera
    }

    /// Whether a decoration Batocera leaves off by default is on.
    fn has_opt_in_decorations(&self) -> bool {
        matches!(self.show_flags, 1 | 2)
            || matches!(self.show_tags, 0 | 1)
            || self.show_save_states
            || self.show_manual_icon
            || self.show_versions_icon
            // (the cloud says which games have to be downloaded first)
            || crate::app::romm::library::is_active()
    }

    /// `GameNameFormatter(system)`: Batocera's decorations with `batocera`,
    /// else only the opt-in ones.
    fn with_dialect(system: &SystemData, batocera: bool) -> Self {
        use sort_id::*;
        let sort = crate::app::file_sorts::get_system_sort_id(system.get_name());
        let name = system.get_name();

        // Batocera bug fixed: Batocera lists RELEASEDATE_ASCENDING twice and
        // never RELEASEDATE_DESCENDING, so the descending release date sort
        // was the only date sort without the year
        let show_year = batocera
            && matches!(
                sort,
                RELEASEDATE_ASCENDING
                    | RELEASEDATE_DESCENDING
                    | SYSTEM_RELEASEDATE_ASCENDING
                    | SYSTEM_RELEASEDATE_DESCENDING
                    | RELEASEDATE_SYSTEM_ASCENDING
                    | RELEASEDATE_SYSTEM_DESCENDING
            );

        let show_system_first = batocera
            && matches!(
                sort,
                SYSTEM_ASCENDING
                    | SYSTEM_DESCENDING
                    | SYSTEM_RELEASEDATE_ASCENDING
                    | SYSTEM_RELEASEDATE_DESCENDING
                    | RELEASEDATE_SYSTEM_ASCENDING
                    | RELEASEDATE_SYSTEM_DESCENDING
            );

        let show_system_after_year = batocera
            && matches!(
                sort,
                RELEASEDATE_SYSTEM_ASCENDING | RELEASEDATE_SYSTEM_DESCENDING
            );

        let show_game_time = batocera && matches!(sort, GAMETIME_ASCENDING | GAMETIME_DESCENDING);

        // a RetroPie theme keeps ES's ` [SYSTEM]` suffix of collection names
        let mut show_system_name = batocera
            && (!system.is_game_system() || system.is_collection())
            && settings::get_bool("CollectionShowSystemInfo");

        if show_system_name && !system.is_game_system() && system.get_folder_view_mode() != "never"
        {
            show_system_name = false;
        }

        // Batocera's default (an empty `ShowTags`: before the name) is on:
        // with a RetroPie theme the tags show only when set by hand
        let show_tags = if batocera {
            system.get_show_tags()
        } else {
            let tags = system_conf::system_string_setting(name, "ShowTags");
            match tags.trim() {
                "" | "auto" => 2,
                tags => crate::core::utils::c_num::atoi(tags),
            }
        };

        Self {
            batocera,
            sort_id: sort,
            show_cheevos_icon: batocera
                && system.get_show_cheevos_icon()
                && system.get_bool_setting("ShowCheevosIcon"),
            show_favorite_icon: batocera && system.get_show_favorites_icon(),

            show_system_name,
            show_year,
            show_system_first,
            show_system_after_year,
            show_game_time,

            show_manual_icon: system.get_bool_setting("ShowManualIcon"),
            // (off unless games are grouped: not a RetroPie list as it was)
            show_versions_icon: versions::enabled() && system.get_bool_setting(versions::ICON),
            show_save_states: system.get_bool_setting("ShowSaveStates"),

            show_gun_icon: batocera
                && name != "lightgun"
                && system.get_bool_setting("ShowGunIconOnGames"),
            show_wheel_icon: batocera
                && name != "wheel"
                && system.get_bool_setting("ShowWheelIconOnGames"),
            show_trackball_icon: batocera
                && name != "trackball"
                && system.get_bool_setting("ShowTrackballIconOnGames"),
            show_spinner_icon: batocera
                && name != "spinner"
                && system.get_bool_setting("ShowSpinnerIconOnGames"),

            show_flags: system.get_show_flags(),
            show_tags,

            collections_show_parenthesis: settings::get_bool("CollectionsShowParenthesisData"),
            names: ShowFilenamesMemo::default(),
            tags_shown: NameTags::Full,
        }
    }

    /// Degauss's GAME NAME DISPLAY: `name` with the tags the list shows
    /// (ES's ` [SYSTEM]` suffix of a collection entry is not one).
    fn shorten(&self, fd: &FileDataRef, name: String) -> String {
        if self.tags_shown == NameTags::Full {
            return name;
        }
        if !self.batocera && fd.is_collection_file_data() {
            let system = string_util::to_upper(&fd.get_system_name());
            if let Some(title) = name
                .strip_suffix(']')
                .and_then(|n| n.strip_suffix(system.as_str()))
                .and_then(|n| n.strip_suffix(" ["))
            {
                return format!("{} [{system}]", self.tags_shown.apply(title));
            }
        }
        self.tags_shown.apply(&name).into_owned()
    }

    /// `getDisplayName(fd)` with every decoration.
    pub fn get_display_name(&self, fd: &FileDataRef) -> DisplayName {
        self.get_display_name_ex(fd, true, true, true)
    }

    /// The text of [`get_display_name_ex`](Self::get_display_name_ex),
    /// without the flag (the theme bindings: a text has no image).
    pub fn get_display_text(
        &self,
        fd: &FileDataRef,
        show_folder_icon: bool,
        favorite_icon: bool,
        tag_icons: bool,
    ) -> String {
        self.get_display_name_ex(fd, show_folder_icon, favorite_icon, tag_icons)
            .text
    }

    /// `getDisplayName(fd, showFolderIcon, favoriteIcon, tagIcons)`.
    pub fn get_display_name_ex(
        &self,
        fd: &FileDataRef,
        show_folder_icon: bool,
        favorite_icon: bool,
        tag_icons: bool,
    ) -> DisplayName {
        use sort_id::*;
        // a RetroPie theme keeps ES's name (with its ` [SYSTEM]` suffix in
        // collections)
        let mut name = if self.batocera {
            plain_name(fd, &self.names, self.collections_show_parenthesis)
        } else {
            fd.get_name_with(&self.names)
        };
        name = self.shorten(fd, name);
        let source = fd.get_source_file_data();
        let source_md = || source.metadata.borrow();

        let mut show_system_name_by_file = fd.get_type() == FileType::Game
            || fd
                .get_parent()
                .is_none_or(|p| p.get_name() != "collections");
        if show_system_name_by_file && !fd.get_system().is_game_system() {
            show_system_name_by_file = false;
        }

        if self.batocera
            && self.sort_id != FILENAME_ASCENDING
            && self.sort_id != FILENAME_DESCENDING
        {
            let before = |value: String| format!("{SEPARATOR_BEFORE}{value}{SEPARATOR_AFTER}");
            match self.sort_id {
                GENRE_ASCENDING | GENRE_DESCENDING => {
                    let genre = value_or_default(source_md().get("genre"), tr("Unknown"));
                    name = before(genre) + &name;
                }
                TIMESPLAYED_ASCENDING | TIMESPLAYED_DESCENDING => {
                    let count = value_or_default(source_md().get("playcount"), "0");
                    name = before(count) + &name;
                }
                DEVELOPER_ASCENDING | DEVELOPER_DESCENDING => {
                    let developer = value_or_default(source_md().get("developer"), tr("Unknown"));
                    name = before(developer) + &name;
                }
                PUBLISHER_ASCENDING | PUBLISHER_DESCENDING => {
                    let publisher = value_or_default(source_md().get("publisher"), tr("Unknown"));
                    name = before(publisher) + &name;
                }
                NUMBERPLAYERS_ASCENDING | NUMBERPLAYERS_DESCENDING => {
                    let players = value_or_default(source_md().get("players"), "1");
                    name = before(players) + &name;
                }
                RATING_ASCENDING | RATING_DESCENDING => {
                    let rating = meta_data::atof(source_md().get("rating")) as f32;
                    let stars = (rating.clamp(0.0, 1.0) * 5.0).round() as usize;
                    name = name + " " + &RATING_STAR.repeat(stars);
                }
                _ => {}
            }
        }

        if self.show_year {
            if show_system_name_by_file && self.show_system_name && self.show_system_after_year {
                name = format!(
                    "{SEPARATOR_BEFORE}{}{SEPARATOR_AFTER}{name}",
                    source.get_system_name()
                );
            }

            let year = {
                let md = fd.metadata.borrow();
                string_util::to_integer(prefix(md.get("releasedate"), 4))
            };
            name = if (1000..9999).contains(&year) {
                format!("{SEPARATOR_BEFORE}{year}{SEPARATOR_AFTER}{name}")
            } else {
                format!("{SEPARATOR_BEFORE}????{SEPARATOR_AFTER}{name}")
            };
        }

        if self.show_game_time {
            let seconds = i64::from(crate::core::utils::c_num::atoi(
                fd.metadata.borrow().get("gametime"),
            ));
            if seconds > 0 {
                // Batocera bug fixed: Batocera takes the hours modulo 24, so
                // 25 hours of play showed as one hour
                let h = seconds / 3600;
                let m = (seconds / 60) % 60;
                let s = seconds % 60;

                let time_text = if h > 0 {
                    format!("{h:02}:{m:02}:{s:02}")
                } else {
                    format!("{m:02}:{s:02}")
                };

                name = name + " [" + &time_text + "]";
            }
        }

        if show_system_name_by_file && self.show_system_name && !self.show_system_after_year {
            if self.show_system_first {
                name = format!(
                    "{SEPARATOR_BEFORE}{}{SEPARATOR_AFTER}{name}",
                    source.get_system_name()
                );
            } else {
                name = name + " [" + &source.get_system_name() + "]";
            }
        }

        // the flag glyph is drawn as an image: the text keeps its spaces
        // (with a RetroPie theme, only around a flag: a name without
        // decorations stays ES's)
        let flag_of = |place| file_region_flag(fd).map(|index| RegionFlag { index, place });
        let mut flag = None;
        let mut lang = "";
        if self.show_flags == 1 {
            flag = flag_of(FlagPlace::Before);
            if self.batocera || flag.is_some() {
                lang = " ";
            }
        }

        let mut before: Vec<&str> = Vec::new();
        let mut after: Vec<&str> = Vec::new();

        // before the name: a game with versions is known before its launch
        if self.show_versions_icon && fd.has_versions() {
            before.push(VERSIONS_ICON);
        }

        if tag_icons && (self.show_tags == 0 || self.show_tags == 1) {
            let tags = source_md().get("tags").to_owned();
            for tag in file_tag::get_display_icons(&tags) {
                if self.show_tags == 0 {
                    before.push(tag);
                } else {
                    after.push(tag);
                }
            }
        }

        if self.show_gun_icon && source.is_lightgun_game() {
            after.push(GUN_ICON);
        }

        if self.show_wheel_icon && source.is_wheel_game() {
            after.push(WHEEL_ICON);
        }

        if self.show_trackball_icon && source.is_trackball_game() {
            after.push(TRACKBALL_ICON);
        }

        if self.show_spinner_icon && source.is_spinner_game() {
            after.push(SPINNER_ICON);
        }

        if self.show_cheevos_icon && fd.has_cheevos() {
            after.push(CHEEVOS_ICON);
        }

        if self.show_save_states && hooks::has_save_states(fd) {
            after.push(SAVESTATE_ICON);
        }

        let manual = self.show_manual_icon && {
            let md = fd.metadata.borrow();
            !md.get("manual").is_empty() || !md.get("magazine").is_empty()
        };
        if manual {
            after.push(MANUAL_ICON);
        }

        if source.is_remote() {
            after.push(REMOTE_ICON);
        }

        if self.show_flags == 2 {
            flag = flag_of(FlagPlace::After);
            if self.batocera || flag.is_some() {
                after.push("");
            }
        }

        // Batocera's two trailing spaces; with a RetroPie theme only before
        // icons or a flag
        let lang_after = if self.batocera || !after.is_empty() {
            String::from("  ") + &after.join(" ")
        } else {
            String::new()
        };

        if !before.is_empty() {
            name = before.join(" ") + " " + &name;
        }

        let text = if favorite_icon && self.show_favorite_icon && fd.is_favorite() {
            format!("{lang}{FAVORITE_ICON}{name}{lang_after}")
        } else if fd.get_type() == FileType::Folder {
            // a folder has no flag
            flag = None;
            if show_folder_icon && self.batocera {
                format!("{FOLDER_ICON}{name}")
            } else {
                name
            }
        } else {
            format!("{lang}{name}{lang_after}")
        };

        DisplayName { text, flag }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;
    use crate::core::system_conf;

    const BATOCERA_THEME: &str = "<theme><formatVersion>7</formatVersion>\
        <view name=\"basic\"><textlist name=\"gamelist\"/></view></theme>";

    fn names(system: &crate::app::system_data::SystemDataRef) -> Vec<DisplayName> {
        let f = GameNameFormatter::new(system);
        system
            .get_root_folder()
            .get_children_list_to_display()
            .iter()
            .map(|g| f.get_display_name(g))
            .collect()
    }

    fn texts(system: &crate::app::system_data::SystemDataRef) -> Vec<String> {
        names(system).into_iter().map(|n| n.text).collect()
    }

    #[test]
    fn region_flag_paths() {
        assert_eq!(region_flag_path("us"), Some(":/flags/us.svg"));
        assert_eq!(region_flag_path("uk"), Some(":/flags/uk.svg"));
        assert_eq!(region_flag_path("zh"), None);
        assert_eq!(region_flag_path(""), None);
        // every flag has its file
        let root = env!("CARGO_MANIFEST_DIR");
        for path in REGION_FLAG_PATHS {
            let file = format!("{root}/resources/{}", &path[2..]);
            assert!(std::path::Path::new(&file).is_file(), "{file}");
        }
    }

    #[test]
    fn favorites_folders_and_trailing_spaces() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <favorite>true</favorite></game></gameList>",
        );
        env.write("nes/theme.xml", BATOCERA_THEME);
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        assert_eq!(
            texts(&s),
            [
                "\u{F006} Alpha  ".to_owned(),
                "b  ".to_owned(),
                "\u{F07C} sub".to_owned()
            ]
        );
        let f = GameNameFormatter::new(&s);
        let a = s.get_root_folder().get_children()[0].clone();
        let sub = s.get_root_folder().get_children()[2].clone();
        assert_eq!(f.get_display_text(&a, false, false, false), "Alpha  ");
        assert_eq!(f.get_display_text(&sub, false, false, false), "sub");
        // no favorite mark in the favorites collection
        let favorites = add_system(&env, "favorites", &[]);
        assert!(!GameNameFormatter::new(&favorites).show_favorite_icon);
    }

    #[test]
    fn sort_annotations() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name><genre>Shooter</genre>\
             <rating>0.6</rating><releasedate>19900102T000000</releasedate>\
             <players>2</players><gametime>90061</gametime></game>\
             <game><path>./b.nes</path><name>Beta</name></game></gameList>",
        );
        env.write("nes/theme.xml", BATOCERA_THEME);
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let sorted = |id: u32| {
            crate::app::file_sorts::set_system_sort_id("nes", id);
            texts(&s)
        };
        // ES's metadata default ("unknown") is a value: no "Unknown"
        assert_eq!(
            sorted(sort_id::GENRE_ASCENDING),
            ["[Shooter] Alpha  ", "[unknown] Beta  "]
        );
        assert_eq!(
            sorted(sort_id::NUMBERPLAYERS_DESCENDING),
            ["[2] Alpha  ", "[1] Beta  "]
        );
        assert_eq!(
            sorted(sort_id::TIMESPLAYED_ASCENDING),
            ["[0] Alpha  ", "[0] Beta  "]
        );
        assert_eq!(
            sorted(sort_id::RATING_ASCENDING),
            ["Alpha \u{F005}\u{F005}\u{F005}  ", "Beta   "]
        );
        // both release date orders show the year (Batocera bug fixed)
        let years = ["[1990] Alpha  ", "[????] Beta  "];
        assert_eq!(sorted(sort_id::RELEASEDATE_ASCENDING), years);
        assert_eq!(sorted(sort_id::RELEASEDATE_DESCENDING), years);
        // 25 h 1 min 1 s (Batocera bug fixed: not 01:01:01)
        assert_eq!(
            sorted(sort_id::GAMETIME_DESCENDING),
            ["Alpha [25:01:01]  ", "Beta  "]
        );
        assert_eq!(sorted(sort_id::FILENAME_ASCENDING), ["Alpha  ", "Beta  "]);
        crate::app::file_sorts::set_system_sort_id("nes", 0);
    }

    #[test]
    fn flags_tags_and_icons() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name><lang>jp</lang>\
             <region>jp</region><tags>FINISHED</tags><manual>./m.pdf</manual></game>\
             <game><path>./b.nes</path><name>Beta</name><lang>zh</lang></game></gameList>",
        );
        env.write("nes/theme.xml", BATOCERA_THEME);
        let s = add_system(&env, "nes", &["a.nes", "b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let finished = file_tag::get_display_icons("FINISHED")[0];

        // defaults: tags before the name, no flag, no manual icon
        let n = names(&s);
        assert_eq!(n[0].text, format!("{finished} Alpha  "));
        assert_eq!(n[0].flag, None);

        // flags before: a leading space where the flag goes
        settings::set_string("ShowFlags", "1");
        settings::set_string("ShowTags", "1");
        settings::set_bool("ShowManualIcon", true);
        let n = names(&s);
        assert_eq!(n[0].text, format!(" Alpha  {finished} {MANUAL_ICON}"));
        assert_eq!(
            n[0].flag,
            Some(RegionFlag {
                index: region_flag_index("jp").unwrap(),
                place: FlagPlace::Before
            })
        );
        // a language without a flag: the space, no image
        assert_eq!(n[1].text, " Beta  ");
        assert_eq!(n[1].flag, None);

        // flags after, per system; tags off
        system_conf::set("nes.ShowFlags", "2");
        settings::set_string("ShowTags", "2");
        let n = names(&s);
        assert_eq!(n[0].text, format!("Alpha  {MANUAL_ICON} "));
        assert_eq!(n[0].flag.unwrap().place, FlagPlace::After);
        assert_eq!(n[0].flag.unwrap().path(), ":/flags/jp.svg");
        // Batocera's empty flag glyph: no extra space
        assert_eq!(n[1].text, "Beta  ");

        system_conf::set("nes.ShowFlags", "");
        settings::set_string("ShowFlags", "");
        settings::set_string("ShowTags", "");
        settings::set_bool("ShowManualIcon", false);
    }

    #[test]
    fn batocera_themes_get_every_decoration() {
        let env = setup();
        env.write("nes/theme.xml", BATOCERA_THEME);
        let bato = add_system(&env, "nes", &["a.nes"]);
        let plain = add_system(&env, "snes", &["a.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let f = GameNameFormatter::for_list(&bato, bato.get_root_folder())
            .expect("a batocera theme decorates");
        assert!(f.is_batocera());
        // Batocera's defaults: favorite star, gun / wheel / trackball /
        // spinner icons, tags before the name
        assert!(f.show_favorite_icon);
        assert!(f.show_gun_icon && f.show_wheel_icon);
        assert!(f.show_trackball_icon && f.show_spinner_icon);
        assert_eq!(f.show_tags, 0);
        // a RetroPie theme with the defaults: no formatter, ES's names
        assert!(GameNameFormatter::for_list(&plain, plain.get_root_folder()).is_none());
    }

    #[test]
    fn retropie_themes_keep_es_names_by_default() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <favorite>true</favorite><genre>Shooter</genre><lang>jp</lang>\
             <tags>FINISHED</tags><manual>./m.pdf</manual></game></gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let f = GameNameFormatter::new(&s);
        assert!(!f.is_batocera());
        // what Batocera turns on by default stays off
        assert!(!f.show_favorite_icon && !f.show_cheevos_icon);
        assert!(!f.show_gun_icon && !f.show_wheel_icon);
        assert!(!f.show_trackball_icon && !f.show_spinner_icon);
        assert!(!f.show_system_name);
        assert!(!f.has_opt_in_decorations());
        assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());
        // no star, no folder icon, no trailing spaces, no tags
        assert_eq!(texts(&s), ["Alpha", "b", "sub"]);
        // nor the sort's value
        crate::app::file_sorts::set_system_sort_id("nes", sort_id::GENRE_ASCENDING);
        assert_eq!(texts(&s), ["Alpha", "b", "sub"]);
        crate::app::file_sorts::set_system_sort_id("nes", sort_id::RELEASEDATE_ASCENDING);
        assert_eq!(texts(&s), ["Alpha", "b", "sub"]);
        crate::app::file_sorts::set_system_sort_id("nes", 0);
        // Batocera's "BEFORE NAME" default (`auto`) is not a choice
        settings::set_string("ShowTags", "auto");
        assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());
        // the rows of what Batocera turns on change nothing
        system_conf::set("nes.ShowGunIconOnGames", "1");
        system_conf::set("nes.ShowCheevosIcon", "1");
        assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());
        system_conf::set("nes.ShowGunIconOnGames", "");
        system_conf::set("nes.ShowCheevosIcon", "");
        settings::set_string("ShowTags", "");
    }

    #[test]
    fn retropie_themes_take_the_opt_in_decorations() {
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><name>Alpha</name>\
             <favorite>true</favorite><lang>jp</lang><region>jp</region>\
             <tags>FINISHED</tags><manual>./m.pdf</manual></game>\
             <game><path>./b.nes</path><name>Beta</name><lang>zh</lang></game>\
             </gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "sub/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let finished = file_tag::get_display_icons("FINISHED")[0];
        let jp = region_flag_index("jp").unwrap();

        // the region flag before the name: the space only with a flag
        settings::set_string("ShowFlags", "1");
        let f = GameNameFormatter::for_list(&s, s.get_root_folder()).expect("flags on");
        assert!(!f.is_batocera());
        let n = names(&s);
        assert_eq!(n[0].text, " Alpha");
        assert_eq!(
            n[0].flag,
            Some(RegionFlag {
                index: jp,
                place: FlagPlace::Before
            })
        );
        assert_eq!((n[1].text.as_str(), n[1].flag), ("Beta", None));
        assert_eq!((n[2].text.as_str(), n[2].flag), ("sub", None));

        // after the name, per system; the manual icon
        system_conf::set("nes.ShowFlags", "2");
        settings::set_bool("ShowManualIcon", true);
        let n = names(&s);
        assert_eq!(n[0].text, format!("Alpha  {MANUAL_ICON} "));
        assert_eq!(n[0].flag.unwrap().place, FlagPlace::After);
        assert_eq!(n[1].text, "Beta");
        assert_eq!(n[2].text, "sub");
        system_conf::set("nes.ShowFlags", "");
        settings::set_string("ShowFlags", "");

        // tags, set by hand: before ("0", the per-system BEFORE NAME) or
        // after the name
        settings::set_bool("ShowManualIcon", false);
        system_conf::set("nes.ShowTags", "0");
        assert_eq!(
            texts(&s),
            [format!("{finished} Alpha"), "Beta".into(), "sub".into()]
        );
        settings::set_string("ShowTags", "1");
        system_conf::set("nes.ShowTags", "");
        assert_eq!(
            texts(&s),
            [format!("Alpha  {finished}"), "Beta".into(), "sub".into()]
        );
        settings::set_string("ShowTags", "2");
        assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_none());
        settings::set_string("ShowTags", "");

        // the save state icon is an opt-in decoration
        settings::set_bool("ShowSaveStates", true);
        assert!(GameNameFormatter::for_list(&s, s.get_root_folder()).is_some());
        assert_eq!(texts(&s), ["Alpha", "Beta", "sub"]);
        settings::set_bool("ShowSaveStates", false);
    }

    /// The icon of a game with several versions, on by default but only
    /// with the versions grouped: a RetroPie list is ES's otherwise.
    #[test]
    fn versions_icon() {
        let env = setup();
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let root = s.get_root_folder();
        let games = root.get_children().clone();
        games[1]
            .metadata
            .borrow_mut()
            .set(versions::PARENT_KEY, games[0].get_path());
        let icon = |i: usize| {
            GameNameFormatter::for_list(&s, root)
                .map(|f| f.get_display_name(&games[i]).text.contains(VERSIONS_ICON))
        };
        assert_eq!(icon(0), None);
        settings::set_bool(versions::GROUP, true);
        assert_eq!(
            [icon(0), icon(1), icon(2)],
            [Some(true), Some(false), Some(false)]
        );
        settings::set_bool(versions::ICON, false);
        assert_eq!(icon(0), None);

        // the badges of the list of versions
        games[0].metadata.borrow_mut().set("favorite", "true");
        games[0].metadata.borrow_mut().set("region", "jp");
        let badges = version_badges(&games[0]);
        assert!(badges.contains(FAVORITE_ICON.trim_end()), "{badges}");
        assert!(badges.ends_with("JP"), "{badges}");
        // (a file name telling nothing is American, as in the lists)
        assert_eq!(version_badges(&games[2]), "US");
    }
}
