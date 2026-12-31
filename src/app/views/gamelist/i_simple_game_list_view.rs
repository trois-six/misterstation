//! Port of `es-app/src/views/gamelist/ISimpleGameListView.{h,cpp}`, with
//! Batocera's game list behavior (re-implemented from Batocera's
//! `ISimpleGameListView`, never copied).
//!
//! ES's class hierarchy (`IGameListView` ← `ISimpleGameListView` ←
//! `BasicGameListView` ← `DetailedGameListView` / `VideoGameListView`, and
//! `ISimpleGameListView` ← `GridGameListView`) is composition plus traits
//! here, like `IList`: [`ISimpleGameListView`] holds the data members, and
//! [`SimpleGameListView`] declares the virtual functions its code calls
//! (`populateList`, the quick system select buttons...) and provides that
//! code (`simple_on_theme_changed`, `simple_on_file_changed`,
//! `simple_input`). Each concrete view embeds the data and implements the
//! trait, so `self.populate_list(...)` in the shared code dispatches to the
//! concrete view like ES's virtual call.
//!
//! The text list's and the image grid's cursor-changed callbacks run while
//! the list is borrowed, so a view cannot run its `updateInfoPanel` from
//! them: the callback raises a flag and the view runs
//! [`SimpleGameListView::cursor_changed_hook`] right after each list
//! operation and after each child it updates or sends input to.
//!
//! # Batocera's buttons
//!
//! | Button | Short press | Long press (500 ms) |
//! |---|---|---|
//! | A | launch, enter a folder, `..` goes back | game menu (save states with `GameOptionsAtNorth`) |
//! | X | save states (game menu with `GameOptionsAtNorth`) | toggle favorite (kid mode: save states) |
//! | Y | text filter (ES's collection edit mode: add / remove) | random game among the displayed entries |
//! | Select | game list options | favorites only |
//! | L3 (`leftthumb`) | save states | |
//! | L2 / R2 (`lefttrigger`, `righttrigger`) | previous / next system, or letter with `QuickJumpLetter` | |
//!
//! Short presses fire on the release ([`MultiStateInput`]); a press arms a
//! wake-up of the main loop after the hold time (`power_saver::wake_in`),
//! so a held button needs no frames until then. The game menu, save
//! states and media viewers are other modules' (see `hooks`): without them
//! their buttons do nothing.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use rand::Rng;

use super::game_binding::{self, GameBindingSource};
use super::hooks::{self, MediaAction};
use super::i_game_list_view::{self, IGameListView, add_child};
use crate::app::collection_system_manager;
use crate::app::file_data::{FileChangeType, FileData, FileDataRef, FileType, ShowFilenamesMemo};
use crate::app::file_filter_index::FilterIndexType;
use crate::app::guis::gui_game_versions;
use crate::app::guis::gui_gamelist_options::GuiGamelistOptions;
use crate::app::personal_home;
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::theme_ext::BoundComponents;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::multi_state_input::{HOLD_TIME, MultiStateInput};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::sound::Sound;
use crate::core::theme_data::{BoundValue, ThemeData, theme_flags};
use crate::core::utils::{file_system_util, string_util};
use crate::core::{power_saver, scripting, settings, window};

/// `DESCRIPTION_SCROLL_DELAY`: five secs.
pub const DESCRIPTION_SCROLL_DELAY: i32 = 5 * 1000;

/// ES's input names of Batocera's `l2`, `r2` and `l3`.
const L2: &str = "lefttrigger";
const R2: &str = "righttrigger";
const L3: &str = "leftthumb";

/// The data members of `IGameListView` and `ISimpleGameListView`.
pub struct ISimpleGameListView {
    pub base: GuiComponentBase,
    /// `IGameListView::mRoot`.
    pub root: FileDataRef,
    /// `IGameListView::mTheme`.
    pub theme: Rc<ThemeData>,

    pub header_text: Rc<RefCell<TextComponent>>,
    pub header_image: Rc<RefCell<ImageComponent>>,
    pub background: Rc<RefCell<ImageComponent>>,
    /// Batocera's `mFolderPath`: the `folderpath` text of the theme,
    /// created only when the theme defines it.
    pub folder_path: Option<Rc<RefCell<TextComponent>>>,

    pub theme_extras: Vec<ComponentRef>,
    /// The extras with bindings (only in a Batocera theme), bound to each
    /// selected game; empty otherwise (nothing done on cursor changes).
    pub bound_extras: BoundComponents,
    /// Batocera's `mCustomThemeName`: the theme view a custom view of the
    /// theme is drawn with (`IGameListView::setThemeName`), interned.
    pub custom_theme_name: Option<&'static str>,

    /// `std::stack<FileData*>`: the top is the last element.
    pub cursor_stack: Vec<FileDataRef>,

    /// Batocera's `mOKButton`, `mXButton`, `mYButton`, `mSelectButton`.
    pub ok_button: MultiStateInput,
    pub x_button: MultiStateInput,
    pub y_button: MultiStateInput,
    pub select_button: MultiStateInput,

    /// Not in ES: the view loads its images visible first
    /// ([`defers_images`]).
    pub defer_images: bool,

    /// Batocera's `GuiComponent::mShowing` of the view: set by `onShow`,
    /// cleared by `onHide`. The selected game is announced (the
    /// `game-selected` event and the screen reader) only while it is set,
    /// so a list rebuilt or moved while hidden stays silent until shown.
    pub showing: bool,
}

impl ISimpleGameListView {
    /// `ISimpleGameListView(window, root)` (and `IGameListView(window,
    /// root)`).
    pub fn new(root: &FileDataRef) -> Self {
        let mut s = Self {
            base: GuiComponentBase::new(),
            root: root.clone(),
            theme: Rc::new(ThemeData::new()),
            header_text: gui_component::make(TextComponent::new()),
            header_image: gui_component::make(ImageComponent::new()),
            background: gui_component::make(ImageComponent::new()),
            folder_path: None,
            theme_extras: Vec::new(),
            bound_extras: BoundComponents::default(),
            custom_theme_name: None,
            cursor_stack: Vec::new(),
            ok_button: MultiStateInput::new("OK"),
            x_button: MultiStateInput::new("x"),
            y_button: MultiStateInput::new("y"),
            select_button: MultiStateInput::new("select"),
            defer_images: defers_images(root),
            showing: false,
        };
        // IGameListView: setSize(screen); no onSizeChanged override
        s.base.set_size_raw(crate::core::math::Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        ));
        let size = s.base.size();

        {
            let mut t = s.header_text.borrow_mut();
            t.set_text("Logo Text");
            t.set_size(size.x, 0.0);
            t.set_position(0.0, 0.0, 0.0);
            t.set_horizontal_alignment(Alignment::Center);
            t.set_default_z_index(50.0);
        }

        {
            let mut i = s.header_image.borrow_mut();
            if s.defer_images {
                i.set_deferred();
            }
            i.set_resize(0.0, size.y * 0.185);
            i.set_origin(0.5, 0.0);
            i.set_position(size.x / 2.0, 0.0, 0.0);
            i.set_default_z_index(50.0);
        }

        {
            let mut b = s.background.borrow_mut();
            if s.defer_images {
                b.set_deferred();
            }
            b.set_resize(size.x, size.y);
            b.set_default_z_index(0.0);
        }

        add_child(&mut s.base, s.header_text.clone());
        add_child(&mut s.base, s.background.clone());
        s
    }

    /// Batocera's `createParentFolderData()`: the `..` entry shown
    /// first in a sub-folder, "Back to" the folder (or system) above, with
    /// its images (the system's logo at the first level).
    pub fn create_parent_folder_data(&self) -> FileDataRef {
        let system = self
            .cursor_stack
            .last()
            .map_or_else(|| self.root.get_system(), |top| top.get_system());
        let folder = FileData::new(
            FileType::Placeholder,
            "..",
            system.get_system_env_data(),
            &system,
        );

        let mut dest = self.root.get_system().get_name().to_owned();
        {
            let mut md = folder.metadata.borrow_mut();
            md.set("name", ". .");

            if self.cursor_stack.len() > 1 {
                let top = &self.cursor_stack[self.cursor_stack.len() - 2];
                dest = top.get_name();
                let tmd = top.metadata.borrow();
                for key in ["image", "thumbnail", "marquee"] {
                    md.set(key, tmd.get(key));
                }
            }

            md.set("desc", format!("Back to {dest}"));
        }

        if self.cursor_stack.len() <= 1 {
            let logo = match self.root.get_system().get_property("logo") {
                Some(BoundValue::Path(logo)) => logo,
                _ => String::new(),
            };
            if file_system_util::exists(&logo) {
                let mut md = folder.metadata.borrow_mut();
                md.set("image", logo.as_str());
                md.set("marquee", logo.as_str());
            }
        }

        folder.metadata.borrow_mut().reset_changed_flag();
        folder
    }

    /// The folder the list shows: the last one entered, else the system's.
    pub fn shown_folder(&self) -> FileDataRef {
        self.cursor_stack.last().unwrap_or(&self.root).clone()
    }

    /// The cursor stack of a cursor set in `folder` (ES's `setCursor`).
    pub fn enter(&mut self, folder: &FileDataRef) {
        if self.cursor_stack.last() == Some(folder) {
            return;
        }
        self.cursor_stack.clear();
        let mut ptr = Some(folder.clone());
        while let Some(p) = ptr.filter(|p| *p != self.root) {
            ptr = p.get_parent();
            self.cursor_stack.push(p);
        }
        self.cursor_stack.reverse();
    }

    /// Whether the `..` entry is shown: in a sub-folder, with the system's
    /// `ShowParentFolder`.
    pub fn shows_parent_folder(&self) -> bool {
        !self.cursor_stack.is_empty() && self.root.get_system().get_show_parent_folder()
    }

    /// Batocera's `updateFolderPath()`.
    pub fn update_folder_path(&self) {
        if let Some(folder_path) = &self.folder_path {
            let text = self
                .cursor_stack
                .last()
                .map(game_binding::bread_crumb_path)
                .unwrap_or_default();
            folder_path.borrow_mut().set_text(&text);
        }
    }
}

/// Not in ES (see `docs/porting/app-views.md`): whether a game list view of
/// `root`'s system loads its images visible first. ES reads every image of
/// a game list view when the view is built (its theme images and extras,
/// the selected game's media, the grid's tiles); here an image of a view
/// not drawn yet reads its file later (`ImageComponent::set_deferred`):
/// when a frame first draws it, at once, as ES loads it (a frame shows it
/// loaded), or before, on ES's texture loader thread, once a frame met it
/// off the screen or while the view transition moved (it shows once
/// loaded, see `image_component::set_deferred_loads_wait`). At rest the
/// view is ES's. With a RetroPie theme only: Batocera's themes load their
/// images when first drawn (`AsyncImages`), and lay some out before.
#[must_use]
pub fn defers_images(root: &FileDataRef) -> bool {
    !root.get_system().get_theme().is_batocera()
}

/// The first letter of `name` for the letter navigation (Batocera's
/// `moveToLetter`): the initial consonant of a Hangul syllable,
/// a Hangul consonant itself, else the first character upper-cased
/// (Unicode). `None` for an empty name or a Hangul vowel.
///
/// Batocera bug fixed: Batocera took the first byte, so a name starting
/// with a non-ASCII letter gave a lone UTF-8 lead byte.
pub fn name_letter(name: &str) -> Option<String> {
    let mut letter = String::new();
    name_letter_into(name, &mut letter).then_some(letter)
}

/// [`name_letter`] written into `out` (emptied first; false for none):
/// no allocation for an ASCII initial, the case of nearly every name.
pub fn name_letter_into(name: &str, out: &mut String) -> bool {
    /// The 19 initial consonants, as compatibility jamo.
    const CHOSUNG: [char; 19] = [
        'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ',
        'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
    ];
    out.clear();
    let Some(c) = name.chars().next() else {
        return false;
    };
    let u = c as u32;
    match u {
        // consonants
        0x3131..=0x314E => out.push(c),
        // vowels: Korean supports chosung search only
        0x314F..=0x3163 => return false,
        // syllables
        0xAC00..=0xD7A3 => out.push(CHOSUNG[((u - 0xAC00) / (28 * 21)) as usize]),
        // (what `to_upper` gives an ASCII letter)
        _ if c.is_ascii() => out.push(c.to_ascii_uppercase()),
        _ => out.push_str(&string_util::to_upper(c.encode_utf8(&mut [0; 4]))),
    }
    true
}

/// [`name_letter_into`] of `file`'s name (`getName()`), read in place:
/// for a pass over a list's entries, `names` keeping their systems'
/// `ShowFilenames`.
pub fn file_letter(file: &FileData, names: &ShowFilenamesMemo, out: &mut String) -> bool {
    file.with_name(names, |name| name_letter_into(name, out))
}

/// The sorted letters of the games of `files` (Batocera's
/// `getEntriesLetters`), one allocation per letter.
pub fn letters_of(files: &[FileDataRef]) -> Vec<String> {
    let names = ShowFilenamesMemo::default();
    let mut letters = BTreeSet::new();
    let mut letter = String::new();
    for file in files {
        if file.get_type() == FileType::Game
            && file_letter(file, &names, &mut letter)
            && !letters.contains(letter.as_str())
        {
            letters.insert(letter.clone());
        }
    }
    letters.into_iter().collect()
}

/// The first entry of the last run of entries of `files` starting with
/// `letter` (Batocera's `moveToLetter` search).
pub fn letter_position(files: &[FileDataRef], letter: &str) -> Option<usize> {
    let names = ShowFilenamesMemo::default();
    let mut check_letter = String::new();
    let mut letter_index: Option<usize> = None;

    for i in (0..files.len()).rev() {
        if !file_letter(&files[i], &names, &mut check_letter) {
            continue;
        }

        if letter_index.is_some() && check_letter != letter {
            break;
        }

        if check_letter == letter {
            letter_index = Some(i);
        }
    }
    letter_index
}

/// ISimpleGameListView's virtual functions and code (see the module
/// documentation).
pub trait SimpleGameListView: IGameListView {
    fn simple(&self) -> &ISimpleGameListView;
    fn simple_mut(&mut self) -> &mut ISimpleGameListView;

    /// `getQuickSystemSelectRightButton`.
    fn get_quick_system_select_right_button(&self) -> &'static str;
    /// `getQuickSystemSelectLeftButton`.
    fn get_quick_system_select_left_button(&self) -> &'static str;
    /// `populateList`.
    fn populate_list(&mut self, files: &[FileDataRef]);
    /// Batocera's `getFileDataEntries()`: the entries shown, in order.
    fn get_file_data_entries(&self) -> Vec<FileDataRef>;

    /// Runs what the list's cursor-changed callback asked for (ES calls it
    /// from inside the list). Nothing by default.
    fn cursor_changed_hook(&mut self) {}

    /// `GuiComponent::input` for the view: the children in order, until
    /// one consumes the input, with the cursor-changed hook after each.
    fn simple_input_children(&mut self, config: &InputConfig, input: Input) -> bool {
        let n = self.simple().base.children.len();
        for i in 0..n {
            let Some(c) = self.simple().base.children.get(i).cloned() else {
                break;
            };
            let consumed = c.borrow_mut().input(config, input);
            self.cursor_changed_hook();
            if consumed {
                return true;
            }
        }
        false
    }

    /// `GuiComponent::update`'s children for the view: each child after
    /// its info panel animations, followed by the cursor-changed hook.
    fn simple_update_children(&mut self, delta_time: i32) {
        // upstream 44d7861a: a global value the extras show changed
        // (`{global:ip}`); nothing without bound extras
        if self.simple().bound_extras.is_stale() {
            let cursor = self.get_cursor();
            self.update_theme_extras_bindings(Some(&cursor));
        }
        let n = self.simple().base.children.len();
        for i in 0..n {
            let Some(c) = self.simple().base.children.get(i).cloned() else {
                break;
            };
            self.advance_component_animations(&c, delta_time);
            c.borrow_mut().update(delta_time);
            self.cursor_changed_hook();
        }
    }

    /// Advances the info panel animations of the components updated
    /// through `child` (see `i_game_list_view`). Nothing by default.
    fn advance_component_animations(&mut self, _child: &ComponentRef, _delta_time: i32) {}

    /// `ISimpleGameListView::onThemeChanged`.
    fn simple_on_theme_changed(&mut self, theme: &Rc<ThemeData>) {
        use theme_flags::ALL;
        let name = self.get_name();
        let s = self.simple_mut();
        s.background
            .borrow_mut()
            .apply_theme(theme, name, "background", ALL);
        s.header_image
            .borrow_mut()
            .apply_theme(theme, name, "logo", ALL);
        // Degauss: the user's picture of the system (`logos` folder), in
        // the place of the logo the theme shows
        let system = s.root.get_system();
        let has_image = s.header_image.borrow().has_image();
        if has_image && let Some(user_logo) = crate::app::user_logos::find(system.get_name()) {
            s.header_image.borrow_mut().set_image(&user_logo, false);
        } else if (!has_image || system.borrows_theme())
            && theme.get_element(name, "logo", "image").is_some()
            && let Some(shipped) = crate::app::user_logos::shipped(system.get_name())
        {
            // MiSTerStation's own systems: the shipped logo, where the
            // theme places one and has no picture for them
            s.header_image.borrow_mut().set_image(shipped, false);
        }
        s.header_text
            .borrow_mut()
            .apply_theme(theme, name, "logoText", ALL);

        // Batocera: the folder breadcrumb, when the theme has one
        if theme.get_element(name, "folderpath", "text").is_some() {
            let folder_path = s.folder_path.get_or_insert_with(|| {
                let mut t = TextComponent::new();
                t.set_horizontal_alignment(Alignment::Center);
                t.set_default_z_index(55.0);
                gui_component::make(t)
            });
            {
                let mut f = folder_path.borrow_mut();
                // Batocera: a themed element is shown unless `visible` is false
                f.set_visible(true);
                f.apply_theme(theme, name, "folderpath", ALL);
            }
            add_child(&mut s.base, folder_path.clone());
            s.update_folder_path();
        } else if let Some(folder_path) = s.folder_path.take() {
            s.base.remove_child(&gui_component::as_ref(&folder_path));
        }

        // Remove old theme extras
        for extra in std::mem::take(&mut s.theme_extras) {
            s.base.remove_child(&extra);
        }

        // Add new theme extras (not in ES: their images loaded visible
        // first, see `defers_images`)
        let defer = s.defer_images;
        s.theme_extras = ThemeData::make_extras_prepared(theme, name, &mut |c| {
            if defer && let Some(image) = c.as_any_mut().downcast_mut::<ImageComponent>() {
                image.set_deferred();
            }
        })
        .into_iter()
        .map(|(_, comp)| comp)
        .collect();
        for extra in s.theme_extras.clone() {
            add_child(&mut s.base, extra);
        }
        // Batocera: the extras bound to the selected game, collected
        // once
        s.bound_extras = if theme.is_batocera() {
            BoundComponents::collect(&s.theme_extras)
        } else {
            BoundComponents::default()
        };

        if s.header_image.borrow().has_image() {
            s.base.remove_child(&gui_component::as_ref(&s.header_text));
            add_child(&mut s.base, s.header_image.clone());
        } else {
            add_child(&mut s.base, s.header_text.clone());
            s.base.remove_child(&gui_component::as_ref(&s.header_image));
        }
    }

    /// Batocera's `updateThemeExtrasBindings()`: binds the extras to
    /// the selected game. Nothing for a theme without bound extras.
    fn update_theme_extras_bindings(&mut self, file: Option<&FileDataRef>) {
        let bound = &self.simple().bound_extras;
        if bound.is_empty() {
            return;
        }
        bound.update(&GameBindingSource::new(file.cloned()));
    }

    /// `ISimpleGameListView::onFileChanged`.
    fn simple_on_file_changed(&mut self, _file: &FileDataRef, _change: FileChangeType) {
        // we could be tricky here to be efficient;
        // but this shouldn't happen very often so we'll just always repopulate
        let cursor = self.get_cursor();
        if game_binding::is_parent_folder_entry(&cursor) {
            // Batocera: the ".." entry of the folder shown
            self.repopulate();
        } else if !cursor.is_place_holder() {
            let parent = cursor.get_parent().expect("the cursor has a parent");
            self.populate_list(&parent.get_children_list_to_display());
            self.set_cursor(&cursor, false);
        } else {
            let root = self.simple().root.clone();
            self.populate_list(&root.get_children_list_to_display());
            self.set_cursor(&cursor, false);
        }
    }

    /// Batocera's `repopulate()`: the folder shown, again.
    fn repopulate(&mut self) {
        let folder = self
            .simple()
            .cursor_stack
            .last()
            .filter(|top| top.get_type() == FileType::Folder)
            .cloned()
            .unwrap_or_else(|| self.simple().root.clone());
        self.populate_list(&folder.get_children_list_to_display());
    }

    /// The entry the cursor goes to for `file`: itself, or the entry of its
    /// game when `file` is a version the list leaves out
    /// (`file_data::versions`), so that FIND SIMILAR GAMES or a deleted
    /// version does not open a folder listing nothing.
    fn listed_entry(&self, file: &FileDataRef) -> FileDataRef {
        let versions = file.get_versions();
        if versions.is_empty() {
            return file.clone();
        }
        let entries = self.get_file_data_entries();
        if entries.contains(file) {
            return file.clone();
        }
        if let Some(entry) = entries.into_iter().find(|e| e.is_version_of(file)) {
            return entry;
        }
        if self.simple().root.get_system().is_collection() {
            return file.clone();
        }
        // another folder: the one listing the game
        versions
            .into_iter()
            .find(|v| {
                v.get_parent()
                    .is_some_and(|folder| folder.get_children_list_to_display().contains(v))
            })
            .unwrap_or_else(|| file.clone())
    }

    /// [`ViewController::on_default_version_changed`] for this list.
    ///
    /// [`ViewController::on_default_version_changed`]: crate::app::views::view_controller::ViewController::on_default_version_changed
    fn simple_on_default_version_changed(&mut self, version: &FileDataRef) {
        let cursor = self.get_cursor();
        self.repopulate();
        let entries = self.get_file_data_entries();
        let target = if entries.contains(&cursor) {
            Some(cursor)
        } else {
            entries.into_iter().find(|e| e.is_version_of(version))
        };
        if let Some(target) = target {
            self.set_cursor(&target, false);
        }
    }

    /// Batocera's `moveToFolder(folder)`: enters a folder with children.
    fn move_to_folder(&mut self, folder: &FileDataRef) {
        if folder.get_children().is_empty() {
            return;
        }
        self.simple_mut().cursor_stack.push(folder.clone());
        self.populate_list(&folder.get_children_list_to_display());
        let cursor = self.get_cursor();
        self.set_cursor(&cursor, false);
        // Degauss: the folder's own screen rotation
        crate::app::views::folder_rotation::apply_for(Some(folder));
    }

    /// Back to the parent folder (`b`, or A on the `..` entry): true if
    /// in a sub-folder.
    fn go_back_folder(&mut self) -> bool {
        let Some(top) = self.simple().cursor_stack.last().cloned() else {
            return false;
        };
        let parent = top.get_parent().expect("a folder has a parent");
        self.simple_mut().cursor_stack.pop();
        self.populate_list(&parent.get_children_list_to_display());
        self.set_cursor(&top, false);
        Sound::get_from_theme(&self.get_theme(), self.get_name(), "back").play();
        // Degauss: the rotation of the folder now open
        crate::app::views::folder_rotation::apply_for(self.simple().cursor_stack.last());
        true
    }

    /// Batocera's `launchSelectedGame()`: A's short press.
    fn launch_selected_game(&mut self) {
        // Don't launch game if transition is still running
        if view_controller::get().is_animation_playing(0) {
            return;
        }

        let cursor = self.get_cursor();
        if !self.simple().cursor_stack.is_empty() && game_binding::is_parent_folder_entry(&cursor) {
            self.go_back_folder();
        } else if cursor.get_type() == FileType::Game {
            // Batocera: a game with several versions launches its default
            // one, or the controller lists them, the save states after
            let asks = cursor.has_versions() && cursor.asks_version_at_launch();
            let game = if asks {
                cursor
            } else {
                cursor.get_default_version()
            };
            if !asks && hooks::save_states().is_some_and(|s| s.is_enabled(&game) && s.launch(&game))
            {
                return;
            }
            Sound::get_from_theme(&self.get_theme(), self.get_name(), "launch").play();
            self.launch(&game);
        } else if cursor.get_type() == FileType::Folder {
            // it's a folder, or a personal folder's shortcut to a list
            if !personal_home::open_target(&cursor) {
                self.move_to_folder(&cursor);
            }
        }
    }

    /// Batocera's `showGamelistOptions()`: not during a relevance search
    /// (FIND SIMILAR GAMES).
    fn show_gamelist_options(&mut self) {
        let system = self.simple().root.get_system();
        if system.get_index().borrow().has_relevancy() {
            return;
        }
        Sound::get_from_theme(&self.get_theme(), self.get_name(), "menuOpen").play();
        // its constructor reads this view through the controller
        window::defer(move || {
            window::push_gui(gui_component::make(GuiGamelistOptions::new(&system)));
        });
    }

    /// Batocera's `showSelectedGameOptions()`: the game menu.
    fn show_selected_game_options(&mut self) {
        let Some(show) = hooks::game_options() else {
            return;
        };
        // (Batocera: a game with several versions has its default one's)
        let cursor = self.get_cursor().get_default_version();
        Sound::get_from_theme(&self.get_theme(), self.get_name(), "menuOpen").play();
        window::defer(move || show(&cursor));
    }

    /// Batocera's `cursorHasSaveStatesEnabled()`.
    fn cursor_has_save_states_enabled(&mut self) -> bool {
        let cursor = self.get_cursor();
        cursor.get_type() == FileType::Game
            && hooks::save_states_enabled(&cursor.get_default_version())
    }

    /// Batocera's `showSelectedGameSaveSnapshots()`.
    fn show_selected_game_save_snapshots(&mut self) {
        let cursor = self.get_cursor();
        if cursor.get_type() != FileType::Game {
            return;
        }
        // Batocera: the states of the default version, or of the one chosen
        // in the list of a game with several
        if cursor.has_versions() && cursor.asks_version_at_launch() {
            Sound::get_from_theme(&self.get_theme(), self.get_name(), "menuOpen").play();
            window::defer(move || {
                gui_game_versions::select_version(&cursor, |version| {
                    if let Some(states) = hooks::save_states().filter(|s| s.is_enabled(version)) {
                        states.show(version);
                    }
                });
            });
            return;
        }
        let game = cursor.get_default_version();
        if let Some(states) = hooks::save_states().filter(|s| s.is_enabled(&game)) {
            Sound::get_from_theme(&self.get_theme(), self.get_name(), "menuOpen").play();
            window::defer(move || states.show(&game));
        }
    }

    /// Batocera's `showQuickSearch()`: FILTER GAMES BY TEXT.
    fn show_quick_search(&mut self) {
        let system = self.simple().root.get_system();
        let search_text = system.get_index().borrow().get_text_filter().to_owned();

        let update_val = Rc::new(move |new_val: &str| {
            system
                .get_index()
                .borrow_mut()
                .set_text_filter(new_val, false);
            system.update_displayed_game_count();
            view_controller::get().reload_game_list_view_for(&system, false);
        });

        window::defer(move || {
            window::push_gui(gui_component::make(GuiTextEditPopup::new(
                tr("FILTER GAMES BY TEXT"),
                &search_text,
                update_val,
                false,
            )));
        });
    }

    /// Batocera's `toggleFavoritesFilter()`: favorites only, or
    /// every game again.
    fn toggle_favorites_filter(&mut self) {
        let cursor = self.get_cursor();
        let mut system = cursor.get_system();
        if system.is_group_child_system() {
            system = system.get_parent_group_system();
        }

        {
            let mut index = system.get_index().borrow_mut();
            if index.get_filter(FilterIndexType::FavoritesFilter).is_none() {
                index.set_filter(FilterIndexType::FavoritesFilter, &["TRUE".to_owned()]);
            } else {
                index.set_filter(FilterIndexType::FavoritesFilter, &[]);
            }
        }
        system.update_displayed_game_count();

        reload_after_input(self.id(), &self.simple().root.get_system(), &system);
    }

    /// Batocera's `moveToRandomGame()`: a random entry among the
    /// displayed ones.
    fn move_to_random_game(&mut self) {
        let list = self.get_file_data_entries();
        if list.is_empty() {
            return;
        }
        let target = system_data::with_urng(|rng| rng.random_range(0..list.len()));
        self.set_cursor(&list[target], false);
    }

    /// Batocera's `getEntriesLetters()`: the first letters of the games
    /// shown, sorted (the jumps read them in place: [`letters_of`]).
    #[cfg(test)]
    fn get_entries_letters(&self) -> Vec<String> {
        letters_of(&self.get_file_data_entries())
    }

    /// Batocera's `moveToLetter(letter)`, in the entries `files` already
    /// read: the first entry of the last run of entries starting with
    /// `letter`.
    fn move_to_letter_in(&mut self, files: &[FileDataRef], letter: &str) -> bool {
        if let Some(i) = letter_position(files, letter) {
            self.set_cursor(&files[i], false);
            return true;
        }

        false
    }

    /// Batocera's `moveToLetterByOffset(offset)`: the previous or
    /// next letter, wrapping. (The entries are read once for both
    /// passes.)
    fn move_to_letter_by_offset(&mut self, offset: i32) {
        let files = self.get_file_data_entries();
        let letters = letters_of(&files);
        if letters.is_empty() {
            return;
        }

        let cursor = self.get_cursor();
        // Korean supports chosung search only: a vowel starts at the first letter
        let cur_letter = name_letter(&cursor.get_name()).unwrap_or_else(|| letters[0].clone());

        if let Some(pos) = letters.iter().position(|l| *l == cur_letter) {
            let mut index = pos as i32 + offset;
            if index < 0 {
                index = letters.len() as i32 - 1;
            } else if index >= letters.len() as i32 {
                index = 0;
            }
            let letter = letters[index as usize].clone();
            self.move_to_letter_in(&files, &letter);
        }
    }

    /// The `b` button: Batocera's `goBack()`.
    fn go_back(&mut self) {
        // Degauss: back to the personal folder this list was opened from
        let simple = self.simple();
        if personal_home::go_back(&simple.root.get_system(), simple.cursor_stack.last()) {
            self.on_focus_lost();
            return;
        }
        if self.go_back_folder() {
            return;
        }
        self.on_focus_lost();
        let mut system_to_view = self.get_cursor().get_system();
        if system_to_view.is_group_child_system() {
            system_to_view = system_to_view.get_parent_group_system();
        } else if system_to_view.is_collection() {
            system_to_view = collection_system_manager::get_system_to_view(&system_to_view);
        }
        // the controller is dispatching this input to us
        window::defer(move || {
            view_controller::get().go_to_system_view(&system_to_view);
        });
    }

    /// The long presses of Batocera's `ISimpleGameListView::update`, run
    /// after the children's update.
    fn simple_update_long_presses(&mut self, delta_time: i32) {
        if self.simple_mut().ok_button.is_long_pressed(delta_time) {
            if settings::get_bool("GameOptionsAtNorth") {
                self.show_selected_game_save_snapshots();
            } else {
                self.show_selected_game_options();
            }
            return;
        }

        if self.simple_mut().select_button.is_long_pressed(delta_time) {
            self.toggle_favorites_filter();
            return;
        }

        if self.simple_mut().y_button.is_long_pressed(delta_time) {
            self.move_to_random_game();
            return;
        }

        if self.simple_mut().x_button.is_long_pressed(delta_time) {
            let kid = ui_mode_controller::is_ui_mode_kid();
            if kid && self.cursor_has_save_states_enabled() {
                // GameOptionsAtNorth: X opens the game menu
                if settings::get_bool("GameOptionsAtNorth") {
                    self.show_selected_game_options();
                } else {
                    self.show_selected_game_save_snapshots();
                }
            } else if !kid {
                let system = self.simple().root.get_system();
                if system.is_game_system() || system.is_group_system() {
                    let cursor = self.get_cursor();
                    collection_system_manager::toggle_game_in_collection_named(
                        &cursor,
                        "Favorites",
                    );
                }
            }
        }
    }

    /// `ISimpleGameListView::input`, with Batocera's buttons (see the
    /// module documentation).
    fn simple_input(&mut self, config: &InputConfig, input: Input) -> bool {
        if self.simple_mut().ok_button.is_short_pressed(config, input) {
            self.launch_selected_game();
            return true;
        }

        if self.simple_mut().y_button.is_short_pressed(config, input) {
            let system = self.simple().root.get_system();
            if collection_system_manager::is_editing()
                && !ui_mode_controller::is_ui_mode_kid()
                && system.is_game_system()
            {
                // ES's collection edit mode (kept): Y adds or removes the game
                self.toggle_in_edited_collection();
            } else {
                self.show_quick_search();
            }
            return true;
        }

        if self.simple_mut().x_button.is_short_pressed(config, input) {
            if settings::get_bool("GameOptionsAtNorth") {
                self.show_selected_game_options();
            } else {
                self.show_selected_game_save_snapshots();
            }
            return true;
        }

        if !ui_mode_controller::is_ui_mode_kid()
            && self
                .simple_mut()
                .select_button
                .is_short_pressed(config, input)
        {
            self.show_gamelist_options();
            return true;
        }

        if config.is_mapped_to(crate::core::input_config::button_ok(), input)
            || config.is_mapped_to(crate::core::input_config::button_x(), input)
            || config.is_mapped_to(crate::core::input_config::button_y(), input)
            || config.is_mapped_to("select", input)
        {
            if input.value != 0 {
                // the long press needs one frame after the hold time
                power_saver::wake_in(HOLD_TIME);
            }
            return true;
        }

        if input.value != 0 {
            if config.is_mapped_to(L3, input) {
                self.show_selected_game_save_snapshots();
                return true;
            }

            let quick_system_select = settings::get_bool("QuickSystemSelect");
            let quick_jump_letter = settings::get_bool("QuickJumpLetter");
            if config.is_mapped_to(crate::core::input_config::button_back(), input) {
                self.go_back();
                return true;
            } else if (quick_system_select
                && config.is_mapped_like(self.get_quick_system_select_right_button(), input))
                || (!quick_jump_letter && config.is_mapped_like(R2, input))
            {
                self.on_focus_lost();
                window::defer(|| view_controller::get().go_to_next_game_list());
                return true;
            } else if (quick_system_select
                && config.is_mapped_like(self.get_quick_system_select_left_button(), input))
                || (!quick_jump_letter && config.is_mapped_like(L2, input))
            {
                self.on_focus_lost();
                window::defer(|| view_controller::get().go_to_prev_game_list());
                return true;
            } else if quick_jump_letter && config.is_mapped_like(L2, input) {
                self.move_to_letter_by_offset(-1);
                return true;
            } else if quick_jump_letter && config.is_mapped_like(R2, input) {
                self.move_to_letter_by_offset(1);
                return true;
            }
        }

        let cursor = self.get_cursor();
        let system = self.simple().root.get_system();
        // ES quirk: the root always has a system; the "NULL" branch is dead.
        scripting::fire_event(
            "game-select",
            &[
                system.get_name(),
                cursor.get_path(),
                &cursor.get_name(),
                "input",
            ],
        );
        let root = self.simple().root.clone();
        i_game_list_view::input(self, &root, config, input)
            || self.simple_input_children(config, input)
    }

    /// ES's `y` in collection edit mode: the game is added to or removed
    /// from the collection being edited. The collection manager updates
    /// the views (this one included) through the controller: toggle right
    /// after this input. ES fires "game-select" when the toggle does not
    /// happen.
    fn toggle_in_edited_collection(&mut self) {
        let cursor = self.get_cursor();
        let system_name = self.simple().root.get_system().get_name().to_owned();
        window::defer(move || {
            if !collection_system_manager::toggle_game_in_collection(&cursor) {
                scripting::fire_event(
                    "game-select",
                    &[&system_name, cursor.get_path(), &cursor.get_name(), "input"],
                );
            }
        });
    }

    /// Batocera's `getHelpPrompts()`.
    fn simple_get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts: Vec<HelpPrompt> = Vec::new();
        let p = |button: &str, text: &str| (button.to_owned(), text.to_owned());

        let (w, h) = (renderer::get_screen_width(), renderer::get_screen_height());
        if h > 0 && w as f32 / h as f32 > 1.4 {
            if settings::get_bool("QuickSystemSelect")
                && self.get_quick_system_select_left_button() == "left"
            {
                prompts.push(p("left/right", "system"));
            }
            prompts.push(p("up/down", "choose"));
        }

        let invert_north_button = settings::get_bool("GameOptionsAtNorth");
        let kid = ui_mode_controller::is_ui_mode_kid();

        prompts.push(p(crate::core::input_config::button_back(), "back"));

        if hooks::game_options().is_none() {
            // without the game menu, A only launches
            prompts.push(p(crate::core::input_config::button_ok(), "launch"));
        } else if invert_north_button {
            prompts.push(p(
                crate::core::input_config::button_ok(),
                // Batocera's msgid ("savestates (hold)" had no translation)
                "save states (hold)",
            ));
        } else {
            prompts.push(p(
                crate::core::input_config::button_ok(),
                "game options (hold)",
            ));
        }

        if !kid {
            prompts.push(p("select", "options"));
        }

        if self.cursor_has_save_states_enabled() {
            // Batocera's `_("SAVE STATES") + "/" + _("FAVORITE")`: each
            // part translated with Batocera's msgid (the whole
            // "savestates/favorite" had no translation and showed in
            // English; "favorite" is FAVORI, Batocera's FAVORITE FAVORIS)
            let first = if invert_north_button {
                tr("GAME OPTIONS")
            } else {
                tr("SAVE STATES")
            };
            if kid {
                prompts.push(p("x", first));
            } else {
                prompts.push(p("x", &format!("{first}/{}", tr("FAVORITE"))));
            }
        } else if !kid {
            prompts.push(p("x", tr("FAVORITE")));
        }

        let system = self.simple().root.get_system();
        if collection_system_manager::is_editing() && !kid && system.is_game_system() {
            // ES's collection edit mode (kept)
            prompts.push(p("y", &collection_system_manager::get_editing_collection()));
        } else {
            // Batocera's `_("SEARCH") + "/" + _("RANDOM")` (RECHERCHER where
            // "search/random" is RECHERCHE)
            prompts.push(p("y", &format!("{}/{}", tr("SEARCH"), tr("RANDOM"))));
        }

        prompts
    }

    /// Batocera's `onAction(action)`: the actions of theme elements
    /// (`action` property) and mouse clicks. True if `action` is known.
    fn on_action(&mut self, action: &str) -> bool {
        let media = |action: MediaAction, this: &mut Self| {
            if let Some(view) = hooks::media_viewer() {
                let game = this.get_cursor();
                window::defer(move || view(&game, action));
            }
        };
        match action {
            "back" => self.go_back(),
            "options" => self.show_gamelist_options(),
            "gameoptions" => self.show_selected_game_options(),
            "launch" => self.launch_selected_game(),
            "search" => self.show_quick_search(),
            "savestates" => self.show_selected_game_save_snapshots(),
            "favorite" => self.toggle_favorites_filter(),
            "random" => self.move_to_random_game(),
            "video" => media(MediaAction::Video, self),
            "manual" => media(MediaAction::Manual, self),
            "map" => media(MediaAction::Map, self),
            "medias" => media(MediaAction::Medias, self),
            "cheevos" => media(MediaAction::Cheevos, self),
            _ => return false,
        }
        true
    }

    /// Degauss's hold shortcuts in a game list (`GuiComponent::hold_shortcut`,
    /// see `hold_shortcuts`): whether `shortcut` can do something here, or
    /// does it with `run`. What it does is what the game list already
    /// does for the matching button: the long presses of Y (random game)
    /// and X (favorite), A's game menu, Y's search, SELECT's options,
    /// QUICK JUMP LETTER's next letter; CHANGE GAMELIST VIEW STYLE steps
    /// UI SETTINGS' row.
    fn simple_hold_shortcut(&mut self, shortcut: &str, run: bool) -> bool {
        let kid = ui_mode_controller::is_ui_mode_kid();
        match shortcut {
            "view" => {
                let theme = self.simple().theme.clone();
                let styles =
                    crate::app::guis::gui_theme_configuration::gamelist_view_styles(Some(&theme));
                if styles.len() < 2 {
                    return false;
                }
                if run {
                    let current = settings::get_string("GamelistViewStyle");
                    let next = styles
                        .iter()
                        .position(|(value, _)| *value == current)
                        .map_or(1, |i| (i + 1) % styles.len());
                    settings::set_string("GamelistViewStyle", &styles[next].0);
                    settings::save_file();
                    // the controller is dispatching to this view
                    window::defer(|| view_controller::get().reload_all(false));
                }
                true
            }
            "random" => {
                if self.get_file_data_entries().is_empty() {
                    return false;
                }
                if run {
                    self.move_to_random_game();
                }
                true
            }
            "randomfavorite" => super::super::hold_shortcuts::show_random_favorite(run),
            "favorite" => {
                let system = self.simple().root.get_system();
                let cursor = self.get_cursor();
                if kid
                    || cursor.get_type() != FileType::Game
                    || !(system.is_game_system() || system.is_group_system())
                {
                    return false;
                }
                if run {
                    collection_system_manager::toggle_game_in_collection_named(
                        &cursor,
                        "Favorites",
                    );
                }
                true
            }
            "gameoptions" => {
                if hooks::game_options().is_none() || self.get_cursor().get_type() != FileType::Game
                {
                    return false;
                }
                if run {
                    self.show_selected_game_options();
                }
                true
            }
            "search" => {
                if run {
                    self.show_quick_search();
                }
                true
            }
            "letter" => {
                if letters_of(&self.get_file_data_entries()).is_empty() {
                    return false;
                }
                if run {
                    self.move_to_letter_by_offset(1);
                }
                true
            }
            "options" => {
                if kid {
                    return false;
                }
                if run {
                    self.show_gamelist_options();
                }
                true
            }
            _ => false,
        }
    }

    /// The actions Batocera attaches to the view's help prompts
    /// (`HelpPrompt::action`, run by a click on the prompt): B goes
    /// back, A opens the game menu or the save states (what its long press
    /// does), SELECT the list options, X the save states or the game menu,
    /// Y the quick search. False for a prompt without one.
    fn simple_help_prompt_action(&mut self, button: &str) -> bool {
        let invert = settings::get_bool("GameOptionsAtNorth");
        let kid = ui_mode_controller::is_ui_mode_kid();
        if button == crate::core::input_config::button_back() {
            self.go_back();
        } else if button == crate::core::input_config::button_ok() {
            if hooks::game_options().is_none() {
                return false;
            }
            if invert {
                self.show_selected_game_save_snapshots();
            } else {
                self.show_selected_game_options();
            }
        } else {
            match button {
                "select" if !kid => self.show_gamelist_options(),
                "x" if self.cursor_has_save_states_enabled() => {
                    if invert {
                        self.show_selected_game_options();
                    } else {
                        self.show_selected_game_save_snapshots();
                    }
                }
                "y" if !(collection_system_manager::is_editing()
                    && !kid
                    && self.simple().root.get_system().is_game_system()) =>
                {
                    self.show_quick_search();
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether a watched button is held: the view needs frames (for its
    /// long press) only then.
    #[cfg(test)]
    fn is_button_held(&self) -> bool {
        let s = self.simple();
        s.ok_button.is_held()
            || s.x_button.is_held()
            || s.y_button.is_held()
            || s.select_button.is_held()
    }
}

/// Batocera's `onLongMouseClick` of the game lists: a press held on
/// a row or a tile is the long press of A (the game menu, or the save
/// states with `GameOptionsAtNorth`), run by the shown view.
pub fn long_mouse_click() {
    if let Some(top) = window::peek_gui() {
        top.borrow_mut()
            .help_prompt_action(crate::core::input_config::button_ok());
    }
}

/// `ViewController::get()->reloadGameListView(system)` from the view of
/// `own`: this view is busy, so it reloads once the current event ends.
fn reload_after_input(
    view: gui_component::ComponentId,
    own: &SystemDataRef,
    system: &SystemDataRef,
) {
    if Rc::ptr_eq(own, system) {
        view_controller::get().request_reload_game_list_view(view, false);
    } else {
        let system = system.clone();
        window::defer(move || view_controller::get().reload_game_list_view_for(&system, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_names() {
        assert_eq!(name_letter("zelda").as_deref(), Some("Z"));
        assert_eq!(name_letter("1942").as_deref(), Some("1"));
        assert_eq!(name_letter("élan").as_deref(), Some("É"));
        assert_eq!(name_letter(""), None);
        // Hangul: the initial consonant of a syllable, a consonant itself
        assert_eq!(name_letter("한국").as_deref(), Some("ㅎ"));
        assert_eq!(name_letter("가").as_deref(), Some("ㄱ"));
        assert_eq!(name_letter("ㄲ").as_deref(), Some("ㄲ"));
        // vowels: chosung search only
        assert_eq!(name_letter("ㅏ"), None);
    }

    /// Degauss: every game list view gives the folder it shows (folder
    /// rotation) and runs the hold shortcuts of the game lists.
    #[test]
    fn every_view_gives_its_open_folder_and_hold_shortcuts() {
        use super::super::basic_game_list_view::BasicGameListView;
        use super::super::carousel_game_list_view::CarouselGameListView;
        use super::super::detailed_game_list_view::DetailedGameListView;
        use super::super::grid_game_list_view::GridGameListView;
        use super::super::video_game_list_view::VideoGameListView;
        use crate::app::views::view_controller::test_util::{add_system, key, keyboard, setup};

        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        settings::set_bool("ShowParentFolder", false);
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"gamecarousel\">\
             <gamecarousel name=\"gamecarousel\"><type>horizontal</type>\
             <imageSource>text</imageSource></gamecarousel></view></theme>",
        );
        let s = add_system(&env, "nes", &["a.nes", "sub/b.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        let root = s.get_root_folder().clone();
        let sub = root
            .get_children()
            .iter()
            .find(|f| f.get_name() == "sub")
            .cloned()
            .unwrap();
        let b = sub.get_children()[0].clone();
        // A asks the controller whether a transition is running
        crate::app::views::view_controller::init();
        let config = keyboard();
        let views: [Box<dyn IGameListView>; 5] = [
            Box::new(BasicGameListView::new(&root)),
            Box::new(CarouselGameListView::new(&root)),
            Box::new(DetailedGameListView::new(&root)),
            Box::new(GridGameListView::new(&root)),
            Box::new(VideoGameListView::new(&root)),
        ];
        for mut v in views {
            v.set_theme(&s.get_theme());
            let name = v.get_name();
            assert!(v.open_folder().is_none(), "{name}");
            // A on the folder: into it
            v.set_cursor(&sub, false);
            assert!(v.open_folder().is_none(), "{name}");
            v.input(&config, key("a", 1));
            v.input(&config, key("a", 0));
            assert!(v.open_folder() == Some(sub.clone()), "{name}");
            // RANDOM GAME: the folder's only game
            assert!(v.hold_shortcut("random", true), "{name}");
            assert!(v.get_cursor() == b, "{name}");
            assert!(!v.hold_shortcut("bogus", true), "{name}");
        }
        settings::set_bool("ShowParentFolder", true);
    }
}
