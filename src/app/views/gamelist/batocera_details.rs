//! Batocera's additions to the detailed, video and grid views' info panel
//! (re-implemented from Batocera's `DetailedContainer`, never copied):
//!
//! * V12: the new `md_*` elements of a Batocera theme: media images with
//!   fallbacks (`md_fanart`, `md_wheel`, `md_boxart`... and their `_only`
//!   forms), the region flag (`md_flag`), images shown by a game property
//!   (`md_kidgame` / `md_notkidgame`, `md_favorite`, `md_hidden`,
//!   `md_manual`, `md_map`, `md_savestate`, `md_cheevos`...), the
//!   game time and favorite texts (`md_gametime`, `md_favorite` text and
//!   their `md_lbl_*` labels);
//! * V10: per-game theme files (`gameextras` element: `<rom>.xml`,
//!   `<crc32>.xml`, `<rom>/theme.xml`, `<crc32>/theme.xml` in its folder);
//! * V9: the folder preview ("This folder contains N games, including:"
//!   and the image of its first game with one) when a folder has no
//!   description.
//!
//! Free when unused: [`BatoceraDetails::from_theme`] returns `None` for a
//! RetroPie theme, and only the elements the theme defines get a
//! component; the per-game theme lookup runs only when the theme has a
//! `gameextras` element (up to 4 cached `exists` per cursor change).

use std::cell::RefCell;
use std::rc::Rc;

use super::game_binding::GameBindingSource;
use super::hooks;
use super::i_game_list_view::add_child;
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::file_filter_index::{GameTrait, game_has_trait};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::video_component::SnapshotSource;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::locale::{n_, tr};
use crate::core::math::Vec2;
use crate::core::theme_data::{ThemeData, theme_flags};
use crate::core::utils::file_system_util;
use crate::core::{settings, system_conf};

/// The media images with their fallbacks, in Batocera's order: the first
/// existing path is shown. `marquee` is the game's marquee (local art
/// included).
const MD_IMAGES: [(&str, &[&str]); 18] = [
    // Metadata that can be substituted if not found
    ("md_marquee", &["marquee", "wheel"]),
    ("md_fanart", &["fanart", "titleshot", "image"]),
    ("md_titleshot", &["titleshot", "image"]),
    ("md_boxart", &["boxart", "thumbnail"]),
    ("md_wheel", &["wheel", "marquee"]),
    ("md_cartridge", &["cartridge"]),
    ("md_boxback", &["boxback"]),
    ("md_mix", &["mix", "image", "thumbnail"]),
    // Medias  that can't be substituted even if not found
    ("md_image_only", &["image"]),
    ("md_thumbnail_only", &["thumbnail"]),
    ("md_marquee_only", &["marquee"]),
    ("md_wheel_only", &["wheel"]),
    ("md_fanart_only", &["fanart"]),
    ("md_titleshot_only", &["titleshot"]),
    ("md_boxart_only", &["boxart"]),
    ("md_boxback_only", &["boxback"]),
    ("md_cartridge_only", &["cartridge"]),
    ("md_mix_only", &["mix"]),
];

/// What an `md_*` image shown by a game property shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toggle {
    KidGame(bool),
    GunGame(bool),
    WheelGame(bool),
    TrackballGame(bool),
    SpinnerGame(bool),
    Cheevos(bool),
    Netplay(bool),
    Favorite(bool),
    Hidden,
    Manual(bool),
    Map(bool),
    SaveState(bool),
}

/// The `md_*` images shown by a game property, in Batocera's order.
const TOGGLES: [(&str, Toggle); 23] = [
    ("md_kidgame", Toggle::KidGame(true)),
    ("md_notkidgame", Toggle::KidGame(false)),
    ("md_gungame", Toggle::GunGame(true)),
    ("md_notgungame", Toggle::GunGame(false)),
    ("md_wheelgame", Toggle::WheelGame(true)),
    ("md_notwheelgame", Toggle::WheelGame(false)),
    ("md_trackballgame", Toggle::TrackballGame(true)),
    ("md_nottrackballgame", Toggle::TrackballGame(false)),
    ("md_spinnergame", Toggle::SpinnerGame(true)),
    ("md_notspinnergame", Toggle::SpinnerGame(false)),
    ("md_cheevos", Toggle::Cheevos(true)),
    ("md_notcheevos", Toggle::Cheevos(false)),
    ("md_netplay", Toggle::Netplay(true)),
    ("md_notnetplay", Toggle::Netplay(false)),
    ("md_favorite", Toggle::Favorite(true)),
    ("md_notfavorite", Toggle::Favorite(false)),
    ("md_hidden", Toggle::Hidden),
    ("md_manual", Toggle::Manual(true)),
    ("md_nomanual", Toggle::Manual(false)),
    ("md_map", Toggle::Map(true)),
    ("md_nomap", Toggle::Map(false)),
    ("md_savestate", Toggle::SaveState(true)),
    ("md_nosavestate", Toggle::SaveState(false)),
];

/// The extra metadata texts: value element, label element, label text.
const TEXTS: [(&str, &str, &str); 2] = [
    ("md_gametime", "md_lbl_gametime", n_("Game time: ")),
    ("md_favorite", "md_lbl_favorite", n_("Favorite: ")),
];

/// `loadIfThemed`: an image component for `element` when the theme
/// defines it (with properties) and does not hide it, else `None`.
fn load_if_themed(
    theme: &Rc<ThemeData>,
    view: &str,
    element: &str,
    load_path: bool,
) -> Option<Rc<RefCell<ImageComponent>>> {
    let elem = theme.get_element(view, element, "image")?;
    if elem.properties().next().is_none() || (elem.has("visible") && !elem.get_bool("visible")) {
        return None;
    }
    let image = gui_component::make(ImageComponent::new());
    {
        let mut i = image.borrow_mut();
        i.set_origin(0.5, 0.5);
        i.set_default_z_index(30.0);
        let flags = if load_path {
            theme_flags::ALL
        } else {
            theme_flags::ALL ^ theme_flags::PATH
        };
        i.apply_theme(theme, view, element, flags);
    }
    Some(image)
}

/// Batocera's `secondsToString(seconds)`: `""` (never played) or the
/// time in days, hours, minutes or seconds.
pub fn game_time_text(seconds: i64) -> String {
    if seconds <= 0 {
        return String::new();
    }
    let d = seconds / 86400;
    let h = (seconds / 3600) % 24;
    let m = (seconds / 60) % 60;
    let s = seconds % 60;
    if d > 1 {
        let mut text = format!("{d} d");
        if h > 0 {
            text += &format!(" {h} h");
        }
        if m > 0 {
            text += &format!(" {m} mn");
        }
        text
    } else if h > 0 || d > 0 {
        let h = h + d * 24;
        if m > 0 {
            format!("{h} h {m} mn")
        } else {
            format!("{h} h")
        }
    } else if m > 0 {
        format!("{m} mn")
    } else {
        format!("{s} sec")
    }
}

/// A text of [`TEXTS`] (its index), with its label when themed.
type ThemedText = (
    usize,
    Rc<RefCell<TextComponent>>,
    Option<Rc<RefCell<TextComponent>>>,
);

/// The components a Batocera theme adds to an info panel, and the
/// per-game theme files.
pub struct BatoceraDetails {
    images: Vec<(&'static [&'static str], Rc<RefCell<ImageComponent>>)>,
    /// `md_thumbnail` of the grid view (ES's grid has none; the other
    /// views have ES's).
    thumbnail: Option<Rc<RefCell<ImageComponent>>>,
    flag: Option<Rc<RefCell<ImageComponent>>>,
    toggles: Vec<(Toggle, Rc<RefCell<ImageComponent>>)>,
    /// `(value, label)` of [`TEXTS`], when themed.
    texts: Vec<ThemedText>,
    /// `mPerGameExtrasPath`, and whether it is a binding.
    per_game_extras_path: String,
    per_game_extras_binding: Option<std::sync::Arc<crate::core::theme_data::Binding>>,
}

impl BatoceraDetails {
    /// The `onThemeChanged` part of Batocera's `DetailedContainer` for the
    /// new elements: `None` for a RetroPie theme (nothing is created).
    /// The components are added to `base`.
    pub fn from_theme(
        theme: &Rc<ThemeData>,
        view: &str,
        base: &mut GuiComponentBase,
    ) -> Option<Self> {
        Self::from_theme_in(theme, view, base, false)
    }

    /// [`Self::from_theme`] for the grid view (`grid`: its `md_thumbnail`
    /// too, the view being named after a custom view or `grid`).
    pub fn from_theme_in(
        theme: &Rc<ThemeData>,
        view: &str,
        base: &mut GuiComponentBase,
        grid: bool,
    ) -> Option<Self> {
        if !theme.is_batocera() {
            return None;
        }

        let mut d = Self {
            images: Vec::new(),
            thumbnail: None,
            flag: None,
            toggles: Vec::new(),
            texts: Vec::new(),
            per_game_extras_path: String::new(),
            per_game_extras_binding: None,
        };

        if let Some(elem) = theme.get_element(view, "gameextras", "gameextras") {
            if let Some(binding) = elem.binding("path") {
                d.per_game_extras_binding = Some(binding.clone());
            } else if elem.has("path") {
                d.per_game_extras_path = elem.get_string("path").to_owned();
            }
        }

        // Batocera's DetailedContainer loads `md_thumbnail` in every view;
        // ES's grid view has none of its own
        if grid {
            d.thumbnail = load_if_themed(theme, view, "md_thumbnail", false);
        }
        d.flag = load_if_themed(theme, view, "md_flag", false);
        for (id, keys) in MD_IMAGES {
            if let Some(image) = load_if_themed(theme, view, id, false) {
                d.images.push((keys, image));
            }
        }
        for (id, toggle) in TOGGLES {
            if let Some(image) = load_if_themed(theme, view, id, true) {
                d.toggles.push((toggle, image));
            }
        }
        for (i, (value_id, label_id, label_text)) in TEXTS.iter().enumerate() {
            if theme.get_element(view, value_id, "text").is_none() {
                continue;
            }
            let value = gui_component::make(TextComponent::new());
            value.borrow_mut().set_default_z_index(40.0);
            value
                .borrow_mut()
                .apply_theme(theme, view, value_id, theme_flags::ALL);
            let label = theme.get_element(view, label_id, "text").map(|_| {
                let label = gui_component::make(TextComponent::new());
                {
                    let mut l = label.borrow_mut();
                    l.set_text(tr(label_text));
                    l.set_default_z_index(40.0);
                    l.apply_theme(theme, view, label_id, theme_flags::ALL);
                }
                label
            });
            d.texts.push((i, value, label));
        }

        for c in d.components() {
            add_child(base, c);
        }
        Some(d)
    }

    /// Every component created (for the fades of the info panel).
    pub fn components(&self) -> Vec<ComponentRef> {
        let mut out: Vec<ComponentRef> = Vec::new();
        out.extend(self.thumbnail.iter().map(|c| gui_component::as_ref(c)));
        out.extend(self.flag.iter().map(|c| gui_component::as_ref(c)));
        out.extend(self.images.iter().map(|(_, c)| gui_component::as_ref(c)));
        out.extend(self.toggles.iter().map(|(_, c)| gui_component::as_ref(c)));
        for (_, value, label) in &self.texts {
            out.push(gui_component::as_ref(value));
            if let Some(label) = label {
                out.push(gui_component::as_ref(label));
            }
        }
        out
    }

    /// The components to remove from the view when the theme changes.
    pub fn remove_from(&self, base: &mut GuiComponentBase) {
        for c in self.components() {
            base.remove_child(&c);
        }
    }

    /// The `updateControls` part for the new elements, for the selected
    /// `file`.
    pub fn update(&self, file: &FileDataRef) {
        if let Some(thumbnail) = &self.thumbnail {
            // a folder without one: its first game having an image
            // (`updateFolderViewer`)
            let mut path = file.get_thumbnail_path();
            if path.is_empty()
                && file.get_type() == FileType::Folder
                && let (Some(first), _) = folder_thumbnails(file)
            {
                path = first.get_thumbnail_path();
            }
            thumbnail.borrow_mut().set_image(&path, false);
        }
        {
            let md = file.metadata.borrow();
            for (keys, image) in &self.images {
                let mut path = String::new();
                for key in keys.iter() {
                    let candidate = if *key == "marquee" {
                        file.get_marquee_path()
                    } else {
                        md.get(key).to_owned()
                    };
                    if !candidate.is_empty() && file_system_util::exists(&candidate) {
                        path = candidate;
                        break;
                    }
                }
                image.borrow_mut().set_image(&path, false);
            }
        }

        if let Some(flag) = &self.flag {
            // the flags are flag-icons' SVGs (Batocera: PNGs); a code
            // without a flag shows nothing, like Batocera's missing file
            let path = if file.get_type() == FileType::Game {
                super::game_name_formatter::file_region_flag(file).map_or("", |i| {
                    super::game_name_formatter::REGION_FLAG_PATHS[usize::from(i)]
                })
            } else {
                ":/folder.svg"
            };
            flag.borrow_mut().set_image(path, false);
        }

        self.update_rest(file);
    }

    fn update_rest(&self, file: &FileDataRef) {
        let md = file.metadata.borrow();
        let preload = settings::get_bool("PreloadMedias");
        let has = |key: &str| {
            let path = md.get(key);
            if preload {
                !path.is_empty()
            } else {
                !path.is_empty() && file_system_util::exists(path)
            }
        };
        let system = file.get_system();
        let source_system = file.get_source_file_data().get_system();
        let other_systems = system.is_collection() || !system.is_game_system();
        let cheevos_on = system_conf::get_bool("global.retroachievements", false)
            && (source_system.is_cheevos_supported() || other_systems);
        let netplay_on = system_conf::get_bool("global.netplay", false)
            && (source_system.is_netplay_supported() || other_systems);
        let has_cheevos =
            crate::core::utils::string_util::to_integer(md.get_opt("cheevosId").unwrap_or("")) > 0;

        for (toggle, image) in &self.toggles {
            let visible = match *toggle {
                Toggle::KidGame(want) => (md.get_opt("kidgame") == Some("true")) == want,
                // the arcade and controller tables (D34), looked up once per
                // game
                Toggle::GunGame(want) => game_has_trait(file, GameTrait::Lightgun) == want,
                Toggle::WheelGame(want) => game_has_trait(file, GameTrait::Wheel) == want,
                Toggle::TrackballGame(want) => game_has_trait(file, GameTrait::Trackball) == want,
                Toggle::SpinnerGame(want) => game_has_trait(file, GameTrait::Spinner) == want,
                Toggle::Cheevos(want) => cheevos_on && has_cheevos == want,
                // a Batocera installation: the game's core; no game
                // supports netplay elsewhere
                Toggle::Netplay(want) => {
                    netplay_on && crate::app::file_data::netplay::is_netplay_supported(file) == want
                }
                Toggle::Favorite(want) => file.is_favorite() == want,
                Toggle::Hidden => file.is_hidden(),
                Toggle::Manual(want) => (has("manual") || has("magazine")) == want,
                Toggle::Map(want) => has("map") == want,
                Toggle::SaveState(want) => {
                    hooks::save_states_enabled(file) && hooks::has_save_states(file) == want
                }
            };
            image.borrow_mut().set_visible(visible);
        }

        for (i, value, _) in &self.texts {
            let text = match TEXTS[*i].0 {
                "md_gametime" => {
                    if file.get_type() == FileType::Game {
                        game_time_text(i64::from(crate::core::utils::string_util::to_integer(
                            md.get_opt("gametime").unwrap_or(""),
                        )))
                    } else {
                        String::new()
                    }
                }
                _ => tr(if file.is_favorite() { "YES" } else { "NO" }).to_owned(),
            };
            value.borrow_mut().set_text(&text);
        }
    }

    /// Batocera's `loadThemedExtras(file)` (V10): the per-game theme file
    /// of `file`, if the theme has a `gameextras` folder holding one.
    pub fn per_game_theme_file(&self, file: &FileDataRef) -> Option<String> {
        let mut root_path = self.per_game_extras_path.clone();
        if let Some(binding) = &self.per_game_extras_binding {
            let source = GameBindingSource::new(Some(file.clone()));
            let result = binding.resolve_string(&source, false);
            if !result.is_empty() {
                root_path = file_system_util::get_canonical_path(&result);
            }
        }
        if root_path.is_empty() {
            return None;
        }

        if root_path.ends_with(".xml") && file_system_util::exists(&root_path) {
            return Some(root_path);
        }

        let stem = file_system_util::get_stem(file.get_path());
        let crc = file
            .metadata
            .borrow()
            .get_opt("crc32")
            .unwrap_or("")
            .to_owned();
        let mut candidates = vec![format!("{stem}.xml")];
        if !crc.is_empty() {
            candidates.push(format!("{crc}.xml"));
        }
        candidates.push(format!("{stem}/theme.xml"));
        if !crc.is_empty() {
            candidates.push(format!("{crc}/theme.xml"));
        }
        candidates
            .into_iter()
            .map(|c| format!("{}/{c}", root_path.trim_end_matches('/')))
            .find(|p| file_system_util::exists(p))
    }

    /// Whether the theme has per-game theme files.
    pub fn has_per_game_extras(&self) -> bool {
        !self.per_game_extras_path.is_empty() || self.per_game_extras_binding.is_some()
    }
}

/// What a view keeps for Batocera's info panel: the [`BatoceraDetails`]
/// of a Batocera theme, and the per-game theme file applied (V10).
#[derive(Default)]
pub struct BatoceraPanel {
    details: Option<BatoceraDetails>,
    /// The per-game theme file applied, `None` for the view's theme.
    applied_file: Option<String>,
}

impl BatoceraPanel {
    /// The view's `onThemeChanged`: replaces the components of the
    /// previous theme (none for a RetroPie theme).
    pub fn on_theme_changed(
        &mut self,
        theme: &Rc<ThemeData>,
        view: &str,
        base: &mut GuiComponentBase,
    ) {
        if let Some(old) = self.details.take() {
            old.remove_from(base);
        }
        self.details = BatoceraDetails::from_theme(theme, view, base);
    }

    /// [`Self::on_theme_changed`] of the grid view (its `md_thumbnail`
    /// too).
    pub fn on_grid_theme_changed(
        &mut self,
        theme: &Rc<ThemeData>,
        view: &str,
        base: &mut GuiComponentBase,
    ) {
        if let Some(old) = self.details.take() {
            old.remove_from(base);
        }
        self.details = BatoceraDetails::from_theme_in(theme, view, base, true);
    }

    /// The theme to apply for `file` (V10): the view's theme with the
    /// game's theme file appended, or the view's theme again when the
    /// previous game had one and this one has none; `None` when nothing
    /// changes (the same file is not parsed again).
    pub fn per_game_theme(
        &mut self,
        theme: &Rc<ThemeData>,
        view: &str,
        file: &FileDataRef,
    ) -> Option<Rc<ThemeData>> {
        let details = self.details.as_ref()?;
        if !details.has_per_game_extras() {
            return None;
        }
        let path = details.per_game_theme_file(file);
        if path == self.applied_file {
            return None;
        }
        self.applied_file = path.clone();
        if let Some(path) = path {
            let mut custom = theme.clone_view(view);
            if custom.append_file(&path, true) {
                return Some(Rc::new(custom));
            }
            self.applied_file = None;
        }
        Some(theme.clone())
    }

    /// The new elements for the selected `file`.
    pub fn update(&self, file: &FileDataRef) {
        if let Some(details) = &self.details {
            details.update(file);
        }
    }

    /// The grid's `md_thumbnail`, when themed (tests).
    #[cfg(test)]
    pub fn thumbnail(&self) -> Option<Rc<RefCell<ImageComponent>>> {
        self.details.as_ref().and_then(|d| d.thumbnail.clone())
    }

    /// The components of the new elements.
    pub fn components(&self) -> Vec<ComponentRef> {
        self.details
            .as_ref()
            .map(BatoceraDetails::components)
            .unwrap_or_default()
    }
}

/// Batocera's `updateDetailsForFolder(folder)` (V9): the description and
/// image a folder without description shows: the number of games it
/// contains, the first six, and the image of the first game having one.
/// `None` for a folder with a description or without displayed games.
pub fn folder_preview(folder: &FileDataRef) -> Option<(String, String)> {
    let games = folder.get_children_list_to_display().clone();
    if games.is_empty() {
        return None;
    }

    let mut desc = folder.metadata.borrow().get("desc").to_owned();
    if desc.is_empty() {
        let list: Vec<String> = games
            .iter()
            .take(6)
            .map(|child| format!("- {}", child.get_name()))
            .collect();
        let count = games.len();
        let noun = if count == 1 { "game" } else { "games" };
        desc = format!(
            "This folder contains {count} {noun}, including: \n{}",
            list.join("\n")
        );
    }

    let image = games
        .iter()
        .map(|child| child.get_image_path())
        .find(|path| !path.is_empty())
        .unwrap_or_default();

    Some((desc, image))
}

/// The snapshot a Batocera theme's `md_video` shows for `file` before the
/// video starts and without one (Batocera's `DetailedContainer`): the
/// media of the video's `snapshotSource`, Batocera's default being the
/// game's image (`setSnapshotSource(IMAGE)`), falling back to the image
/// (the thumbnail without one). See [`view_video_snapshot`] for when it
/// applies.
///
/// Batocera quirks kept: `boxart` falls back to the thumbnail, then the
/// image, and `titleshot` to the image; `boxback` has no case of its own
/// (the image); the files of `titleshot`, `boxart`, `fanart`,
/// `cartridge` and `mix` must exist (one `stat` for those sources only),
/// the image, thumbnail and marquee only be set.
pub fn video_snapshot_path(file: &FileDataRef, source: SnapshotSource) -> String {
    use SnapshotSource as S;

    let existing = |key: &str| {
        let path = file.metadata.borrow().get(key).to_owned();
        (!path.is_empty() && file_system_util::exists(&path)).then_some(path)
    };
    let found = match source {
        S::Titleshot => existing("titleshot"),
        S::Boxart => existing("boxart"),
        S::Fanart => existing("fanart"),
        S::Cartridge => existing("cartridge"),
        S::Mix => existing("mix"),
        S::Marquee => Some(file.get_marquee_path()).filter(|p| !p.is_empty()),
        S::Thumbnail | S::Image | S::Boxback => None,
    };
    if let Some(path) = found {
        return path;
    }
    if matches!(source, S::Thumbnail | S::Boxart) {
        let thumbnail = file.get_thumbnail_path();
        if !thumbnail.is_empty() {
            return thumbnail;
        }
    }
    // `imagePath`: the image, the thumbnail without one
    let image = file.get_image_path();
    if image.is_empty() {
        file.get_thumbnail_path()
    } else {
        image
    }
}

/// Batocera's folder thumbnail grid (`createFolderGrid`, V9): up to six
/// thumbnails of a folder's games in 3 columns of 2 rows, filled column by
/// column, each fitted in its cell less a padding of 0.4 % of the screen
/// height on each side, at the cell's top-left corner (Batocera's grid
/// places an image at its cell's origin), sampled smoothly. It is drawn
/// over the folder's video (when that shows snapshots) or its image (see
/// `detailed_game_list_view::show_folder_preview`), from their top-left
/// corner.
pub struct FolderGrid {
    base: GuiComponentBase,
    images: Vec<Rc<RefCell<ImageComponent>>>,
}

/// The grid's columns and rows (`gridSize`).
const FOLDER_GRID: (usize, usize) = (3, 2);

impl Default for FolderGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl FolderGrid {
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            images: Vec::new(),
        }
    }

    /// Shows `thumbs` (the first six) in a grid of `size`; its top-left
    /// corner is at the component's position.
    pub fn set_thumbs(&mut self, size: Vec2, thumbs: &[String]) {
        let (cols, rows) = FOLDER_GRID;
        let cell = Vec2::new(size.x / cols as f32, size.y / rows as f32);
        // `GRIDPADDING`
        let pad = crate::core::renderer::get_screen_height() as f32 * 0.004;
        let shown = thumbs.len().min(cols * rows);
        while self.images.len() < shown {
            let image = gui_component::make(ImageComponent::new());
            image.borrow_mut().set_is_linear(true);
            self.base.add_child(gui_component::as_ref(&image));
            self.images.push(image);
        }
        for (i, image) in self.images.iter().enumerate() {
            let mut img = image.borrow_mut();
            if i >= shown {
                img.set_visible(false);
                img.set_image("", false);
                continue;
            }
            // `for x { for y { ... } }`: column by column
            let (x, y) = (i / rows, i % rows);
            img.set_visible(true);
            img.set_position(cell.x * x as f32 + pad, cell.y * y as f32 + pad, 0.0);
            img.set_max_size((cell.x - 2.0 * pad).max(1.0), (cell.y - 2.0 * pad).max(1.0));
            img.set_image_async(&thumbs[i], false);
        }
        self.base.set_size_raw(size);
    }

    /// The thumbnails' images (tests).
    pub fn images(&self) -> &[Rc<RefCell<ImageComponent>>] {
        &self.images
    }
}

impl GuiComponent for FolderGrid {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
}

/// What a folder shows in Batocera's preview: its first game having an
/// image (`firstGameWithImage`) and the thumbnails of its games, at most
/// the six the grid shows (Batocera collects every game's: the thumbnail
/// lookups stop at six here).
pub fn folder_thumbnails(folder: &FileDataRef) -> (Option<FileDataRef>, Vec<String>) {
    let (cols, rows) = FOLDER_GRID;
    let mut first = None;
    let mut thumbs = Vec::new();
    for child in folder.get_children_list_to_display().iter() {
        if thumbs.len() < cols * rows {
            let thumb = child.get_thumbnail_path();
            if !thumb.is_empty() {
                thumbs.push(thumb);
            }
        }
        if first.is_none() && !child.get_image_path().is_empty() {
            first = Some(child.clone());
        }
        if first.is_some() && thumbs.len() >= cols * rows {
            break;
        }
    }
    (first, thumbs)
}

/// The theme properties the views give their `md_video`: ES's `es_flags`,
/// or with a Batocera theme everything but the path, as Batocera's
/// `DetailedContainer` (`ALL ^ PATH`): the picture's `color`,
/// `saturation`, `roundCorners`, `<shader>`, `audio`...
pub fn md_video_flags(theme: &ThemeData, es_flags: u32) -> u32 {
    if theme.is_batocera() {
        theme_flags::ALL ^ theme_flags::PATH
    } else {
        es_flags
    }
}

/// Whether the detailed view gets Batocera's `md_video`
/// (`DetailedContainer::createVideo`): the view defines a visible one,
/// with a Batocera theme, and on a Batocera installation with any theme
/// (owner's decision: Batocera's behaviors follow the installation); ES's
/// detailed view has none.
pub fn detailed_view_has_video(theme: &ThemeData, view: &str) -> bool {
    (theme.is_batocera() || crate::core::installation::is_batocera())
        && theme
            .get_element(view, "md_video", "video")
            .is_some_and(|e| !e.has("visible") || e.get_bool("visible"))
}

/// The snapshot of the views' `md_video` for `file`: Batocera's,
/// [`video_snapshot_path`] of the video's `snapshotSource` (a RetroPie
/// theme can't set one: the game's image), with a Batocera `theme`, and on
/// a Batocera installation with every theme (owner's decision); ES's
/// thumbnail otherwise.
pub fn view_video_snapshot(
    theme: &ThemeData,
    source: SnapshotSource,
    file: &FileDataRef,
) -> String {
    if theme.is_batocera() || crate::core::installation::is_batocera() {
        video_snapshot_path(file, source)
    } else {
        file.get_thumbnail_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_times() {
        assert_eq!(game_time_text(0), "");
        assert_eq!(game_time_text(42), "42 sec");
        assert_eq!(game_time_text(125), "2 mn");
        assert_eq!(game_time_text(3600), "1 h");
        assert_eq!(game_time_text(3600 + 120), "1 h 2 mn");
        assert_eq!(game_time_text(86400 + 3600), "25 h");
        assert_eq!(game_time_text(3 * 86400 + 7200 + 60), "3 d 2 h 1 mn");
    }

    #[test]
    fn video_snapshot_sources() {
        use crate::app::views::view_controller::test_util::{add_system, setup};
        use SnapshotSource as S;

        let env = setup();
        // a titleshot and a fanart on disk, a box art and a mix missing
        for f in [
            "a.png",
            "a-thumb.png",
            "a-title.png",
            "a-marquee.png",
            "a-fanart.png",
        ] {
            env.write(&format!("nes/{f}"), "");
        }
        env.write(
            "nes/gamelist.xml",
            "<gameList>\
             <game><path>./a.nes</path><image>./a.png</image>\
             <thumbnail>./a-thumb.png</thumbnail><titleshot>./a-title.png</titleshot>\
             <marquee>./a-marquee.png</marquee><fanart>./a-fanart.png</fanart>\
             <boxart>./a-box.png</boxart><mix>./a-mix.png</mix></game>\
             <game><path>./b.nes</path><thumbnail>./a-thumb.png</thumbnail></game>\
             <game><path>./c.nes</path><image>./a.png</image></game>\
             </gameList>",
        );
        let s = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        let games = s.get_root_folder().get_children_list_to_display().clone();
        let game = |name: &str| {
            games
                .iter()
                .find(|g| g.get_path().ends_with(name))
                .unwrap()
                .clone()
        };
        let (a, b, c) = (game("a.nes"), game("b.nes"), game("c.nes"));
        let snapshot = |file: &FileDataRef, source| {
            let path = video_snapshot_path(file, source);
            path.rsplit('/').next().unwrap().to_owned()
        };

        // Batocera's default: the image
        assert_eq!(snapshot(&a, S::default()), "a.png");
        assert_eq!(snapshot(&a, S::Image), "a.png");
        assert_eq!(snapshot(&a, S::Thumbnail), "a-thumb.png");
        assert_eq!(snapshot(&a, S::Titleshot), "a-title.png");
        assert_eq!(snapshot(&a, S::Marquee), "a-marquee.png");
        assert_eq!(snapshot(&a, S::Fanart), "a-fanart.png");
        // missing files: the box art falls back to the thumbnail, the mix
        // to the image; no case for the box back
        assert_eq!(snapshot(&a, S::Boxart), "a-thumb.png");
        assert_eq!(snapshot(&a, S::Mix), "a.png");
        assert_eq!(snapshot(&a, S::Boxback), "a.png");
        assert_eq!(snapshot(&a, S::Cartridge), "a.png");
        // without an image: the thumbnail
        assert_eq!(snapshot(&b, S::Image), "a-thumb.png");
        assert_eq!(snapshot(&b, S::Titleshot), "a-thumb.png");
        // without a thumbnail (ES's thumbnail falls back to the image)
        assert_eq!(snapshot(&c, S::Thumbnail), "a.png");

        // RetroPie themes: ES's thumbnail whatever the source, except on a
        // Batocera installation
        let retropie = ThemeData::new();
        assert!(!retropie.is_batocera());
        assert!(view_video_snapshot(&retropie, S::Image, &a).ends_with("a-thumb.png"));
        crate::core::installation::set_batocera_for_test(true);
        assert!(view_video_snapshot(&retropie, S::Image, &a).ends_with("/a.png"));
        crate::core::installation::set_batocera_for_test(false);
    }

    #[test]
    fn retropie_themes_add_nothing() {
        let theme = Rc::new(ThemeData::new());
        let mut base = GuiComponentBase::new();
        assert!(BatoceraDetails::from_theme(&theme, "detailed", &mut base).is_none());
        assert!(base.children.is_empty());
    }
}
