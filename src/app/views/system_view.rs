//! Port of `es-app/src/views/SystemView.{h,cpp}`: the system carousel.
//!
//! `SystemView` derives from `IList<SystemViewData, SystemData*>` in ES; here
//! it embeds an [`IList`] and implements [`IListComponent`] (see
//! `core::components::i_list`).
//!
//! The values ES's animations write (`mCamOffset`, `mExtrasCamOffset`,
//! `mExtrasFadeOpacity`, `mSystemInfo`'s opacity) are shared `Rc<Cell<_>>` /
//! `Rc<RefCell<_>>` captured by the animation closures. The finished
//! callback of the system info fade-out reads the selected system: it
//! records the game count in a shared cell and the text is set right after
//! the animations advanced in `update`, which is where ES's callback runs.
//!
//! # Batocera
//!
//! ES's rendering is kept; Batocera's behavior is added (see
//! `docs/porting/batocera-views.md`):
//! * transitions: `TransitionStyle` `auto` is the theme's system view
//!   transition (`extraTransition`, the carousel's `defaultTransition`),
//!   else `slide`; `fade & slide` plays ES's fade
//!   ([`system_view_transition_style`]);
//! * navigation (N5): L2 / R2 move by one system, up / down (left / right
//!   on a vertical carousel, with `QuickSystemSelect`) and L1 / R1 jump to
//!   the next manufacturer or hardware group (by ten without system
//!   metadata), B opens a side bar listing the groups;
//! * Y (F7): a quick search of every game (the "all games" collection),
//!   a random system when that collection is off or on a long press;
//! * the focused system's media folders are listed in the background.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use crate::app::guis::gui_settings::{self, GuiSettings};
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::app::system_random_playlist::SystemRandomPlaylist;
use crate::app::views::gamelist::game_binding::SystemBindingSource;
use crate::app::views::gamelist::i_game_list_view::input_children;
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::core::animations::{Animation, LambdaAnimation};
use crate::core::audio_manager;
use crate::core::backend::keycodes::SDLK_r;
use crate::core::backend::keymod;
use crate::core::components::i_list::{
    CursorState, Entry, IList, IListComponent, LIST_SCROLL_STYLE_SLOW, ListLoopType,
};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::theme_ext::BoundComponents;
use crate::core::components::video_component::{M3uVideoPlaylist, VideoComponent, VideoPlaylist};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, animate_flags,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::locale::{self, tr};
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::multi_state_input::{HOLD_TIME, MultiStateInput};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, Font, font_size_large, font_size_medium, font_size_small,
};
use crate::core::resources::resource_manager;
use crate::core::sound::Sound;
use crate::core::theme_data::{self, ThemeData, ThemeElement, theme_flags};
use crate::core::utils::file_system_util;
use crate::core::{input_manager, power_saver, scripting, settings, text_to_speech, window};

/// Batocera's system view transition: `TransitionStyle`, where `auto` (or
/// an empty value) is `theme_transition` (the theme's system view
/// transition) when it is one of `instant`, `fade`, `slide`,
/// `fade & slide`, else `slide`. ES's system view has no
/// `fade & slide`: it plays the fade.
pub fn system_view_transition_style(theme_transition: &str) -> String {
    let mut transition_style = settings::get_string("TransitionStyle");
    if transition_style.is_empty() || transition_style == "auto" {
        transition_style = match theme_transition {
            "instant" | "fade" | "slide" | "fade & slide" => theme_transition.to_owned(),
            _ => "slide".to_owned(),
        };
    }
    if transition_style == "fade & slide" {
        transition_style = "fade".to_owned();
    }
    transition_style
}

/// `_moveCursorInRange`: `value` moved by `count` in a ring of `size`
/// (Batocera bug fixed: a move of ten or more is wrapped only forward, a
/// backward one could leave the range on short lists; neither moves now).
fn move_cursor_in_range(value: &mut i32, count: i32, size: i32) {
    if count.abs() >= size {
        return;
    }

    *value = (*value + count).rem_euclid(size);
}

/// The system view's navigation groups (N5), from `SortSystems`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemGroup {
    Letter,
    Manufacturer,
    Hardware,
    Decade,
}

impl SystemGroup {
    /// The grouping of the side bar for the current `SortSystems`, when
    /// the systems have metadata.
    fn for_navigation_bar() -> Option<Self> {
        if !system_data::is_manufacturer_supported() {
            return None;
        }
        match settings::get_string("SortSystems").as_str() {
            "alpha" => Some(Self::Letter),
            "manufacturer" | "subgroup" => Some(Self::Manufacturer),
            "hardware" | "hardware-year" => Some(Self::Hardware),
            "releaseDate" => Some(Self::Decade),
            _ => None,
        }
    }

    /// The grouping of the fast moves for the current `SortSystems`.
    fn for_fast_moves() -> Option<Self> {
        if !system_data::is_manufacturer_supported() {
            return None;
        }
        match settings::get_string("SortSystems").as_str() {
            "manufacturer" => Some(Self::Manufacturer),
            "hardware" | "hardware-year" => Some(Self::Hardware),
            _ => None,
        }
    }

    /// The side bar's title.
    fn title(self) -> &'static str {
        match self {
            Self::Letter => tr("GO TO LETTER"),
            Self::Manufacturer => tr("GO TO MANUFACTURER"),
            Self::Hardware => tr("GO TO HARDWARE"),
            Self::Decade => tr("GO TO DECADE"),
        }
    }

    /// The group of `system`.
    fn key(self, system: &SystemData) -> String {
        match self {
            Self::Letter => {
                if system.is_collection() {
                    return "COLLECTIONS".to_owned();
                }
                system
                    .get_full_name()
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().collect())
                    .unwrap_or_default()
            }
            Self::Manufacturer => system.get_system_metadata_or_default().manufacturer,
            Self::Hardware => system.get_system_metadata_or_default().hardware_type,
            Self::Decade => {
                let year = system.get_system_metadata_or_default().release_year;
                if year == 0 {
                    "Unknown".to_owned()
                } else {
                    format!("{}'s", (year / 10) * 10)
                }
            }
        }
    }
}

// buffer values for scrolling velocity (left, stopped, right)
const LOGO_BUFFERS_LEFT: [i32; 3] = [-5, -2, -1];
const LOGO_BUFFERS_RIGHT: [i32; 3] = [1, 2, 5];

/// `enum CarouselType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarouselType {
    Horizontal = 0,
    Vertical = 1,
    VerticalWheel = 2,
    HorizontalWheel = 3,
}

/// `struct SystemViewData`.
pub struct SystemViewData {
    pub logo: ComponentRef,
    pub background_extras: Vec<ComponentRef>,
    /// Batocera themes (V12): the extras bound to the system, re-bound
    /// when it is selected (empty otherwise: nothing to do).
    pub bound_extras: BoundComponents,
    /// Batocera themes: the extras are shown (`onShow`, their storyboards
    /// start) while the system is selected and hidden otherwise
    /// (`activateExtras`); ES never shows or hides them.
    pub activate_extras: bool,
}

/// `struct SystemViewCarousel`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemViewCarousel {
    pub r#type: CarouselType,
    pub pos: Vec2,
    pub size: Vec2,
    pub origin: Vec2,
    pub logo_scale: f32,
    pub logo_rotation: f32,
    pub logo_rotation_origin: Vec2,
    pub logo_alignment: Alignment,
    pub color: u32,
    pub color_end: u32,
    pub color_gradient_horizontal: bool,
    /// number of logos shown on the carousel
    pub max_logo_count: i32,
    pub logo_size: Vec2,
    pub z_index: f32,
}

impl Default for SystemViewCarousel {
    /// ES leaves the struct uninitialized until `getDefaultElements`.
    fn default() -> Self {
        Self {
            r#type: CarouselType::Horizontal,
            pos: Vec2::ZERO,
            size: Vec2::ZERO,
            origin: Vec2::ZERO,
            logo_scale: 0.0,
            logo_rotation: 0.0,
            logo_rotation_origin: Vec2::ZERO,
            logo_alignment: Alignment::Center,
            color: 0,
            color_end: 0,
            color_gradient_horizontal: false,
            max_logo_count: 0,
            logo_size: Vec2::ZERO,
            z_index: 0.0,
        }
    }
}

/// `class SystemView : public IList<SystemViewData, SystemData*>`.
pub struct SystemView {
    base: GuiComponentBase,
    list: IList<SystemViewData, SystemDataRef>,

    carousel: SystemViewCarousel,
    system_info: Rc<RefCell<TextComponent>>,
    scroll_sound: String,

    // unit is list index
    cam_offset: Rc<Cell<f32>>,
    extras_cam_offset: Rc<Cell<f32>>,
    extras_fade_opacity: Rc<Cell<f32>>,

    view_needs_reload: bool,
    showing: bool,

    /// Set by the finished callback of the system info fade-out (the game
    /// count it captured); served right after the animations advanced.
    info_text_pending: Rc<Cell<Option<u32>>>,

    /// Batocera's `mExtraTransitionType`: the theme's system view
    /// transition (empty for a RetroPie theme).
    extra_transition: String,
    /// Batocera's `mYButton`: quick search, random system on a long press.
    y_button: MultiStateInput,
}

impl SystemView {
    /// `SystemView(window)`.
    ///
    /// ES leaves `mShowing` uninitialized until the first `onShow` /
    /// `onHide`; it starts `false` here.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut s = Self {
            base: GuiComponentBase::new(),
            list: IList::new(&LIST_SCROLL_STYLE_SLOW, ListLoopType::AlwaysLoop),
            carousel: SystemViewCarousel::default(),
            system_info: gui_component::make(TextComponent::with_text(
                tr("SYSTEM INFO"),
                Font::get(font_size_small() as i32, Font::get_default_path()),
                0x33333300,
                Alignment::Center,
            )),
            scroll_sound: String::new(),
            cam_offset: Rc::new(Cell::new(0.0)),
            extras_cam_offset: Rc::new(Cell::new(0.0)),
            extras_fade_opacity: Rc::new(Cell::new(0.0)),
            view_needs_reload: true,
            showing: false,
            info_text_pending: Rc::new(Cell::new(None)),
            extra_transition: String::new(),
            y_button: MultiStateInput::new("y"),
        };

        s.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        s.populate();
        s
    }

    fn populate(&mut self) {
        self.list.entries.clear();

        for it in system_data::system_vector() {
            let theme = it.get_theme();

            if self.view_needs_reload {
                self.get_view_elements(&theme);
            }

            if it.is_visible() {
                let mut logo: Option<ComponentRef> = None;

                // make logo
                if let Some(logo_elem) = theme.get_element("system", "logo", "image") {
                    // ES bug fixed: ES reads `path` unchecked (an exception,
                    // so a crash, when the element has none: Batocera's
                    // dialect leaves it out when the file is missing); no
                    // path is no logo, so the default or the name's text
                    let path = if logo_elem.has("path") {
                        logo_elem.get_string("path")
                    } else {
                        ""
                    };
                    let default_path = if logo_elem.has("default") {
                        logo_elem.get_string("default")
                    } else {
                        ""
                    };
                    if (!path.is_empty() && resource_manager::file_exists(path))
                        || (!default_path.is_empty() && resource_manager::file_exists(default_path))
                    {
                        let mut l = ImageComponent::new_ex(false, false);
                        l.set_max_size_v(self.carousel.logo_size * self.carousel.logo_scale);
                        // Batocera's carousel logos are linear textures
                        // (`CarouselComponent::ensureLogo`); only its
                        // rendering filters them
                        l.set_is_linear(true);
                        l.apply_theme(
                            &theme,
                            "system",
                            "logo",
                            theme_flags::PATH | theme_flags::COLOR,
                        );
                        l.set_rotate_by_target_size(true);
                        logo = Some(gui_component::make(l));
                    }
                }
                let logo = match logo {
                    Some(logo) => logo,
                    None => {
                        // no logo in theme; use text (Batocera: with a
                        // `batocera` theme on a small output, the medium
                        // font)
                        let font_size =
                            if theme.is_batocera() && theme_data::environment().small_screen {
                                font_size_medium()
                            } else {
                                font_size_large()
                            };
                        let mut text = TextComponent::with_text(
                            it.get_name(),
                            Font::get(font_size as i32, Font::get_default_path()),
                            0x000000FF,
                            Alignment::Center,
                        );
                        text.set_size_v(self.carousel.logo_size * self.carousel.logo_scale);
                        text.apply_theme(
                            &it.get_theme(),
                            "system",
                            "logoText",
                            theme_flags::FONT_PATH
                                | theme_flags::FONT_SIZE
                                | theme_flags::COLOR
                                | theme_flags::FORCE_UPPERCASE
                                | theme_flags::LINE_SPACING
                                | theme_flags::TEXT,
                        );

                        if self.carousel.r#type == CarouselType::Vertical
                            || self.carousel.r#type == CarouselType::VerticalWheel
                        {
                            text.set_horizontal_alignment(self.carousel.logo_alignment);
                            text.set_vertical_alignment(Alignment::Center);
                        } else {
                            text.set_horizontal_alignment(Alignment::Center);
                            text.set_vertical_alignment(self.carousel.logo_alignment);
                        }
                        gui_component::make(text)
                    }
                };

                {
                    let mut l = logo.borrow_mut();
                    if self.carousel.r#type == CarouselType::Vertical
                        || self.carousel.r#type == CarouselType::VerticalWheel
                    {
                        if self.carousel.logo_alignment == Alignment::Left {
                            l.set_origin(0.0, 0.5);
                        } else if self.carousel.logo_alignment == Alignment::Right {
                            l.set_origin(1.0, 0.5);
                        } else {
                            l.set_origin(0.5, 0.5);
                        }
                    } else if self.carousel.logo_alignment == Alignment::Top {
                        l.set_origin(0.5, 0.0);
                    } else if self.carousel.logo_alignment == Alignment::Bottom {
                        l.set_origin(0.5, 1.0);
                    } else {
                        l.set_origin(0.5, 0.5);
                    }

                    let denormalized = self.carousel.logo_size * l.get_origin();
                    l.set_position(denormalized.x, denormalized.y, 0.0);
                }

                // make background extras
                let mut background_extras = ThemeData::make_extras(&it.get_theme(), "system");

                // sort the extras by z-index
                background_extras.sort_by(|a, b| {
                    let (az, bz) = (a.borrow().get_z_index(), b.borrow().get_z_index());
                    az.partial_cmp(&bz).unwrap_or(Ordering::Equal)
                });

                let batocera = it.get_theme().is_batocera();
                if batocera {
                    set_video_playlists(&background_extras, &it);
                }
                let bound_extras = if batocera {
                    BoundComponents::collect(&background_extras)
                } else {
                    BoundComponents::default()
                };
                let e = Entry {
                    name: it.get_name().to_owned(),
                    object: it.clone(),
                    data: SystemViewData {
                        logo,
                        background_extras,
                        bound_extras,
                        activate_extras: batocera,
                    },
                };
                IListComponent::add(self, e);
            }
        }
        if self.list.entries.is_empty() {
            // Something is wrong, there is not a single system to show, check if UI mode is not full
            if !ui_mode_controller::is_ui_mode_full() {
                settings::set_string("UIMode", "Full");
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "The selected UI mode has nothing to show,\n returning to UI mode: FULL",
                ))));
            }
        }
    }

    /// `goToSystem(system, animate)`.
    pub fn go_to_system(&mut self, system: &SystemDataRef, animate: bool) {
        self.set_cursor_system(system);

        if !animate {
            self.base.finish_animation(0);
        }
    }

    /// `IList::setCursor(const UserData&)` (systems compare by pointer).
    fn set_cursor_system(&mut self, system: &SystemDataRef) -> bool {
        match self
            .list
            .entries
            .iter()
            .position(|e| Rc::ptr_eq(&e.object, system))
        {
            Some(i) => {
                self.set_cursor_index(i);
                true
            }
            None => false,
        }
    }

    /// `IList::getSelected()`: the system under the cursor.
    pub fn get_selected_system(&self) -> SystemDataRef {
        self.get_selected().clone()
    }

    /// Batocera's `updateExtraTextBinding`: the selected system's bound
    /// extras resolve their `{system:...}` bindings.
    fn update_extra_bindings(&self) {
        let Some(entry) = self.list.entries.get(self.list.cursor as usize) else {
            return;
        };
        if entry.data.bound_extras.is_empty() {
            return;
        }
        entry
            .data
            .bound_extras
            .update(&SystemBindingSource::new(entry.object.clone()));
    }

    /// Batocera's `activateExtras`: while the view shows, the selected
    /// system's extras are shown (their storyboards play) and the others
    /// hidden (paused). Only for Batocera themes.
    ///
    /// `hold_videos`: the cursor moves fast (a held direction past the
    /// first scroll tier): the selected system's videos wait until it
    /// stops (Batocera starts each one it passes).
    fn activate_extras(&self, hold_videos: bool) {
        let cursor = self.list.cursor as usize;
        for (i, entry) in self.list.entries.iter().enumerate() {
            if !entry.data.activate_extras {
                continue;
            }
            let show = i == cursor && self.showing;
            for extra in &entry.data.background_extras {
                let mut extra = extra.borrow_mut();
                if show && !(hold_videos && extra.as_any().is::<VideoComponent>()) {
                    extra.on_show();
                } else {
                    extra.on_hide();
                }
            }
        }
    }

    /// Batocera's `updateExtras`: `f` on every extra of a Batocera theme
    /// (ES's extras are never shown or hidden).
    fn update_extras(&self, mut f: impl FnMut(&mut dyn GuiComponent)) {
        for entry in &self.list.entries {
            if entry.data.activate_extras {
                for extra in &entry.data.background_extras {
                    f(&mut *extra.borrow_mut());
                }
            }
        }
    }

    /// Moves the cursor to the entry `index` (the side bar's choice).
    pub fn select_index(&mut self, index: usize) {
        if index < self.list.entries.len() {
            self.stop_scrolling(false);
            self.set_cursor_index(index);
        }
    }

    /// Batocera's `moveSelectionBy(count)`: the cursor moved by `count`
    /// entries, wrapping around.
    fn move_selection_by(&mut self, count: i32) {
        let n = self.list.entries.len() as i32;
        if n == 0 || count == 0 {
            return;
        }
        self.stop_scrolling(false);
        let cursor = (self.list.cursor + count).rem_euclid(n);
        self.set_cursor_index(cursor as usize);
    }

    /// Batocera's `moveCursorFast(forward)` (N5): the first system of the
    /// next (or previous) manufacturer or hardware group when the systems
    /// are sorted that way, else ten systems further.
    fn move_cursor_fast(&self, forward: bool) -> i32 {
        let cursor0 = self.list.cursor;
        let mut cursor = cursor0;
        let size = self.list.entries.len() as i32;
        if cursor < 0 || cursor >= size {
            return cursor;
        }

        let Some(group) = SystemGroup::for_fast_moves() else {
            move_cursor_in_range(&mut cursor, if forward { 10 } else { -10 }, size);
            return cursor;
        };

        let keys: Vec<String> = self
            .list
            .entries
            .iter()
            .map(|e| group.key(&e.object))
            .collect();
        let key = |i: i32| &keys[i as usize];

        let direction = if forward { 1 } else { -1 };
        let mut man = key(cursor0).clone();
        move_cursor_in_range(&mut cursor, direction, size);
        while cursor != cursor0 && *key(cursor) == man {
            move_cursor_in_range(&mut cursor, direction, size);
        }

        if !forward && cursor != cursor0 {
            // Find first item
            man = key(cursor).clone();
            while cursor != cursor0 && *key(cursor) == man {
                move_cursor_in_range(&mut cursor, -1, size);
            }
            move_cursor_in_range(&mut cursor, 1, size);
        }
        cursor
    }

    /// Batocera's `showQuickSearch()` (F7): searches every game (the
    /// "all games" collection's gamelist, filtered by the text).
    fn show_quick_search(all: SystemDataRef) {
        let update_val = Rc::new(move |new_val: &str| {
            {
                let mut index = all.get_index().borrow_mut();
                index.reset_filters();
                index.set_text_filter(new_val, false);
            }
            let all = all.clone();
            // the popup is handling this input
            window::defer(move || {
                let vc = view_controller::get();
                vc.reload_game_list_view_for(&all, false);
                vc.go_to_game_list(&all);
            });
        });
        let popup = gui_component::make(GuiTextEditPopup::new(
            tr("QUICK SEARCH"),
            "",
            update_val,
            false,
        ));
        // the window tells the GUIs below (this view) that it is covered:
        // after this input
        window::defer(move || window::push_gui(popup));
    }

    /// Batocera's `showNavigationBar()` (N5): a side bar listing the
    /// groups of the visible systems (letter, manufacturer, hardware or
    /// decade, after `SortSystems`); choosing one moves to its first
    /// system. False when the systems have no such grouping.
    fn show_navigation_bar(&mut self) -> bool {
        let Some(group) = SystemGroup::for_navigation_bar() else {
            return false;
        };

        self.stop_scrolling(false);

        let mut gs = GuiSettings::new_with_button(group.title(), "-----", None);
        let gs_id = gs.id();

        let keys: Vec<String> = self
            .list
            .entries
            .iter()
            .map(|e| group.key(&e.object))
            .collect();
        let sel = keys
            .get(self.list.cursor as usize)
            .cloned()
            .unwrap_or_default();

        let mut man = "*-*";
        for (idx, mf) in keys.iter().enumerate() {
            if man != mf.as_str() {
                let names: Vec<&str> = self
                    .list
                    .entries
                    .iter()
                    .zip(&keys)
                    .filter(|(_, k)| *k == mf)
                    .map(|(e, _)| e.object.get_full_name())
                    .collect();

                let func: Rc<dyn Fn()> = Rc::new(move || {
                    view_controller::get()
                        .get_system_list_view()
                        .borrow_mut()
                        .select_index(idx);
                    // the side bar is handling this input
                    window::defer(move || gui_settings::delete_gui(gs_id));
                });
                gs.add_with_description(mf, &names.join(", "), None, Some(func), sel == *mf, false);

                man = mf;
            }
        }

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let font = Font::get(font_size_medium() as i32, Font::get_default_path());
        let w = (sw * 0.5)
            .min(font.size_text("S", 1.5).x * 31.0)
            .max(sw / 3.0);
        {
            let menu = gs.menu().clone();
            let mut menu = menu.borrow_mut();
            menu.set_size(w, sh);
            // slides in from the left edge, fading in (Batocera's side
            // bar, with every theme: ES has none)
            menu.animate_to(
                Vec2::new(-w, 0.0),
                Vec2::ZERO,
                animate_flags::OPACITY | animate_flags::POSITION,
            );
        }

        let gs = gui_component::make(gs);
        // the window tells the GUIs below (this view) that it is covered:
        // after this input
        window::defer(move || window::push_gui(gs));
        true
    }

    /// Batocera's `onAction(action)`: the actions of theme elements (their
    /// `action` property) and mouse clicks on the system view. True if
    /// `action` is known. Batocera's `netplay` (its netplay lobby) is not
    /// part of MiSTerStation: unknown, as any other name.
    pub fn on_action(&mut self, action: &str) -> bool {
        match action {
            "navigationbar" | "back" => {
                self.show_navigation_bar();
            }
            "search" => {
                if let Some(all) = Self::all_games() {
                    Self::show_quick_search(all);
                }
            }
            "launch" | "open" => {
                self.stop_scrolling(false);
                let selected = self.get_selected().clone();
                // the caller (a click, a theme element) is up the stack
                window::defer(move || view_controller::get().go_to_game_list(&selected));
            }
            "random" => {
                if let Some(system) = SystemData::get_random_system() {
                    self.set_cursor_system(&system);
                }
            }
            "prev" => self.move_selection_by(-1),
            "next" => self.move_selection_by(1),
            // RetroAchievements (H3): the profile
            "cheevos" => {
                // the window tells the GUIs below (this view) that it is
                // covered: after this action
                window::defer(crate::app::guis::gui_retro_achievements::open_from_system_view);
            }
            _ => return false,
        }
        true
    }

    /// `SystemData::getSystem("all")`: the "all games" collection, if on.
    fn all_games() -> Option<SystemDataRef> {
        system_data::system_vector()
            .into_iter()
            .find(|s| s.is_collection() && s.get_name() == "all")
    }

    /// `onThemeChanged(theme)`.
    pub fn on_theme_changed(&mut self, _theme: &Rc<ThemeData>) {
        log::debug!("SystemView::onThemeChanged()");
        self.view_needs_reload = true;
        self.populate();
    }

    /// The carousel geometry the theme produced.
    pub fn carousel(&self) -> &SystemViewCarousel {
        &self.carousel
    }

    /// `mSystemInfo`.
    pub fn system_info(&self) -> &Rc<RefCell<TextComponent>> {
        &self.system_info
    }

    /// The entries (systems with their logo and extras).
    pub fn entries(&self) -> &[Entry<SystemViewData, SystemDataRef>] {
        &self.list.entries
    }

    /// `mCamOffset`.
    pub fn cam_offset(&self) -> f32 {
        self.cam_offset.get()
    }

    /// `mExtrasCamOffset`.
    pub fn extras_cam_offset(&self) -> f32 {
        self.extras_cam_offset.get()
    }

    /// `mExtrasFadeOpacity`.
    pub fn extras_fade_opacity(&self) -> f32 {
        self.extras_fade_opacity.get()
    }

    /// `mShowing`.
    pub fn is_showing(&self) -> bool {
        self.showing
    }

    /// The text of the system info bar, set at the end of its fade-out.
    fn set_info_text(&mut self, game_count: u32) {
        let text = if !self.get_selected().is_game_system() {
            tr("CONFIGURATION").to_owned()
        } else {
            locale::fmt(
                locale::ngettext(
                    "{} GAME AVAILABLE",
                    "{} GAMES AVAILABLE",
                    u64::from(game_count),
                ),
                &[&game_count],
            )
        };

        self.system_info.borrow_mut().set_text(&text);
    }

    //  Get the ThemeElements that make up the SystemView.
    fn get_view_elements(&mut self, theme: &Rc<ThemeData>) {
        log::debug!("SystemView::getViewElements()");

        self.get_default_elements();
        self.extra_transition.clear();

        if !theme.has_view("system") {
            return;
        }

        if let Some(carousel_elem) = theme.get_element("system", "systemcarousel", "carousel") {
            self.get_carousel_from_theme(carousel_elem);
            // Batocera: <carousel><defaultTransition>
            if carousel_elem.has("defaultTransition") {
                self.extra_transition = carousel_elem.get_string("defaultTransition").to_owned();
            }
        }
        // Batocera: <view name="system" extraTransition="...">
        if let Some(info) = theme.view_info("system")
            && !info.extra_transition.is_empty()
        {
            self.extra_transition = info.extra_transition.clone();
        }

        if theme.get_element("system", "systemInfo", "text").is_some() {
            self.system_info.borrow_mut().apply_theme(
                theme,
                "system",
                "systemInfo",
                theme_flags::ALL,
            );
        }

        self.view_needs_reload = false;
    }

    /// The logo spacing and offsets of `renderCarousel` (the part of it
    /// that depends on the carousel type).
    fn carousel_layout(&self) -> (Vec2, f32, f32) {
        let c = &self.carousel;
        let cam_offset = self.cam_offset.get();
        let mut logo_spacing = Vec2::new(0.0, 0.0); // NB: logoSpacing will include the size of the logo itself as well!
        let x_off;
        let y_off;

        match c.r#type {
            CarouselType::VerticalWheel => {
                y_off = (c.size.y - c.logo_size.y) / 2.0 - (cam_offset * logo_spacing.y);
                x_off = if c.logo_alignment == Alignment::Left {
                    c.logo_size.x / 10.0
                } else if c.logo_alignment == Alignment::Right {
                    c.size.x - (c.logo_size.x * 1.1)
                } else {
                    (c.size.x - c.logo_size.x) / 2.0
                };
            }
            CarouselType::Vertical => {
                logo_spacing.y = ((c.size.y - (c.logo_size.y * c.max_logo_count as f32))
                    / (c.max_logo_count as f32))
                    + c.logo_size.y;
                y_off = (c.size.y - c.logo_size.y) / 2.0 - (cam_offset * logo_spacing.y);

                x_off = if c.logo_alignment == Alignment::Left {
                    c.logo_size.x / 10.0
                } else if c.logo_alignment == Alignment::Right {
                    c.size.x - (c.logo_size.x * 1.1)
                } else {
                    (c.size.x - c.logo_size.x) / 2.0
                };
            }
            CarouselType::HorizontalWheel => {
                // ES quirk: the wheels never set logoSpacing, so the logos
                // all sit at the center and only rotate around it.
                x_off = (c.size.x - c.logo_size.x) / 2.0 - (cam_offset * logo_spacing.y);
                y_off = if c.logo_alignment == Alignment::Top {
                    c.logo_size.y / 10.0
                } else if c.logo_alignment == Alignment::Bottom {
                    c.size.y - (c.logo_size.y * 1.1)
                } else {
                    (c.size.y - c.logo_size.y) / 2.0
                };
            }
            CarouselType::Horizontal => {
                logo_spacing.x = ((c.size.x - (c.logo_size.x * c.max_logo_count as f32))
                    / (c.max_logo_count as f32))
                    + c.logo_size.x;
                x_off = (c.size.x - c.logo_size.x) / 2.0 - (cam_offset * logo_spacing.x);

                y_off = if c.logo_alignment == Alignment::Top {
                    c.logo_size.y / 10.0
                } else if c.logo_alignment == Alignment::Bottom {
                    c.size.y - (c.logo_size.y * 1.1)
                } else {
                    (c.size.y - c.logo_size.y) / 2.0
                };
            }
        }
        (logo_spacing, x_off, y_off)
    }

    /// The logos `renderCarousel` draws: (entry index, logo transform
    /// relative to the carousel, scale, opacity, rotation in degrees for
    /// the wheels), in drawing order. Calls `f` for each.
    fn for_each_carousel_logo(
        &self,
        carousel_trans: &Transform,
        mut f: impl FnMut(usize, Transform, f32, u8, Option<f32>),
    ) {
        let (logo_spacing, x_off, y_off) = self.carousel_layout();
        let cam_offset = self.cam_offset.get();
        let n = self.list.entries.len() as i32;

        let center = cam_offset as i32;
        let logo_count = self.carousel.max_logo_count.min(n);

        // Adding texture loading buffers depending on scrolling speed and status
        let buffer_index = (self.get_scrolling_velocity() + 1) as usize;
        let mut buffer_left = LOGO_BUFFERS_LEFT[buffer_index];
        let mut buffer_right = LOGO_BUFFERS_RIGHT[buffer_index];
        if logo_count == 1 {
            buffer_left = 0;
            buffer_right = 0;
        }

        let mut i = center - logo_count / 2 + buffer_left;
        while i <= center + logo_count / 2 + buffer_right {
            let mut index = i;
            while index < 0 {
                index += n;
            }
            while index >= n {
                index -= n;
            }

            let mut logo_trans = *carousel_trans;
            logo_trans.translate(Vec3::new(
                i as f32 * logo_spacing.x + x_off,
                i as f32 * logo_spacing.y + y_off,
                0.0,
            ));

            let distance = i as f32 - cam_offset;

            let mut scale = 1.0 + ((self.carousel.logo_scale - 1.0) * (1.0 - distance.abs()));
            scale = self.carousel.logo_scale.min(scale.max(1.0));
            scale /= self.carousel.logo_scale;

            let mut opacity =
                math::round(0x80 as f32 + ((0xFF - 0x80) as f32 * (1.0 - distance.abs()))) as i32;
            opacity = opacity.max(0x80);

            let rotation = if self.carousel.r#type == CarouselType::VerticalWheel
                || self.carousel.r#type == CarouselType::HorizontalWheel
            {
                Some(self.carousel.logo_rotation * distance)
            } else {
                None
            };
            f(index as usize, logo_trans, scale, opacity as u8, rotation);
            i += 1;
        }
    }

    /// The transform of the carousel's top-left corner.
    fn carousel_trans(&self, trans: &Transform) -> Transform {
        // background box behind logos
        let mut carousel_trans = *trans;
        carousel_trans.translate(Vec3::new(self.carousel.pos.x, self.carousel.pos.y, 0.0));
        carousel_trans.translate(Vec3::new(
            -(self.carousel.origin.x * self.carousel.size.x),
            -(self.carousel.origin.y * self.carousel.size.y),
            0.0,
        ));
        carousel_trans
    }

    //  Render system carousel
    fn render_carousel(&mut self, trans: &Transform) {
        // background box behind logos
        let carousel_trans = self.carousel_trans(trans);

        let clip_pos = Vec2::new(
            carousel_trans.translation().x,
            carousel_trans.translation().y,
        );
        renderer::push_clip_rect(
            Vec2i::new(clip_pos.x as i32, clip_pos.y as i32),
            Vec2i::new(self.carousel.size.x as i32, self.carousel.size.y as i32),
        );

        renderer::set_matrix(&carousel_trans);
        renderer::draw_rect_ex(
            0.0,
            0.0,
            self.carousel.size.x,
            self.carousel.size.y,
            self.carousel.color,
            self.carousel.color_end,
            self.carousel.color_gradient_horizontal,
            renderer::Blend::SrcAlpha,
            renderer::Blend::OneMinusSrcAlpha,
        );

        // draw logos
        let rotation_origin = self.carousel.logo_rotation_origin;
        self.for_each_carousel_logo(
            &carousel_trans,
            |index, logo_trans, scale, opacity, rotation| {
                let comp = &self.list.entries[index].data.logo;
                let mut comp = comp.borrow_mut();
                if let Some(rotation) = rotation {
                    comp.set_rotation_degrees(rotation);
                    comp.set_rotation_origin(rotation_origin.x, rotation_origin.y);
                }
                comp.set_scale(scale);
                comp.set_opacity(opacity);
                comp.render(&logo_trans);
            },
        );
        renderer::pop_clip_rect();
    }

    fn render_info_bar(&mut self, trans: &Transform) {
        renderer::set_matrix(trans);
        self.system_info.borrow_mut().render(trans);
    }

    // Draw background extras
    fn render_extras(&mut self, trans: &Transform, lower: f32, upper: f32) {
        let extras_cam_offset = self.extras_cam_offset.get();
        let extras_center = extras_cam_offset as i32;
        let size = self.base.size();
        let n = self.list.entries.len() as i32;

        // Adding texture loading buffers depending on scrolling speed and status
        let buffer_index = (self.get_scrolling_velocity() + 1) as usize;

        renderer::push_clip_rect(Vec2i::new(0, 0), Vec2i::new(size.x as i32, size.y as i32));

        let mut i = extras_center + LOGO_BUFFERS_LEFT[buffer_index];
        while i <= extras_center + LOGO_BUFFERS_RIGHT[buffer_index] {
            let mut index = i;
            while index < 0 {
                index += n;
            }
            while index >= n {
                index -= n;
            }

            //Only render selected system when not showing
            if self.showing || index == self.list.cursor {
                let mut extras_trans = *trans;
                if self.carousel.r#type == CarouselType::Horizontal
                    || self.carousel.r#type == CarouselType::HorizontalWheel
                {
                    extras_trans.translate(Vec3::new(
                        (i as f32 - extras_cam_offset) * size.x,
                        0.0,
                        0.0,
                    ));
                } else {
                    extras_trans.translate(Vec3::new(
                        0.0,
                        (i as f32 - extras_cam_offset) * size.y,
                        0.0,
                    ));
                }

                renderer::push_clip_rect(
                    Vec2i::new(
                        extras_trans.translation().x as i32,
                        extras_trans.translation().y as i32,
                    ),
                    Vec2i::new(size.x as i32, size.y as i32),
                );
                let data = &self.list.entries[index as usize].data;
                for extra in &data.background_extras {
                    let mut extra = extra.borrow_mut();
                    if extra.get_z_index() >= lower && extra.get_z_index() < upper {
                        extra.render(&extras_trans);
                    }
                }
                renderer::pop_clip_rect();
            }
            i += 1;
        }
        renderer::pop_clip_rect();
    }

    fn render_fade(&mut self, trans: &Transform) {
        // fade extras if necessary
        let fade = self.extras_fade_opacity.get();
        if fade != 0.0 {
            let fade_color = (fade * 255.0) as u8 as u32;
            let size = self.base.size();
            renderer::set_matrix(trans);
            renderer::draw_rect(0.0, 0.0, size.x, size.y, fade_color, fade_color);
        }
    }

    // Populate the system carousel with the legacy values
    fn get_default_elements(&mut self) {
        let size = self.base.size();

        // Carousel
        let c = &mut self.carousel;
        c.r#type = CarouselType::Horizontal;
        c.logo_alignment = Alignment::Center;
        c.size.x = size.x;
        c.size.y = 0.2325 * size.y;
        c.pos.x = 0.0;
        c.pos.y = 0.5 * (size.y - c.size.y);
        c.origin.x = 0.0;
        c.origin.y = 0.0;
        c.color = 0xFFFFFFD8;
        c.color_end = 0xFFFFFFD8;
        c.color_gradient_horizontal = true;
        c.logo_scale = 1.2;
        c.logo_rotation = 7.5;
        c.logo_rotation_origin.x = -5.0;
        c.logo_rotation_origin.y = 0.5;
        c.logo_size.x = 0.25 * size.x;
        c.logo_size.y = 0.155 * size.y;
        c.max_logo_count = 3;
        c.z_index = 40.0;

        // System Info Bar
        let (pos_y, size_y) = (c.pos.y, c.size.y);
        let mut info = self.system_info.borrow_mut();
        let letter_height = info.get_font().map_or(0.0, |f| f.get_letter_height());
        info.set_size(size.x, letter_height * 2.2);
        info.set_position(0.0, pos_y + size_y - 0.2, 0.0);
        info.set_background_color(0xDDDDDDD8);
        info.set_render_background(true);
        info.set_font(Some(Font::get(
            (0.035 * size.y) as i32,
            Font::get_default_path(),
        )));
        info.set_color(0x000000FF);
        info.set_z_index(50.0);
        info.set_default_z_index(50.0);
    }

    fn get_carousel_from_theme(&mut self, elem: &ThemeElement) {
        let size = self.base.size();
        let c = &mut self.carousel;
        if elem.has("type") {
            c.r#type = match elem.get_string("type") {
                "vertical" => CarouselType::Vertical,
                "vertical_wheel" => CarouselType::VerticalWheel,
                "horizontal_wheel" => CarouselType::HorizontalWheel,
                _ => CarouselType::Horizontal,
            };
        }
        if elem.has("size") {
            c.size = elem.get_vec2("size") * size;
        }
        if elem.has("pos") {
            c.pos = elem.get_vec2("pos") * size;
        }
        if elem.has("origin") {
            c.origin = elem.get_vec2("origin");
        }
        if elem.has("color") {
            c.color = elem.get_uint("color");
            c.color_end = c.color;
        }
        if elem.has("colorEnd") {
            c.color_end = elem.get_uint("colorEnd");
        }
        if elem.has("gradientType") {
            c.color_gradient_horizontal = elem.get_string("gradientType") == "horizontal";
        }
        if elem.has("logoScale") {
            c.logo_scale = elem.get_float("logoScale");
        }
        if elem.has("logoSize") {
            c.logo_size = elem.get_vec2("logoSize") * size;
        }
        if elem.has("maxLogoCount") {
            c.max_logo_count = math::round(elem.get_float("maxLogoCount")) as i32;
        }
        if elem.has("zIndex") {
            c.z_index = elem.get_float("zIndex");
        }
        if elem.has("logoRotation") {
            c.logo_rotation = elem.get_float("logoRotation");
        }
        if elem.has("logoRotationOrigin") {
            c.logo_rotation_origin = elem.get_vec2("logoRotationOrigin");
        }
        if elem.has("logoAlignment") {
            c.logo_alignment = match elem.get_string("logoAlignment") {
                "left" => Alignment::Left,
                "right" => Alignment::Right,
                "top" => Alignment::Top,
                "bottom" => Alignment::Bottom,
                _ => Alignment::Center,
            };
        }
        if elem.has("scrollSound") {
            self.scroll_sound = elem.get_string("scrollSound").to_owned();
        }
    }
}

impl IListComponent for SystemView {
    type EntryData = SystemViewData;
    type UserData = SystemDataRef;

    fn ilist(&self) -> &IList<SystemViewData, SystemDataRef> {
        &self.list
    }
    fn ilist_mut(&mut self) -> &mut IList<SystemViewData, SystemDataRef> {
        &mut self.list
    }

    fn on_scroll(&mut self, _amt: i32) {
        if !self.scroll_sound.is_empty() {
            Sound::get(&self.scroll_sound).play();
        }
    }

    fn on_cursor_changed(&mut self, state: CursorState) {
        // Batocera (V14): the focused system's media folders are listed in
        // the background
        if let Some(entry) = self.list.entries.get(self.list.cursor as usize) {
            entry.object.preload_media_listings();

            // Batocera: the music of the selected system
            if audio_manager::is_initialized() {
                let system = &entry.object;
                audio_manager::change_playlist(
                    &system.get_theme(),
                    system.get_theme_folder(),
                    false,
                );
            }
        }

        // Batocera (V12): the selected system's extras are bound to it and
        // shown, the others hidden; its videos wait while the cursor moves
        // fast (only one video decodes, none per system passed)
        self.update_extra_bindings();
        self.activate_extras(state == CursorState::Scrolling && self.is_scrolling());

        // update help style
        self.update_help_prompts();

        let start_pos = self.cam_offset.get();

        let pos_max = self.list.entries.len() as f32;
        let target = self.list.cursor as f32;

        // what's the shortest way to get to our target?
        // it's one of these...

        let mut end_pos = target; // directly
        let dist = (end_pos - start_pos).abs();

        if (target + pos_max - start_pos).abs() < dist {
            end_pos = target + pos_max; // loop around the end (0 -> max)
        }
        if (target - pos_max - start_pos).abs() < dist {
            end_pos = target - pos_max; // loop around the start (max - 1 -> -1)
        }

        // animate mSystemInfo's opacity (fade out, wait, fade back in)

        self.base.cancel_animation(1);
        self.base.cancel_animation(2);

        let transition_style = system_view_transition_style(&self.extra_transition);
        let go_fast = transition_style == "instant";
        let info_start_opacity = f32::from(self.system_info.borrow().get_opacity()) / 255.0;

        let info = self.system_info.clone();
        let info_fade_out: Box<dyn Animation> = Box::new(LambdaAnimation::new(
            move |t| {
                info.borrow_mut()
                    .set_opacity((math::lerp(info_start_opacity, 0.0, t) * 255.0) as u8);
            },
            (info_start_opacity * if go_fast { 10.0 } else { 150.0 }) as i32,
        ));

        let game_count = self.get_selected().get_displayed_game_count();

        // also change the text after we've fully faded out
        let pending = self.info_text_pending.clone();
        self.base.set_animation(
            info_fade_out,
            0,
            Some(Box::new(move || pending.set(Some(game_count)))),
            false,
            1,
        );

        let info = self.system_info.clone();
        let info_fade_in: Box<dyn Animation> = Box::new(LambdaAnimation::new(
            move |t| {
                info.borrow_mut()
                    .set_opacity((math::lerp(0.0, 1.0, t) * 255.0) as u8);
            },
            if go_fast { 10 } else { 300 },
        ));

        // wait 600ms to fade in
        self.base
            .set_animation(info_fade_in, if go_fast { 0 } else { 2000 }, None, false, 2);

        // no need to animate transition, we're not going anywhere (probably mEntries.size() == 1)
        // ES bug fixed: ES returns here even while the carousel animation of
        // a previous move (not started yet: two moves in the same frame, or
        // a non-animated goToSystem right after a move) heads elsewhere; that
        // animation then lands on another system than the selected one. It
        // is replaced like for any other move.
        if end_pos == self.cam_offset.get()
            && end_pos == self.extras_cam_offset.get()
            && !self.base.is_animation_playing(0)
        {
            return;
        }

        // Batocera (X2): the carousel stopped on a system
        if state == CursorState::Stopped {
            // Batocera (T1): the screen reader says it
            if text_to_speech::is_enabled() {
                text_to_speech::say(self.get_selected().get_full_name(), false);
            }
            crate::core::scripting::fire_system_selected(self.get_selected().get_name());
        }

        // Batocera: the instant power saver does not move the carousel
        let move_carousel = settings::get_bool("MoveCarousel")
            && settings::get_string("PowerSaverMode") != "instant";
        let cam_offset = self.cam_offset.clone();
        let extras_cam_offset = self.extras_cam_offset.clone();
        let anim: Box<dyn Animation> = if transition_style == "fade" {
            let extras_fade_opacity = self.extras_fade_opacity.clone();
            let start_extras_fade = extras_fade_opacity.get();
            Box::new(LambdaAnimation::new(
                move |t| {
                    let mut t = t - 1.0;
                    let mut f = math::lerp(start_pos, end_pos, t * t * t + 1.0);
                    if f < 0.0 {
                        f += pos_max;
                    }
                    if f >= pos_max {
                        f -= pos_max;
                    }

                    cam_offset.set(if move_carousel { f } else { end_pos });

                    t += 1.0;
                    if t < 0.3 {
                        extras_fade_opacity.set(math::lerp(0.0, 1.0, t / 0.3 + start_extras_fade));
                    } else if t < 0.7 {
                        extras_fade_opacity.set(1.0);
                    } else {
                        extras_fade_opacity.set(math::lerp(1.0, 0.0, (t - 0.7) / 0.3));
                    }

                    if t > 0.5 {
                        extras_cam_offset.set(end_pos);
                    }
                },
                500,
            ))
        } else if transition_style == "slide" {
            // slide
            Box::new(LambdaAnimation::new(
                move |t| {
                    let t = t - 1.0;
                    let mut f = math::lerp(start_pos, end_pos, t * t * t + 1.0);
                    if f < 0.0 {
                        f += pos_max;
                    }
                    if f >= pos_max {
                        f -= pos_max;
                    }

                    cam_offset.set(if move_carousel { f } else { end_pos });
                    extras_cam_offset.set(f);
                },
                500,
            ))
        } else {
            // instant
            Box::new(LambdaAnimation::new(
                move |t| {
                    let t = t - 1.0;
                    let mut f = math::lerp(start_pos, end_pos, t * t * t + 1.0);
                    if f < 0.0 {
                        f += pos_max;
                    }
                    if f >= pos_max {
                        f -= pos_max;
                    }

                    cam_offset.set(if move_carousel { f } else { end_pos });
                    extras_cam_offset.set(end_pos);
                },
                if move_carousel { 500 } else { 1 },
            ))
        };

        self.base.set_animation(anim, 0, None, false, 0);
    }
}

impl GuiComponent for SystemView {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_show(&mut self) {
        self.showing = true;
        // Batocera: the selected system's extras start their storyboards
        self.activate_extras(false);
        // Batocera (T1): the screen reader says the selected system
        if text_to_speech::is_enabled() && !self.list.entries.is_empty() {
            text_to_speech::say(self.get_selected().get_full_name(), false);
        }
    }

    fn on_hide(&mut self) {
        self.showing = false;
        // Batocera: every extra pauses
        self.update_extras(|extra| extra.on_hide());
    }

    fn on_screen_saver_activate(&mut self) {
        for c in &self.base.children {
            c.borrow_mut().on_screen_saver_activate();
        }
        // Batocera: the extras' videos stop under the screensaver
        self.update_extras(|extra| extra.on_screen_saver_activate());
    }

    fn on_screen_saver_deactivate(&mut self) {
        for c in &self.base.children {
            c.borrow_mut().on_screen_saver_deactivate();
        }
        self.update_extras(|extra| extra.on_screen_saver_deactivate());
    }

    fn top_window(&mut self, is_top: bool) {
        for c in &self.base.children {
            c.borrow_mut().top_window(is_top);
        }
        // Batocera: the extras' videos pause under a menu
        self.update_extras(|extra| extra.top_window(is_top));
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // Batocera (F7): Y searches every game
        if self.y_button.is_short_pressed(config, input) {
            // Quick search needs the "all games" collection: when the user
            // disabled it, a random system instead
            match Self::all_games() {
                Some(all) => Self::show_quick_search(all),
                None => {
                    if let Some(system) = SystemData::get_random_system() {
                        self.set_cursor_system(&system);
                    }
                }
            }
            return true;
        }
        if self.y_button.is_held() && input.value != 0 {
            // the long press needs an update once the hold time is over
            power_saver::wake_in(HOLD_TIME);
        }

        if input.value != 0 {
            // Batocera (N5): L2 / R2 by one, fast moves by group
            let vertical = matches!(
                self.carousel.r#type,
                CarouselType::Vertical | CarouselType::VerticalWheel
            );
            if config.is_mapped_like("lefttrigger", input) {
                self.move_selection_by(-1);
                return true;
            }
            if config.is_mapped_like("righttrigger", input) {
                self.move_selection_by(1);
                return true;
            }
            let quick = settings::get_bool("QuickSystemSelect");
            let (fast_next, fast_prev) = if vertical {
                ("right", "left")
            } else {
                ("down", "up")
            };
            let forward = if (quick && config.is_mapped_like(fast_next, input))
                || config.is_mapped_like("rightshoulder", input)
            {
                Some(true)
            } else if (quick && config.is_mapped_like(fast_prev, input))
                || config.is_mapped_like("leftshoulder", input)
            {
                Some(false)
            } else {
                None
            };
            if let Some(forward) = forward {
                let cursor = self.move_cursor_fast(forward);
                self.move_selection_by(cursor - self.list.cursor);
                return true;
            }

            if config.get_device_id() == DEVICE_KEYBOARD
                && input.value != 0
                && input.id == SDLK_r
                && input_manager::get_mod_state() & keymod::LCTRL != 0
                && settings::get_bool("Debug")
            {
                log::info!(" Reloading all");
                // the controller is dispatching this input to us
                window::defer(|| view_controller::get().reload_all(false));
                return true;
            }

            match self.carousel.r#type {
                CarouselType::Vertical | CarouselType::VerticalWheel => {
                    if config.is_mapped_like("up", input) {
                        self.list_input(-1);
                        return true;
                    }
                    if config.is_mapped_like("down", input) {
                        self.list_input(1);
                        return true;
                    }
                }
                CarouselType::Horizontal | CarouselType::HorizontalWheel => {
                    if config.is_mapped_like("left", input) {
                        self.list_input(-1);
                        return true;
                    }
                    if config.is_mapped_like("right", input) {
                        self.list_input(1);
                        return true;
                    }
                }
            }

            if config.is_mapped_to(crate::core::input_config::button_ok(), input) {
                self.stop_scrolling(false);
                let selected = self.get_selected().clone();
                // the controller is dispatching this input to us
                window::defer(move || view_controller::get().go_to_game_list(&selected));
                return true;
            }
            if config.is_mapped_to("x", input) {
                // get random system
                // go to system
                if let Some(system) = SystemData::get_random_system() {
                    self.set_cursor_system(&system);
                }
                return true;
            }
            // Batocera (N5): the navigation bar
            if config.is_mapped_to(crate::core::input_config::button_back(), input)
                && self.show_navigation_bar()
            {
                return true;
            }
            // Batocera (M4): SELECT opens the QUICK ACCESS menu (LAUNCH
            // SCREENSAVER, then the quit entries) where ES launched the
            // screensaver on its release (`ScreenSaverControls`)
            if config.is_mapped_to("select", input) {
                crate::app::guis::gui_menu::open_quick_access_menu();
                return true;
            }
        } else {
            if config.is_mapped_like("left", input)
                || config.is_mapped_like("right", input)
                || config.is_mapped_like("up", input)
                || config.is_mapped_like("down", input)
            {
                self.list_input(0);
            }
            let name = self.get_selected().get_name().to_owned();
            scripting::fire_event("system-select", &[&name, "input"]);
        }

        input_children(&self.base, config, input)
    }

    fn update(&mut self, delta_time: i32) {
        // Batocera: a long press on Y selects a random system
        if self.y_button.is_long_pressed(delta_time)
            && let Some(system) = SystemData::get_random_system()
        {
            self.set_cursor_system(&system);
        }

        self.list_update(delta_time);
        // Batocera themes: the selected system's extras play their
        // storyboards (ES's extras are static and never updated)
        if let Some(entry) = self.list.entries.get(self.list.cursor as usize)
            && entry.data.activate_extras
        {
            for extra in &entry.data.background_extras {
                extra.borrow_mut().update(delta_time);
            }
        }
        // GuiComponent::update
        self.base.update_self(delta_time);
        if let Some(game_count) = self.info_text_pending.take() {
            self.set_info_text(game_count);
        }
        self.base.update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if self.size() == 0 {
            return; // nothing to render
        }

        // ES quirk: the component's transform is applied before the
        // parent's (`getTransform() * parentTrans`).
        let trans = self.get_transform() * *parent_trans;

        let system_info_z_index = self.system_info.borrow().get_z_index();
        let (lo, hi) = if system_info_z_index < self.carousel.z_index {
            (system_info_z_index, self.carousel.z_index)
        } else {
            (self.carousel.z_index, system_info_z_index)
        };

        self.render_extras(&trans, f32::from(i16::MIN), lo);
        self.render_fade(&trans);

        if self.carousel.z_index > system_info_z_index {
            self.render_info_bar(&trans);
        } else {
            self.render_carousel(&trans);
        }

        self.render_extras(&trans, lo, hi);

        if self.carousel.z_index > system_info_z_index {
            self.render_carousel(&trans);
        } else {
            self.render_info_bar(&trans);
        }

        self.render_extras(&trans, hi, f32::from(i16::MAX));
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::new();
        if self.carousel.r#type == CarouselType::Vertical
            || self.carousel.r#type == CarouselType::VerticalWheel
        {
            prompts.push(("up/down".to_owned(), "choose".to_owned()));
        } else {
            prompts.push(("left/right".to_owned(), "choose".to_owned()));
        }
        prompts.push((
            crate::core::input_config::button_ok().to_owned(),
            "select".to_owned(),
        ));
        prompts.push(("x".to_owned(), "random".to_owned()));

        // Batocera shows no prompt for its QUICK ACCESS menu; ES's place
        // and button are kept for it
        if !ui_mode_controller::is_ui_mode_kid() {
            prompts.push(("select".to_owned(), "quick access".to_owned()));
        }

        prompts
    }

    fn get_help_style(&mut self) -> HelpStyle {
        let mut style = HelpStyle::new();
        style.apply_theme(
            &self.list.entries[self.list.cursor as usize]
                .object
                .get_theme(),
            "system",
        );
        style
    }
}

/// Batocera's `loadExtras`: the `video` extras whose path is `{random}`
/// play the system's game videos, those with a `.m3u` path its list. The
/// lists are read when the system is first selected.
fn set_video_playlists(extras: &[ComponentRef], system: &SystemDataRef) {
    for extra in extras {
        let mut extra = extra.borrow_mut();
        let Some(video) = extra.as_any_mut().downcast_mut::<VideoComponent>() else {
            continue;
        };
        let path = video.themed_path();
        let playlist: Box<dyn VideoPlaylist> = if path.starts_with("{random") {
            Box::new(SystemRandomPlaylist::video(system.clone()))
        } else if file_system_util::get_extension(path).to_lowercase() == ".m3u" {
            Box::new(M3uVideoPlaylist::new(path))
        } else {
            continue;
        };
        video.set_playlist(Some(playlist));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    fn theme(carousel: &str) -> String {
        format!(
            "<theme><formatVersion>6</formatVersion><view name=\"system\">\
             <carousel name=\"systemcarousel\">{carousel}</carousel>\
             <image name=\"bg\" extra=\"true\"><path>./bg.png</path><zIndex>5</zIndex></image>\
             <image name=\"fg\" extra=\"true\"><path>./fg.png</path><zIndex>3</zIndex></image>\
             </view></theme>"
        )
    }

    fn names(v: &SystemView) -> Vec<String> {
        v.entries().iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn defaults_and_text_logos_for_visible_systems() {
        let env = setup();
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        add_system(&env, "empty", &[]);
        add_system(&env, "snes", &["c.nes"]);
        let v = SystemView::new();
        assert_eq!(names(&v), ["nes", "snes"]);

        let c = v.carousel();
        assert_eq!(c.r#type, CarouselType::Horizontal);
        assert_eq!(c.size, Vec2::new(1280.0, 0.2325 * 720.0));
        assert_eq!(c.pos, Vec2::new(0.0, 0.5 * (720.0 - 0.2325 * 720.0)));
        assert_eq!(c.logo_size, Vec2::new(320.0, 0.155 * 720.0));
        assert_eq!(c.max_logo_count, 3);
        assert_eq!(c.z_index, 40.0);

        let info = v.system_info().borrow();
        assert_eq!(info.get_position().y, c.pos.y + c.size.y - 0.2);
        assert_eq!(info.get_z_index(), 50.0);

        let logo = v.entries()[0].data.logo.borrow();
        let text = logo.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(text.text(), "nes");
        assert_eq!(logo.get_origin(), Vec2::new(0.5, 0.5));
        assert_eq!(
            logo.get_position(),
            Vec3::new(160.0, 0.155 * 720.0 / 2.0, 0.0)
        );
    }

    #[test]
    fn carousel_layout_for_each_type() {
        let env = setup();
        for (ty, alignment) in [
            ("horizontal", "top"),
            ("vertical", "left"),
            ("vertical_wheel", "right"),
            ("horizontal_wheel", "bottom"),
        ] {
            env.write(
                "nes/theme.xml",
                &theme(&format!(
                    "<type>{ty}</type><size>0.5 0.8</size><pos>0.25 0.1</pos>\
                     <logoSize>0.2 0.1</logoSize><maxLogoCount>4</maxLogoCount>\
                     <logoAlignment>{alignment}</logoAlignment><zIndex>60</zIndex>"
                )),
            );
            crate::app::system_data::with_system_vector(Vec::clear);
            add_system(&env, "nes", &["a.nes"]);
            let v = SystemView::new();
            let c = *v.carousel();
            assert_eq!(c.size, Vec2::new(640.0, 576.0));
            assert_eq!(c.pos, Vec2::new(320.0, 72.0));
            assert_eq!(c.z_index, 60.0);
            let (spacing, x_off, y_off) = v.carousel_layout();
            match ty {
                "horizontal" => {
                    assert_eq!(c.r#type, CarouselType::Horizontal);
                    assert_eq!(spacing, Vec2::new((640.0 - 256.0 * 4.0) / 4.0 + 256.0, 0.0));
                    assert_eq!(x_off, (640.0 - 256.0) / 2.0);
                    assert_eq!(y_off, 72.0 / 10.0);
                }
                "vertical" => {
                    assert_eq!(c.r#type, CarouselType::Vertical);
                    assert_eq!(spacing, Vec2::new(0.0, (576.0 - 72.0 * 4.0) / 4.0 + 72.0));
                    assert_eq!(y_off, (576.0 - 72.0) / 2.0);
                    assert_eq!(x_off, 256.0 / 10.0);
                }
                "vertical_wheel" => {
                    assert_eq!(c.r#type, CarouselType::VerticalWheel);
                    // ES quirk: no spacing on the wheels
                    assert_eq!(spacing, Vec2::ZERO);
                    assert_eq!(x_off, 640.0 - 256.0 * 1.1);
                }
                _ => {
                    assert_eq!(c.r#type, CarouselType::HorizontalWheel);
                    assert_eq!(spacing, Vec2::ZERO);
                    assert_eq!(y_off, 576.0 - 72.0 * 1.1);
                }
            }
            // the background extras, sorted by z-index
            let z: Vec<f32> = v.entries()[0]
                .data
                .background_extras
                .iter()
                .map(|e| e.borrow().get_z_index())
                .collect();
            assert_eq!(z, [3.0, 5.0]);
        }
    }

    #[test]
    fn cursor_changes_animate_the_carousel_and_the_info_bar() {
        let env = setup();
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        add_system(&env, "retropie", &["d.nes"]);
        let mut v = SystemView::new();
        let config = keyboard();

        // right: slide to the next system
        assert!(v.input(&config, key("right", 1)));
        assert_eq!(v.list.cursor, 1);
        v.input(&config, key("right", 0));
        v.update(250);
        assert_eq!(v.cam_offset(), 0.875);
        assert_eq!(v.extras_cam_offset(), 0.875);
        // the info bar faded out after 150 ms and got its new text
        assert_eq!(v.system_info().borrow().text(), "1 GAME AVAILABLE");
        v.update(250);
        assert_eq!(v.cam_offset(), 1.0);

        // left twice: from 0 the shortest way to the last one wraps around
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        v.update(500);
        assert_eq!(v.cam_offset(), 0.0);
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        assert_eq!(v.list.cursor, 2);
        v.update(250);
        // lerp(0, -1, 0.875) wrapped into [0, 3)
        assert_eq!(v.cam_offset(), 3.0 - 0.875);
        v.update(250);
        assert_eq!(v.cam_offset(), 2.0);
        assert_eq!(v.system_info().borrow().text(), "CONFIGURATION");

        // up / down do nothing on a horizontal carousel (ES; Batocera's
        // QuickSystemSelect makes them fast moves)
        settings::set_bool("QuickSystemSelect", false);
        assert!(!v.input(&config, key("up", 1)));
        settings::set_bool("QuickSystemSelect", true);
        // the info bar fades back in after 2 s
        v.update(2000);
        v.update(300);
        assert_eq!(v.system_info().borrow().get_opacity(), 255);
    }

    #[test]
    fn screen_reader_says_the_system_shown_and_stopped_on() {
        use crate::core::text_to_speech::test_support as tts;
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let mut v = SystemView::new();
        let config = keyboard();
        let full_names: Vec<String> = v
            .entries()
            .iter()
            .map(|e| e.object.get_full_name().to_owned())
            .collect();
        tts::start(None);
        v.on_show();
        assert_eq!(tts::take_spoken(), [(full_names[0].clone(), false)]);
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        assert_eq!(tts::take_spoken(), [(full_names[1].clone(), false)]);
        tts::finish();
        v.on_show();
        assert!(tts::take_spoken().is_empty());
    }

    #[test]
    fn the_selected_system_changes_the_music_playlist() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let _music = Music::install(&["snes"]);
        settings::set_bool("audio.persystem", true);
        let mut v = SystemView::new();
        let config = keyboard();
        v.select_index(0);
        assert_eq!(Music::playing(), None);
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        assert_eq!(Music::playing().as_deref(), Some("snes"));

        // no music between deinit and resume_music (a game runs)
        audio_manager::deinit();
        v.input(&config, key("left", 1));
        v.input(&config, key("left", 0));
        v.input(&config, key("right", 1));
        v.input(&config, key("right", 0));
        assert_eq!(Music::playing(), None);
    }

    #[test]
    fn instant_transition_without_moving_carousel() {
        let env = setup();
        settings::set_string("TransitionStyle", "instant");
        settings::set_bool("MoveCarousel", false);
        add_system(&env, "nes", &["a.nes", "b.nes"]);
        add_system(&env, "snes", &["c.nes"]);
        let mut v = SystemView::new();
        v.input(&keyboard(), key("right", 1));
        v.update(1);
        assert_eq!(v.cam_offset(), 1.0);
        assert_eq!(v.extras_cam_offset(), 1.0);
        // the info bar is updated within 10 ms
        v.update(10);
        assert_eq!(v.system_info().borrow().text(), "1 GAME AVAILABLE");

        // ES bug fixed: left then right in the same frame: the carousel
        // stays on the selected system instead of moving to the other one
        v.input(&keyboard(), key("right", 0));
        v.update(1000);
        assert_eq!(v.cam_offset(), 1.0);
        v.input(&keyboard(), key("left", 1));
        v.input(&keyboard(), key("left", 0));
        v.input(&keyboard(), key("right", 1));
        v.input(&keyboard(), key("right", 0));
        v.update(1000);
        assert_eq!(v.cam_offset(), 1.0);
        assert_eq!(v.extras_cam_offset(), 1.0);
    }

    #[test]
    fn help_prompts_and_go_to_system() {
        let env = setup();
        env.write("nes/theme.xml", &theme("<type>vertical</type>"));
        let nes = add_system(&env, "nes", &["a.nes"]);
        let snes = add_system(&env, "snes", &["c.nes"]);
        let mut v = SystemView::new();
        let buttons: Vec<String> = v.get_help_prompts().into_iter().map(|p| p.0).collect();
        assert_eq!(buttons, ["up/down", "a", "x", "select"]);
        assert!(v.input(&keyboard(), key("down", 1)));
        assert!(Rc::ptr_eq(&v.get_selected_system(), &snes));

        v.go_to_system(&nes, false);
        assert!(Rc::ptr_eq(&v.get_selected_system(), &nes));
        // ES bug fixed: the camera is still on nes, but the carousel
        // animation heading for snes is replaced (ES kept it, and the
        // non-animated goToSystem finished it: the carousel showed snes with
        // nes selected)
        assert_eq!(v.cam_offset(), 0.0);
        assert_eq!(v.extras_cam_offset(), 0.0);
        assert!(!v.base.is_animation_playing(0));

        // render: the carousel background then the logos, clipped
        v.on_show();
        v.render(&Transform::IDENTITY);
        assert!(!env.rec.frame().is_empty());
    }

    // Batocera --------------------------------------------------------------

    #[test]
    fn transition_style_of_the_system_view() {
        let _env = setup();
        for (style, theme, expected) in [
            ("auto", "", "slide"),
            ("", "", "slide"),
            ("auto", "fade", "fade"),
            ("auto", "fade & slide", "fade"),
            ("auto", "instant", "instant"),
            ("auto", "bogus", "slide"),
            ("fade & slide", "", "fade"),
            ("fade", "slide", "fade"),
            ("instant", "", "instant"),
        ] {
            settings::set_string("TransitionStyle", style);
            assert_eq!(
                system_view_transition_style(theme),
                expected,
                "{style} {theme}"
            );
        }
    }

    #[test]
    fn select_opens_the_quick_access_menu() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        let mut v = SystemView::new();
        let stack = window::get_gui_stack_size();
        assert!(v.input(&keyboard(), key("select", 1)));
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        {
            let top = top.borrow();
            let s = top.as_any().downcast_ref::<GuiSettings>().unwrap();
            assert_eq!(s.menu().borrow().title().borrow().text(), "QUICK ACCESS");
        }
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
    }

    #[test]
    fn batocera_extras_are_bound_and_shown_with_their_system() {
        let env = setup();
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <text name=\"label\" extra=\"true\"><text>{system:name}</text></text>\
             </view></theme>";
        env.write("nes/theme.xml", theme);
        env.write("snes/theme.xml", theme);
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["a.nes"]);
        let mut v = SystemView::new();
        assert!(v.list.entries.iter().all(|e| e.data.activate_extras));
        assert_eq!(v.list.entries[0].data.bound_extras.len(), 1);
        let label = |v: &SystemView, i: usize| {
            let extra = v.list.entries[i].data.background_extras[0].clone();
            let extra = extra.borrow();
            extra
                .as_any()
                .downcast_ref::<TextComponent>()
                .unwrap()
                .text()
                .to_owned()
        };
        v.on_show();
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        // the selected system's extras resolve its bindings
        assert_eq!(label(&v, 1), "snes");
        v.update(16);
        v.on_hide();
    }

    /// The video extra `i` of system `entry`.
    fn video_extra(
        v: &SystemView,
        entry: usize,
        i: usize,
    ) -> std::cell::RefMut<'_, VideoComponent> {
        std::cell::RefMut::map(
            v.list.entries[entry].data.background_extras[i].borrow_mut(),
            |c| c.as_any_mut().downcast_mut::<VideoComponent>().unwrap(),
        )
    }

    /// Whether the player of a video extra was asked to play (it decodes).
    fn decoding(v: &SystemView, entry: usize, i: usize) -> bool {
        let c = video_extra(v, entry, i);
        !c.video().video_path().is_empty() && c.v.playing_video_path == c.video().video_path()
    }

    #[test]
    fn batocera_video_extras_play_for_the_selected_system_only() {
        let env = setup();
        // NeoGeo's console video
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <video name=\"console\" extra=\"true\"><path>./system.mp4</path>\
             <pos>0.5 0.17</pos><size>0.475 0.62</size><zIndex>-100</zIndex></video>\
             </view></theme>";
        for system in ["nes", "snes", "md"] {
            env.write(&format!("{system}/theme.xml"), theme);
            env.write(&format!("{system}/system.mp4"), "");
            add_system(&env, system, &["a.nes"]);
        }
        let mut v = SystemView::new();
        assert_eq!(
            video_extra(&v, 1, 0).video().video_path(),
            format!("{}/snes/system.mp4", env.roms)
        );
        // nothing decodes before the view shows
        assert!((0..3).all(|i| !decoding(&v, i, 0)));
        v.on_show();
        assert!(decoding(&v, 0, 0));
        assert!(!decoding(&v, 1, 0) && !decoding(&v, 2, 0));

        // the selection moves: only the new system's video decodes
        assert!(v.input(&keyboard(), key("right", 1)));
        v.input(&keyboard(), key("right", 0));
        v.update(16);
        assert!(decoding(&v, 1, 0));
        assert!(!decoding(&v, 0, 0) && !decoding(&v, 2, 0));

        // under a menu, under the screensaver and hidden: stopped (the
        // null player cannot pause), back on top: playing again
        v.top_window(false);
        assert!(!decoding(&v, 1, 0));
        v.top_window(true);
        assert!(decoding(&v, 1, 0));
        v.on_screen_saver_activate();
        assert!(!decoding(&v, 1, 0));
        v.on_screen_saver_deactivate();
        assert!(decoding(&v, 1, 0));
        v.on_hide();
        assert!((0..3).all(|i| !decoding(&v, i, 0)));
    }

    #[test]
    fn batocera_video_extras_wait_while_the_carousel_moves_fast() {
        let env = setup();
        let theme = "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <video name=\"console\" extra=\"true\"><path>./system.mp4</path></video>\
             </view></theme>";
        let names = ["a", "b", "c", "d", "e", "f"];
        for system in names {
            env.write(&format!("{system}/theme.xml"), theme);
            env.write(&format!("{system}/system.mp4"), "");
            add_system(&env, system, &["a.nes"]);
        }
        let mut v = SystemView::new();
        v.on_show();
        // a press: the next system's video at once
        assert!(v.input(&keyboard(), key("right", 1)));
        assert!(decoding(&v, 1, 0));
        // held past the first scroll tier: no video while it moves
        for _ in 0..40 {
            v.update(16);
        }
        let cursor = v.list.cursor as usize;
        assert!(cursor > 1);
        assert!((0..names.len()).all(|i| !decoding(&v, i, 0)));
        // released: the system it stopped on
        v.input(&keyboard(), key("right", 0));
        assert!(decoding(&v, cursor, 0));
        v.on_hide();
    }

    #[test]
    fn batocera_random_and_m3u_video_extras() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><video>./videos/a.mp4</video></game></gameList>",
        );
        env.write("nes/videos/a.mp4", "");
        env.write("nes/1.mp4", "");
        env.write("nes/list.m3u", "1.mp4\n");
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <video name=\"random\" extra=\"true\"><path>{random}</path></video>\
             <video name=\"list\" extra=\"true\"><path>./list.m3u</path></video>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        let mut v = SystemView::new();
        // the lists are read when the system shows
        assert_eq!(video_extra(&v, 0, 0).video().video_path(), "");
        assert!(
            video_extra(&v, 0, 1)
                .video()
                .video_path()
                .ends_with("list.m3u")
        );
        v.on_show();
        assert_eq!(
            video_extra(&v, 0, 0).video().video_path(),
            format!("{}/nes/videos/a.mp4", env.roms)
        );
        assert_eq!(
            video_extra(&v, 0, 1).video().video_path(),
            format!("{}/nes/1.mp4", env.roms)
        );
        v.on_hide();
    }

    #[test]
    fn a_logo_without_path_falls_back_to_the_text() {
        let env = setup();
        // a Batocera theme naming a missing logo file: no `path` property
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"logo\"><path>./missing.svg</path></image>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        let v = SystemView::new();
        let theme = v.get_selected().get_theme();
        let elem = theme.get_element("system", "logo", "image").unwrap();
        assert!(!elem.has("path"));
        let logo = v.entries()[0].data.logo.borrow();
        let text = logo.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(text.text(), "nes");
    }

    #[test]
    fn text_logos_take_the_medium_font_on_small_screens_with_batocera_themes() {
        use crate::core::theme_data::environment::{self as env_mod, ThemeEnvironment};
        let env = setup();
        env_mod::set_environment(ThemeEnvironment {
            small_screen: true,
            ..ThemeEnvironment::default()
        });
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\">\
             <image name=\"logo\"><path>./missing.svg</path></image>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        env.write("snes/theme.xml", &theme(""));
        add_system(&env, "snes", &["a.nes"]);
        let v = SystemView::new();
        let font_size = |i: usize| {
            let logo = v.entries()[i].data.logo.borrow();
            let text = logo.as_any().downcast_ref::<TextComponent>().unwrap();
            text.get_font().unwrap().get_size()
        };
        assert!(v.entries()[0].object.get_theme().is_batocera());
        assert_eq!(font_size(0), font_size_medium() as i32);
        // a RetroPie theme keeps ES's large font
        assert!(!v.entries()[1].object.get_theme().is_batocera());
        assert_eq!(font_size(1), font_size_large() as i32);
        env_mod::set_environment(ThemeEnvironment::default());
    }

    #[test]
    fn theme_transitions_of_a_batocera_theme() {
        let env = setup();
        env.write(
            "nes/theme.xml",
            "<theme><formatVersion>7</formatVersion><view name=\"system\" extraTransition=\"instant\">\
             <carousel name=\"systemcarousel\"><defaultTransition>fade</defaultTransition></carousel>\
             </view></theme>",
        );
        add_system(&env, "nes", &["a.nes"]);
        let v = SystemView::new();
        // the view's extraTransition wins over the carousel's
        assert_eq!(v.extra_transition, "instant");
        // a RetroPie theme has none
        crate::app::system_data::with_system_vector(Vec::clear);
        env.write("snes/theme.xml", &theme(""));
        add_system(&env, "snes", &["a.nes"]);
        assert_eq!(SystemView::new().extra_transition, "");
    }

    #[test]
    fn cursor_moves_in_range() {
        let mut v = 1;
        move_cursor_in_range(&mut v, -3, 5);
        assert_eq!(v, 3);
        move_cursor_in_range(&mut v, 4, 5);
        assert_eq!(v, 2);
        // a move of the list's size or more: no move (Batocera wrapped the
        // backward ones out of range)
        move_cursor_in_range(&mut v, -10, 5);
        assert_eq!(v, 2);
        move_cursor_in_range(&mut v, 10, 5);
        assert_eq!(v, 2);
    }

    #[test]
    fn triggers_and_fast_moves_without_metadata() {
        let env = setup();
        for i in 0..12 {
            add_system(&env, &format!("s{i:02}"), &["a.nes"]);
        }
        let mut v = SystemView::new();
        let config = keyboard();
        let key13 = |value| {
            Input::new(
                DEVICE_KEYBOARD,
                crate::core::input_config::InputType::Key,
                13,
                value,
                true,
            )
        };
        let key14 = |value| {
            Input::new(
                DEVICE_KEYBOARD,
                crate::core::input_config::InputType::Key,
                14,
                value,
                true,
            )
        };
        config.map_input("lefttrigger", key13(1));
        config.map_input("righttrigger", key14(1));

        // L2 / R2: one system
        assert!(v.input(&config, key14(1)));
        assert_eq!(v.list.cursor, 1);
        assert!(v.input(&config, key13(1)));
        assert!(v.input(&config, key13(1)));
        assert_eq!(v.list.cursor, 11);

        // down / R1: ten systems on, up / L1: ten back
        assert!(v.input(&config, key("down", 1)));
        assert_eq!(v.list.cursor, 9);
        assert!(v.input(&config, key("leftshoulder", 1)));
        assert_eq!(v.list.cursor, 11);
        assert!(v.input(&config, key("rightshoulder", 1)));
        assert_eq!(v.list.cursor, 9);
        assert!(v.input(&config, key("up", 1)));
        assert_eq!(v.list.cursor, 11);

        // without QuickSystemSelect, up and down are ES's (nothing)
        settings::set_bool("QuickSystemSelect", false);
        assert!(!v.input(&config, key("down", 1)));
        assert_eq!(v.list.cursor, 11);
        settings::set_bool("QuickSystemSelect", true);

        // B: no navigation bar without system metadata
        assert!(!v.input(&config, key("b", 1)));
    }

    #[test]
    fn manufacturer_groups_and_the_navigation_bar() {
        let env = setup();
        for name in ["nes", "snes", "md", "sms", "pce"] {
            env.write(&format!("{name}/a.nes"), "");
        }
        let maker = |m: &str| format!("<manufacturer>{m}</manufacturer>");
        let (nintendo, sega, nec) = (maker("Nintendo"), maker("Sega"), maker("NEC"));
        settings::set_string("SortSystems", "manufacturer");
        load_systems(
            &env,
            &[
                ("nes", &nintendo),
                ("snes", &nintendo),
                ("md", &sega),
                ("sms", &sega),
                ("pce", &nec),
            ],
        );
        assert!(system_data::is_manufacturer_supported());
        crate::app::guis::gui_settings::test_util::clear_stack();
        view_controller::init();
        let vc = view_controller::get();
        let first = system_data::system_vector()[0].clone();
        vc.go_to_system_view(&first);
        let sv = vc.get_system_list_view();
        let makers: Vec<String> = sv
            .borrow()
            .entries()
            .iter()
            .map(|e| e.object.get_system_metadata().manufacturer.clone())
            .collect();
        // grouped by manufacturer
        assert_eq!(makers, ["Nintendo", "Nintendo", "Sega", "Sega", "NEC"]);

        let config = keyboard();
        let cursor = || sv.borrow().list.cursor;
        // down: the first system of the next manufacturer
        assert!(sv.borrow_mut().input(&config, key("down", 1)));
        assert_eq!(cursor(), 2);
        assert!(sv.borrow_mut().input(&config, key("down", 1)));
        assert_eq!(cursor(), 4);
        // up: the first system of the previous one
        assert!(sv.borrow_mut().input(&config, key("up", 1)));
        assert_eq!(cursor(), 2);
        sv.borrow_mut().select_index(1);
        assert!(sv.borrow_mut().input(&config, key("up", 1)));
        assert_eq!(cursor(), 4);
        // R1 from the last group wraps to the first
        assert!(sv.borrow_mut().input(&config, key("rightshoulder", 1)));
        assert_eq!(cursor(), 0);

        // B: the side bar, one entry per manufacturer, the current one
        // selected; choosing one moves there and closes it
        let stack = window::get_gui_stack_size();
        assert!(sv.borrow_mut().input(&config, key("b", 1)));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        {
            let top = top.borrow();
            let gs = top.as_any().downcast_ref::<GuiSettings>().unwrap();
            let menu = gs.menu().borrow();
            assert_eq!(menu.list().borrow().size(), 3);
            assert_eq!(menu.get_size().y, 720.0);
            // sliding in from the left edge (Batocera's `animateTo`)
            assert!(menu.is_opening());
            assert_eq!(menu.get_position().x, -menu.get_size().x);
            assert_eq!(menu.get_opacity(), 0);
        }
        top.borrow_mut().update(400);
        {
            let top = top.borrow();
            let gs = top.as_any().downcast_ref::<GuiSettings>().unwrap();
            let menu = gs.menu().borrow();
            assert!(!menu.is_opening());
            assert_eq!(menu.get_position(), Vec3::ZERO);
            assert_eq!(menu.get_opacity(), 255);
        }
        // down then A: Sega
        window::input(&config, key("down", 1));
        window::input(&config, key("down", 0));
        window::input(&config, key("a", 1));
        window::input(&config, key("a", 0));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        assert_eq!(cursor(), 2);

        view_controller::deinit();
        window::flush_deferred();
        unload_systems();
        settings::set_string("SortSystems", "");
    }

    #[test]
    fn batocera_theme_actions() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["b.nes"]);
        add_system(&env, "gb", &["c.nes"]);
        let mut v = SystemView::new();
        let selected = |v: &SystemView| v.get_selected().get_name().to_owned();
        let first = selected(&v);

        // next / prev wrap around
        assert!(v.on_action("next"));
        assert_ne!(selected(&v), first);
        assert!(v.on_action("prev"));
        assert_eq!(selected(&v), first);
        assert!(v.on_action("prev"));
        assert_eq!(v.list.cursor, 2);
        assert!(v.on_action("next"));
        assert_eq!(selected(&v), first);

        assert!(v.on_action("random"));
        // no "all games" collection: the search does nothing
        crate::app::guis::gui_settings::test_util::clear_stack();
        assert!(v.on_action("search"));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);
        // no system metadata: no navigation bar
        assert!(v.on_action("navigationbar"));
        assert!(v.on_action("back"));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);

        // unknown, and Batocera's netplay lobby (not part of MiSTerStation)
        assert!(!v.on_action("netplay"));
        assert!(!v.on_action("unknown"));
    }

    #[test]
    fn y_searches_every_game_or_picks_a_random_system() {
        let env = setup();
        add_system(&env, "nes", &["a.nes"]);
        add_system(&env, "snes", &["b.nes"]);
        let mut v = SystemView::new();
        let config = keyboard();

        // no "all games" collection: a random system on release
        crate::app::guis::gui_settings::test_util::clear_stack();
        assert!(!v.input(&config, key("y", 1)));
        assert!(v.input(&config, key("y", 0)));
        assert_eq!(window::get_gui_stack_size(), 0);

        // a long press: a random system, the release does nothing
        v.input(&config, key("y", 1));
        v.update(HOLD_TIME);
        assert!(!v.input(&config, key("y", 0)));

        // with the collection: the quick search popup
        let all = SystemData::new(
            "all",
            "all games",
            Rc::new(crate::app::system_data::SystemEnvironmentData::default()),
            "auto-allgames",
            true,
        );
        crate::app::system_data::with_system_vector(|s| s.push(all));
        v.input(&config, key("y", 1));
        assert!(v.input(&config, key("y", 0)));
        window::flush_deferred();
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiTextEditPopup>());
        crate::app::guis::gui_settings::test_util::clear_stack();
    }
}
