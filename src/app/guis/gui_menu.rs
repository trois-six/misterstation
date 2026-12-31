//! Port of `es-app/src/guis/GuiMenu.{h,cpp}`: the main menu (START) and
//! its settings submenus.
//!
//! The `open*` member functions only use `mWindow`; they are free
//! functions here, so the row handlers (which run while the menu is being
//! dispatched to) don't need the menu. Preprocessor branches:
//! `#if defined(__linux__)` is `#[cfg(target_os = "linux")]` (the audio
//! card and device rows), `#ifdef _OMX_` is the `omxplayer` feature.
//!
//! Batocera's main menu additions are re-implemented from Batocera's
//! behavior inside ES's menus, which keep their look and their entries; the
//! entries of the other features are hooks in
//! [`menu_stubs`](super::menu_stubs), an entry hidden when its feature is
//! not available.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;

use log::{debug, warn};

use super::gui_collection_systems_options;
use super::gui_emulator_settings;
use super::gui_general_screensaver_options::GuiGeneralScreensaverOptions;
use super::gui_loading::{GuiLoading, GuiLoadingHandler};
use super::gui_romm_settings;
use super::gui_scraper_start::GuiScraperStart;
use super::gui_settings::{self, GuiSettings, system_help_style};
use super::gui_theme_configuration;
use super::menu_stubs::{self, MenuAction, MenuFlags, MenuFlagsRef};
use crate::app::emulation_station::{MISTERSTATION_VERSION_STRING, PROGRAM_BUILT_STRING};
use crate::app::file_data::{self, FileChangeType, FileDataRef, get_sort_type_from_string};
use crate::app::gamelist;
use crate::app::hasher;
use crate::app::scrapers::scraper::get_scraper_list;
use crate::app::system_data;
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::app::volume_control;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{MenuComponent, make_arrow, menu_position};
use crate::core::components::menu_theme::{animate_menus, font_medium, menu_text, menu_theme};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, ANIMATE_TO_DURATION, AnimateTo, BasicComponent, GuiComponent, GuiComponentBase,
    animate_flags, step_animate_to,
};
use crate::core::guis::gui_detect_device::GuiDetectDevice;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{self, n_, tr};
use crate::core::log::{self as es_log, LogLevel};
use crate::core::math::{self, Transform, Vec2};
use crate::core::platform::QuitMode;
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_small};
use crate::core::resources::rtl;
use crate::core::resources::texture_resource;
use crate::core::scripting;
use crate::core::settings;
use crate::core::system_conf;
use crate::core::theme_data::{ThemeData, menu as theme_menu};
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// `class GuiMenu`.
///
/// ES's `mListSort` member (an `OptionListComponent<const
/// FileData::SortType*>`) is never set nor used and is not ported.
pub struct GuiMenu {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    version: Rc<RefCell<TextComponent>>,
    /// Batocera's opening animation, while it runs.
    opening: Option<AnimateTo>,
}

/// Batocera's `MenuComponent::addMenuIcon`: the icon the theme's
/// `menu` view gives for `icon_name` (`iconSystem`...), tinted with the
/// text color, 1.25 letter heights high, then a 10 px spacer. Nothing for
/// a theme without menu icons (RetroPie themes): ES's rows.
fn add_menu_icon(row: &mut ComponentListRow, icon_name: &str, color: u32, font: &Rc<Font>) {
    let theme = theme_menu::get_menu_theme();
    let icon_path = theme.get_menu_icon(icon_name);
    if icon_path.is_empty() {
        return;
    }

    // icon
    let icon = gui_component::make(ImageComponent::new_ex(true, true));
    {
        let mut i = icon.borrow_mut();
        i.set_image(icon_path, false);
        i.set_color_shift(color);
        i.set_resize(0.0, font.get_letter_height() * 1.25);
    }
    row.add_element(icon, false, true);

    // spacer between icon and text
    let spacer = gui_component::make(BasicComponent::default());
    spacer.borrow_mut().set_size(10.0, 0.0);
    row.add_element(spacer, false, true);
}

impl GuiMenu {
    /// `GuiMenu(Window*)`: opening with Batocera's animation.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self::with_animation(true)
    }

    /// `GuiMenu(Window*, animate)` (Batocera): with a `batocera` menu
    /// theme ([`animate_menus`]), the menu opens with a zoom and a fade
    /// (`animateTo`) unless `animate` is false (the menu rebuilt in a new
    /// language). ES's menu appears at once.
    pub fn with_animation(animate: bool) -> Self {
        let mut gui = Self {
            base: GuiComponentBase::new(),
            menu: gui_component::make(MenuComponent::new(tr("MAIN MENU"))),
            version: gui_component::make(TextComponent::new()),
            opening: None,
        };

        let is_full_ui = ui_mode_controller::is_ui_mode_full();

        // Batocera: RETROACHIEVEMENTS first, in every UI mode
        if let Some(action) = menu_stubs::retro_achievements() {
            gui.add_entry(
                tr("RETROACHIEVEMENTS"),
                true,
                action,
                "iconRetroachievements",
            );
        }

        if crate::core::installation::is_batocera() {
            // a Batocera installation: Batocera's entries and menus
            batocera::add_main_entries(&mut gui, is_full_ui);
        } else if is_full_ui {
            gui.add_entry(tr("SCRAPER"), true, open_scraper_settings, "iconScraper");
            gui.add_entry(tr("SOUND SETTINGS"), true, open_sound_settings, "iconSound");
            gui.add_entry(tr("UI SETTINGS"), true, open_ui_settings, "iconUI");
            if let Some(action) = menu_stubs::game_settings() {
                gui.add_entry(tr("GAME SETTINGS"), true, action, "iconGames");
            }
            gui.add_entry(
                tr("GAME COLLECTION SETTINGS"),
                true,
                open_collection_system_settings,
                "iconAdvanced",
            );
            // Batocera: the emulator and core of the systems that
            // offer a choice
            if gui_emulator_settings::has_entries() {
                gui.add_entry(
                    tr("EMULATOR SETTINGS"),
                    true,
                    gui_emulator_settings::open_emulator_settings,
                    "iconGames",
                );
            }
            gui.add_entry(
                tr("OTHER SETTINGS"),
                true,
                open_other_settings,
                "iconSystem",
            );
            gui.add_entry(
                tr("CONFIGURE INPUT"),
                true,
                open_config_input,
                "iconControllers",
            );
            if let Some(action) = menu_stubs::controllers_settings() {
                gui.add_entry(tr("CONTROLLER SETTINGS"), true, action, "iconControllers");
            }
            if let Some(action) = menu_stubs::updates_and_downloads() {
                gui.add_entry(tr("UPDATES & DOWNLOADS"), true, action, "iconUpdates");
            }
            add_romm_entry(&mut gui);
            if has_system_settings() {
                gui.add_entry(
                    tr("SYSTEM SETTINGS"),
                    true,
                    open_system_settings,
                    "iconSystem",
                );
            }
        } else {
            gui.add_entry(tr("SOUND SETTINGS"), true, open_sound_settings, "iconSound");
            // Batocera: the information screen and the unlock entry, after
            // ES's SOUND SETTINGS
            if let Some(action) = menu_stubs::system_information() {
                gui.add_entry(tr("INFORMATION"), true, action, "iconSystem");
            }
            gui.add_unlock_entry();
        }

        gui.add_entry(tr("QUIT"), true, open_quit_menu, "iconQuit");

        gui.base.add_child(gui.menu.clone());
        gui.add_version_info();
        let size = gui.menu.borrow().get_size();
        gui.set_size_v(size);
        // Batocera: centered when menus are full screen
        let pos = menu_position(gui.base.size());
        if animate && animate_menus() {
            let to = Vec2::new(pos.x, pos.y);
            gui.opening = AnimateTo::start(
                &mut gui,
                to,
                to,
                animate_flags::OPACITY | animate_flags::SCALE,
                ANIMATE_TO_DURATION,
            );
            if gui.opening.is_some() {
                // the menu's `menuShader` layer: computed at rest
                gui.menu
                    .borrow_mut()
                    .set_parent_rest_transform(Some(Transform::from_translation(pos)));
            }
        } else {
            gui.set_position(pos.x, pos.y, 0.0);
        }
        gui
    }

    /// Whether the opening animation runs.
    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// `addVersionInfo`.
    fn add_version_info(&mut self) {
        let build_date = if settings::get_bool("Debug") {
            format!("   ({})", string_util::to_upper(PROGRAM_BUILT_STRING))
        } else {
            String::new()
        };

        {
            let mut version = self.version.borrow_mut();
            let theme = menu_theme();
            if theme.themed {
                // Batocera: the menu theme's footer
                version.set_font(Some(theme.footer_font()));
                version.set_color(theme.footer_color);
            } else {
                version.set_font(Some(Font::get(
                    font_size_small() as i32,
                    Font::get_default_path(),
                )));
                version.set_color(0x5E5E5EFF);
            }
            // MiSTerStation's version in place of ES's
            version.set_text(&format!(
                "MISTERSTATION V{}{build_date}",
                string_util::to_upper(MISTERSTATION_VERSION_STRING)
            ));
            version.set_horizontal_alignment(Alignment::Center);
        }
        self.base.add_child(self.version.clone());
    }

    /// `addEntry` (ES's `color` is always `0x777777FF`; Batocera: the menu
    /// theme's text color and font), with Batocera's `iconName`: the
    /// theme's menu icon before the label, when the theme's `menu` view
    /// has one.
    /// UNLOCK USER INTERFACE MODE (Batocera's), unless the mode is
    /// forced on the command line (upstream 2a275584).
    fn add_unlock_entry(&mut self) {
        if can_unlock_ui_mode() {
            self.add_entry(
                tr("UNLOCK USER INTERFACE MODE"),
                true,
                exit_kid_mode,
                "iconAdvanced",
            );
        }
    }

    fn add_entry(
        &mut self,
        name: &str,
        add_arrow: bool,
        func: impl Fn() + 'static,
        icon_name: &str,
    ) {
        let color = menu_theme().text_color;
        let font = font_medium();

        // populate the list
        let mut row = ComponentListRow::new();
        add_menu_icon(&mut row, icon_name, color, &font);
        row.add_element(
            gui_component::make(TextComponent::with_text(
                name,
                font,
                color,
                Alignment::start(),
            )),
            true,
            true,
        );

        if add_arrow {
            let bracket = make_arrow();
            row.add_element(bracket, false, true);
        }

        row.make_accept_input_handler(func);

        self.menu.borrow_mut().add_row(&row, false);
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mVersion`.
    #[cfg(test)]
    pub fn version(&self) -> &Rc<RefCell<TextComponent>> {
        &self.version
    }
}

/// `openScraperSettings`.
/// `rootFolder->sort(getSortTypeFromString(rootFolder->getSortName()))`.
///
/// ES bug fixed: ES passes getSortName(), the root folder's name (the
/// system's full name), not its sort description, so changing "ignore
/// articles" re-sorted every list "name, ascending" whatever sort the user
/// had chosen; the current sort is applied again.
fn sort_again(root: &FileDataRef) {
    root.sort(&get_sort_type_from_string(&root.get_sort_description()));
}

fn open_scraper_settings() {
    let mut s = GuiSettings::new(tr("SCRAPER"));

    // scrape from
    let scraper_list = OptionListComponent::<String>::new(tr("SCRAPE FROM"), false);
    let scrapers = get_scraper_list();

    // Select either the first entry of the one read from the settings, just in case the scraper from settings has vanished.
    // ES bug fixed: ES selects nothing when the scraper vanished (a
    // `Scraper` left by an older ES), and closing the menu then aborts on
    // getSelected()'s std::out_of_range; the first entry is selected, as
    // the comment above intends.
    let scraper = settings::get_string("Scraper");
    let vanished = !scrapers.contains(&scraper);
    for (i, it) in scrapers.iter().enumerate() {
        scraper_list
            .borrow_mut()
            .add(it, it.clone(), *it == scraper || (vanished && i == 0));
    }

    s.add_with_label(tr("SCRAPE FROM"), scraper_list.clone());
    s.add_save_func(move || settings::set_string("Scraper", &scraper_list.borrow().get_selected()));

    // scrape ratings
    s.add_switch(tr("SCRAPE RATINGS"), "", "ScrapeRatings", true, None);

    // Batocera's scraper rows
    let flags = MenuFlagsRef::default();
    menu_stubs::scraper_settings_rows(&mut s, &flags);

    // scrape now
    let open_scrape_now = || window::push_gui(gui_component::make(GuiScraperStart::new()));
    let saver = s.save_handle();
    let open_and_save = move || {
        saver.save();
        open_scrape_now();
    };
    s.add_sub_menu(tr("SCRAPE NOW"), open_and_save);

    add_finalizer(&mut s, flags);
    window::push_gui(gui_component::make(s));
}

/// The rows of an option list of strings: `values`, plus the current
/// value of `setting` when it is set and not one of them; the current
/// value is selected (ES's audio card / device lists).
#[cfg(any(target_os = "linux", feature = "omxplayer"))]
fn add_setting_values(
    list: &Rc<RefCell<OptionListComponent<String>>>,
    values: &[&str],
    setting: &str,
) {
    let mut values: Vec<String> = values.iter().map(|v| (*v).to_owned()).collect();
    if !settings::get_string(setting).is_empty() && !values.contains(&settings::get_string(setting))
    {
        values.push(settings::get_string(setting));
    }
    for it in &values {
        list.borrow_mut()
            .add(it, it.clone(), settings::get_string(setting) == *it);
    }
}

/// `openSoundSettings`.
fn open_sound_settings() {
    let mut s = GuiSettings::new(tr("SOUND SETTINGS"));

    let flags = MenuFlagsRef::default();

    // volume
    let volume = gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"));
    volume
        .borrow_mut()
        .set_value(volume_control::get_volume() as f32);
    // Batocera: the volume follows the slider while it moves
    let live_volume = LiveSlider::new(volume.clone(), |value| {
        ext::set_volume(math::round(value) as i32);
    });
    s.add_with_label(tr("SYSTEM VOLUME"), gui_component::make(live_volume));
    s.add_save_func(move || {
        let value = math::round(volume.borrow().get_value()) as i32;
        ext::set_volume(value);
        // Batocera: persisted, restored at startup
        system_conf::set(VOLUME_KEY, &value.to_string());
    });

    if ui_mode_controller::is_ui_mode_full() {
        #[cfg(target_os = "linux")]
        {
            // audio card
            let audio_card = OptionListComponent::<String>::new(tr("AUDIO CARD"), false);
            add_setting_values(
                &audio_card,
                &["default", "sysdefault", "dmix", "hw", "plughw", "null"],
                "AudioCard",
            );
            s.add_with_label(tr("AUDIO CARD"), audio_card.clone());
            // Lean: ES re-opens the mixer in both save functions, even when
            // neither row changed (on a MiSTer, `device.bin` and
            // `Volume.dat` read twice at each close); it is re-opened once,
            // after AUDIO DEVICE's save, when one of them changed
            let mixer_changed = Rc::new(Cell::new(false));
            let changed = mixer_changed.clone();
            s.add_save_func(move || {
                let selected = audio_card.borrow().get_selected();
                changed.set(settings::get_string("AudioCard") != selected);
                settings::set_string("AudioCard", &selected);
            });

            // volume control device
            let vol_dev = OptionListComponent::<String>::new(tr("AUDIO DEVICE"), false);
            add_setting_values(
                &vol_dev,
                &[
                    "PCM",
                    "HDMI",
                    "Headphone",
                    "Speaker",
                    "Master",
                    "Digital",
                    "Analogue",
                ],
                "AudioDevice",
            );
            s.add_with_label(tr("AUDIO DEVICE"), vol_dev.clone());
            s.add_save_func(move || {
                let selected = vol_dev.borrow().get_selected();
                let changed =
                    mixer_changed.get() || settings::get_string("AudioDevice") != selected;
                settings::set_string("AudioDevice", &selected);
                if changed {
                    volume_control::deinit();
                    volume_control::init();
                }
            });
        }

        // disable sounds
        let sounds_enabled = gui_component::make(SwitchComponent::new(false));
        sounds_enabled
            .borrow_mut()
            .set_state(settings::get_bool("EnableSounds"));
        s.add_with_label(tr("ENABLE NAVIGATION SOUNDS"), sounds_enabled.clone());
        s.add_save_func(move || {
            if sounds_enabled.borrow().get_state() && !settings::get_bool("EnableSounds") {
                power_saver::leave_instant_mode();
            }
            settings::set_bool("EnableSounds", sounds_enabled.borrow().get_state());
        });

        s.add_switch(tr("ENABLE VIDEO AUDIO"), "", "VideoAudio", true, None);

        #[cfg(feature = "omxplayer")]
        {
            // OMX player Audio Device
            let omx_audio_dev =
                OptionListComponent::<String>::new(tr("OMX PLAYER AUDIO DEVICE"), false);
            // RPi Specific  Audio Cards
            add_setting_values(
                &omx_audio_dev,
                &[
                    "local",
                    "hdmi",
                    "both",
                    "alsa",
                    "alsa:hw:0,0",
                    "alsa:hw:1,0",
                ],
                "OMXAudioDev",
            );
            s.add_with_label(tr("OMX PLAYER AUDIO DEVICE"), omx_audio_dev.clone());
            s.add_save_func(move || {
                let selected = omx_audio_dev.borrow().get_selected();
                if settings::get_string("OMXAudioDev") != selected {
                    settings::set_string("OMXAudioDev", &selected);
                }
            });
        }
    }

    // Batocera's music rows
    menu_stubs::sound_settings_rows(&mut s, &flags);

    add_finalizer(&mut s, flags);
    window::push_gui(gui_component::make(s));
}

/// The system configuration key keeping the system volume (Batocera's
/// `audio.volume`), restored at startup.
pub const VOLUME_KEY: &str = "audio.volume";

/// A slider calling `on_change` whenever its value changes, while it
/// moves (Batocera's `SliderComponent::setOnValueChanged`, which ES's
/// slider has not): it wraps the slider and watches its value after each
/// input and update.
pub struct LiveSlider {
    base: GuiComponentBase,
    slider: Rc<RefCell<SliderComponent>>,
    last: f32,
    on_change: Box<dyn Fn(f32)>,
}

impl LiveSlider {
    pub fn new(slider: Rc<RefCell<SliderComponent>>, on_change: impl Fn(f32) + 'static) -> Self {
        let (last, size) = {
            let s = slider.borrow();
            (s.get_value(), s.get_size())
        };
        let mut live = Self {
            base: GuiComponentBase::new(),
            slider: slider.clone(),
            last,
            on_change: Box::new(on_change),
        };
        live.base.add_child(slider);
        live.set_size(size.x, size.y);
        live
    }

    /// Calls `on_change` if the value moved since the last call.
    fn notify(&mut self) {
        let value = self.slider.borrow().get_value();
        if value != self.last {
            self.last = value;
            (self.on_change)(value);
        }
    }
}

impl GuiComponent for LiveSlider {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let consumed = self.slider.borrow_mut().input(config, input);
        self.notify();
        consumed
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        self.notify();
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.slider.borrow_mut().set_size(size.x, size.y);
    }

    fn on_focus_gained(&mut self) {
        self.slider.borrow_mut().on_focus_gained();
    }

    fn on_focus_lost(&mut self) {
        self.slider.borrow_mut().on_focus_lost();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.slider.borrow_mut().get_help_prompts()
    }
}

/// `openUISettings`.
fn open_ui_settings() {
    let mut s = GuiSettings::new(tr("UI SETTINGS"));
    let flags = MenuFlagsRef::default();

    //UI mode
    let ui_mode_selection = OptionListComponent::<String>::new(tr("UI MODE"), false);
    let ui_modes = ui_mode_controller::get_ui_modes();
    for it in &ui_modes {
        // Batocera: the mode's name translated, the setting ES's value
        ui_mode_selection.borrow_mut().add(
            tr(it),
            it.clone(),
            settings::get_string("UIMode") == *it,
        );
    }
    s.add_with_label(tr("UI MODE"), ui_mode_selection.clone());
    s.add_save_func(move || {
        let selected_mode = ui_mode_selection.borrow().get_selected();
        if selected_mode != "Full" {
            let mut msg = locale::fmt(
                tr("You are changing the UI to a restricted mode:\n{}\n"),
                &[&tr(&selected_mode)],
            );
            msg += tr("This will hide most menu-options to prevent changes to the system.\n");
            msg += tr("To unlock and return to the full UI, enter this code: \n");
            confirm_restricted_ui_mode(msg, selected_mode, "UI mode");
        }
    });

    // screensaver
    s.add_sub_menu(tr("SCREENSAVER SETTINGS"), open_screensaver_options);

    // quick system select (left/right in game list view)
    s.add_switch(
        tr("QUICK SYSTEM SELECT"),
        "",
        "QuickSystemSelect",
        true,
        None,
    );

    // carousel transition option
    let move_carousel = gui_component::make(SwitchComponent::new(false));
    move_carousel
        .borrow_mut()
        .set_state(settings::get_bool("MoveCarousel"));
    s.add_with_label(tr("CAROUSEL TRANSITIONS"), move_carousel.clone());
    s.add_save_func(move || {
        if move_carousel.borrow().get_state() && !settings::get_bool("MoveCarousel") {
            power_saver::leave_instant_mode();
        }
        settings::set_bool("MoveCarousel", move_carousel.borrow().get_state());
    });

    // transition style (Batocera: also "fade & slide" and "auto")
    let transition_style = OptionListComponent::<String>::new(tr("TRANSITION STYLE"), false);
    let transitions = [
        n_("fade"),
        n_("slide"),
        n_("instant"),
        n_("fade & slide"),
        n_("auto"),
    ];
    for it in transitions {
        // Batocera: the style's name translated, the setting ES's value
        transition_style.borrow_mut().add(
            tr(it),
            it.to_owned(),
            settings::get_string("TransitionStyle") == it,
        );
    }
    s.add_with_label(tr("TRANSITION STYLE"), transition_style.clone());
    s.add_save_func(move || {
        if settings::get_string("TransitionStyle") == "instant"
            && transition_style.borrow().get_selected() != "instant"
        {
            power_saver::leave_instant_mode();
        }
        settings::set_string("TransitionStyle", &transition_style.borrow().get_selected());
    });

    // theme set
    let theme_sets = ThemeData::get_theme_sets();

    if !theme_sets.is_empty() {
        let current = settings::get_string("ThemeSet");
        let selected_set = if theme_sets.contains_key(&current) {
            current
        } else {
            theme_sets.keys().next().cloned().unwrap_or_default()
        };

        let theme_set = OptionListComponent::<String>::new(tr("THEME SET"), false);
        for name in theme_sets.keys() {
            theme_set
                .borrow_mut()
                .add(name, name.clone(), *name == selected_set);
        }
        s.add_with_label(tr("THEME SET"), theme_set.clone());

        let theme_list = theme_set.clone();
        s.add_save_func(move || {
            let mut need_reload = false;
            let old_theme = settings::get_string("ThemeSet");
            let selected = theme_list.borrow().get_selected();
            if old_theme != selected {
                need_reload = true;
                // Batocera: the old theme's choices are kept in
                // themesettings/<theme>.cfg, the new theme's restored
                gui_theme_configuration::save_subset_settings(&old_theme);
            }

            settings::set_string("ThemeSet", &selected);

            if need_reload {
                gui_theme_configuration::reset_theme_choices();
                gui_theme_configuration::load_subset_settings(&selected);
                scripting::fire_event("theme-changed", &[&selected, &old_theme]);
                ext::update_systems_list();
                ext::reload_all(true); // TODO - replace this with some sort of signal-based implementation
            }
        });

        // Batocera: the theme's options and view styles
        if let Some(theme) = ext::current_theme()
            && (theme.has_subsets() || theme.has_view("grid"))
        {
            s.add_sub_menu(tr("THEME CONFIGURATION"), move || {
                gui_theme_configuration::open_theme_configuration(Some(
                    &theme_set.borrow().get_selected(),
                ));
            });
        }
    }

    // GameList view style (Batocera: the theme's views)
    let gamelist_style = OptionListComponent::<String>::new(tr("GAMELIST VIEW STYLE"), false);
    let styles = gui_theme_configuration::gamelist_view_styles(ext::current_theme().as_deref());
    let view_preference = settings::get_string("GamelistViewStyle");
    // Batocera: a style the theme lacks shows "automatic"
    let found = styles.iter().any(|(value, _)| *value == view_preference);
    for (i, (value, name)) in styles.iter().enumerate() {
        gamelist_style.borrow_mut().add(
            name,
            value.clone(),
            view_preference == *value || (!found && i == 0),
        );
    }
    s.add_with_label(tr("GAMELIST VIEW STYLE"), gamelist_style.clone());
    let shown = gamelist_style.borrow().get_selected();
    s.add_save_func(move || {
        let mut need_reload = false;
        let selected = gamelist_style.borrow().get_selected();
        // MiSTerStation: an untouched row keeps the setting (THEME
        // CONFIGURATION's reset, opened from this menu, may have changed it)
        if selected == shown {
            return;
        }
        if settings::get_string("GamelistViewStyle") != selected {
            need_reload = true;
        }
        settings::set_string("GamelistViewStyle", &selected);
        if need_reload {
            ext::reload_all(false);
        }
    });

    // Optionally ignore leading articles when sorting game titles
    let ignore_articles = gui_component::make(SwitchComponent::new(false));
    ignore_articles
        .borrow_mut()
        .set_state(settings::get_bool("IgnoreLeadingArticles"));
    s.add_with_label(
        tr("IGNORE ARTICLES (NAME SORT ONLY)"),
        ignore_articles.clone(),
    );
    s.add_save_func(move || {
        let articles_are_ignored = settings::get_bool("IgnoreLeadingArticles");
        let state = ignore_articles.borrow().get_state();
        settings::set_bool("IgnoreLeadingArticles", state);
        if state != articles_are_ignored {
            //For each system...
            for system in system_data::system_vector() {
                //Apply sort recursively
                let root = system.get_root_folder().clone();
                sort_again(&root);

                //Notify that the root folder was sorted
                view_controller::get()
                    .get_game_list_view(&system)
                    .borrow_mut()
                    .on_file_changed(&root, FileChangeType::FileSorted);
            }

            //Display popup to inform user
            // (Batocera: a toast, stacked with the others)
            window::display_notification_message(tr("Files sorted"), 4000);
        }
    });

    // lb/rb uses full screen size paging instead of -10/+10 steps
    s.add_switch(
        tr("USE FULL SCREEN PAGING FOR LB/RB"),
        "",
        "UseFullscreenPaging",
        true,
        None,
    );

    // Optionally start in selected system
    let systemfocus_list = OptionListComponent::<String>::new(tr("START ON SYSTEM"), false);
    systemfocus_list.borrow_mut().add(
        tr("NONE"),
        String::new(),
        settings::get_string("StartupSystem").is_empty(),
    );
    // Batocera: the system shown when MiSTerStation last quit
    systemfocus_list.borrow_mut().add(
        tr("RESTORE LAST SELECTED"),
        "lastsystem".to_owned(),
        settings::get_string("StartupSystem") == "lastsystem",
    );
    for system in system_data::system_vector() {
        if "retropie" != system.get_name() {
            systemfocus_list.borrow_mut().add(
                system.get_name(),
                system.get_name().to_owned(),
                settings::get_string("StartupSystem") == system.get_name(),
            );
        }
    }
    s.add_with_label(tr("START ON SYSTEM"), systemfocus_list.clone());
    s.add_save_func(move || {
        let selected = systemfocus_list.borrow().get_selected();
        // Batocera forgets the last system when the choice is saved; only
        // a change does here, so that closing the menu keeps it
        if settings::get_string("StartupSystem") != selected {
            settings::set_string("LastSystem", "");
        }
        settings::set_string("StartupSystem", &selected);
    });

    // Batocera: the system's game list rather than the system view
    s.add_switch(tr("START ON GAMELIST"), "", "StartupOnGameList", true, None);

    // show help
    s.add_switch(tr("ON-SCREEN HELP"), "", "ShowHelpPrompts", true, None);

    // enable filters (ForceDisableFilters)
    add_enable_filters_row(&mut s, tr("ENABLE FILTERS"), "");

    // hide start menu in Kid and/or Kiosk Mode
    let disable_start = OptionListComponent::<String>::new(tr("DISABLE START MENU"), false);
    let now = (
        settings::get_bool("DisableKidStartMenu"),
        settings::get_bool("DisableKioskStartMenu"),
    );
    for (label, value, modes) in [
        (tr("ALWAYS SHOW"), "none", (false, false)),
        (tr("DISABLE IN KID MODE"), "kid", (true, false)),
        (tr("DISABLE IN KIOSK MODE"), "kiosk", (false, true)),
        (tr("DISABLE IN KID AND KIOSK MODES"), "both", (true, true)),
    ] {
        disable_start
            .borrow_mut()
            .add(label, value.to_owned(), now == modes);
    }
    s.add_with_label(tr("DISABLE START MENU"), disable_start.clone());
    s.add_save_func(move || {
        let selected = disable_start.borrow().get_selected();
        settings::set_bool(
            "DisableKidStartMenu",
            selected == "kid" || selected == "both",
        );
        settings::set_bool(
            "DisableKioskStartMenu",
            selected == "kiosk" || selected == "both",
        );
    });

    add_batocera_ui_settings(&mut s, &flags);

    add_finalizer(&mut s, flags);
    window::push_gui(gui_component::make(s));
}

/// `openOtherSettings`.
fn open_other_settings() {
    let mut s = GuiSettings::new(tr("OTHER SETTINGS"));
    let flags = MenuFlagsRef::default();

    // maximum vram (Batocera: 40 Mb at least)
    let max_vram = gui_component::make(SliderComponent::new(40.0, 1000.0, 10.0, "Mb"));
    max_vram
        .borrow_mut()
        .set_value(settings::get_int("MaxVRAM") as f32);
    s.add_with_label(tr("VRAM LIMIT"), max_vram.clone());
    s.add_save_func(move || {
        settings::set_int("MaxVRAM", math::round(max_vram.borrow().get_value()) as i32);
    });

    // power saver
    let power_saver_list = OptionListComponent::<String>::new(tr("POWER SAVER MODES"), false);
    let modes = [n_("disabled"), n_("default"), n_("enhanced"), n_("instant")];
    for it in modes {
        // Batocera: the mode's name translated, the setting ES's value
        power_saver_list.borrow_mut().add(
            tr(it),
            it.to_owned(),
            settings::get_string("PowerSaverMode") == it,
        );
    }
    s.add_with_label(tr("POWER SAVER MODES"), power_saver_list.clone());
    s.add_save_func(move || {
        let selected = power_saver_list.borrow().get_selected();
        if settings::get_string("PowerSaverMode") != "instant" && selected == "instant" {
            settings::set_string("TransitionStyle", "instant");
            settings::set_bool("MoveCarousel", false);
            settings::set_bool("EnableSounds", false);
        }
        settings::set_string("PowerSaverMode", &selected);
        power_saver::init();
    });

    // gamelists
    let gamelists_save_mode = OptionListComponent::<String>::new(tr("SAVE METADATA"), false);
    let save_modes = [n_("on exit"), n_("always"), n_("never")];

    for it in save_modes {
        // the mode's name translated, the setting ES's value
        gamelists_save_mode.borrow_mut().add(
            tr(it),
            it.to_owned(),
            settings::get_string("SaveGamelistsMode") == it,
        );
    }
    s.add_with_label(tr("SAVE METADATA"), gamelists_save_mode.clone());
    s.add_save_func(move || {
        settings::set_string(
            "SaveGamelistsMode",
            &gamelists_save_mode.borrow().get_selected(),
        );
    });

    s.add_switch(
        tr("PARSE GAMESLISTS ONLY"),
        "",
        "ParseGamelistOnly",
        true,
        None,
    );

    s.add_switch(tr("ASYNC FILE IO"), "", "AsyncFileIO", true, None);

    s.add_switch(tr("SEARCH FOR LOCAL ART"), "", "LocalArt", true, None);

    // hidden files
    s.add_switch(tr("SHOW HIDDEN FILES"), "", "ShowHiddenFiles", true, None);

    #[cfg(feature = "omxplayer")]
    {
        // Video Player - VideoOmxPlayer
        let omx_player = gui_component::make(SwitchComponent::new(false));
        omx_player
            .borrow_mut()
            .set_state(settings::get_bool("VideoOmxPlayer"));
        s.add_with_label(tr("USE OMX PLAYER (HW ACCELERATED)"), omx_player.clone());
        s.add_save_func(move || {
            // need to reload all views to re-create the right video components
            let mut need_reload = false;
            let state = omx_player.borrow().get_state();
            if settings::get_bool("VideoOmxPlayer") != state {
                need_reload = true;
            }

            settings::set_bool("VideoOmxPlayer", state);

            if need_reload {
                view_controller::get().reload_all(false);
            }
        });
    }

    // hidden files
    s.add_switch(
        tr("INDEX FILES DURING SCREENSAVER"),
        "",
        "BackgroundIndexing",
        true,
        None,
    );

    // framerate
    s.add_switch(tr("SHOW FRAMERATE"), "", "DrawFramerate", true, None);

    add_batocera_other_settings(&mut s, &flags);

    add_finalizer(&mut s, flags);
    window::push_gui(gui_component::make(s));
}

/// `openConfigInput`.
fn open_config_input() {
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(
        tr("ARE YOU SURE YOU WANT TO CONFIGURE INPUT?"),
        || {
            window::push_gui(gui_component::make(GuiDetectDevice::new(false, None)));
        },
    )));
}

/// `quitES(mode)`. Unit tests record the request instead of quitting.
#[cfg(not(test))]
fn quit_es(mode: QuitMode) -> i32 {
    crate::core::platform::quit_es(mode)
}

#[cfg(test)]
fn quit_es(mode: QuitMode) -> i32 {
    tests::QUIT_REQUESTS.with(|q| q.borrow_mut().push(mode));
    0
}

/// `restart_es_fx`.
fn restart_es_fx() {
    scripting::fire_event("quit", &[]);
    if quit_es(QuitMode::Restart) != 0 {
        warn!("Restart terminated with non-zero result!");
    }
}

/// `quit_es_fx`.
fn quit_es_fx() {
    scripting::fire_event("quit", &[]);
    quit_es(QuitMode::Quit);
}

/// `reboot_sys_fx`.
fn reboot_sys_fx() {
    scripting::fire_event("quit", &["reboot"]);
    scripting::fire_event("reboot", &[]);
    if quit_es(QuitMode::Reboot) != 0 {
        warn!("Restart terminated with non-zero result!");
    }
}

/// RESTART SYSTEM without its confirmation, for other screens (the MiSTer
/// launch refused until a system update's restart).
pub fn reboot_system() {
    reboot_sys_fx();
}

/// `shutdown_sys_fx`.
fn shutdown_sys_fx() {
    scripting::fire_event("quit", &["shutdown"]);
    scripting::fire_event("shutdown", &[]);
    if quit_es(QuitMode::Shutdown) != 0 {
        warn!("Shutdown terminated with non-zero result!");
    }
}

/// `row.makeAcceptInputHandler(...)` of a quit row: `fx` itself, or a
/// "`question`" YES / NO box calling it.
fn make_quit_handler(
    row: &mut ComponentListRow,
    confirm_quit: bool,
    question: &'static str,
    fx: fn(),
) {
    if confirm_quit {
        row.make_accept_input_handler(move || {
            window::push_gui(gui_component::make(GuiMsgBox::yes_no(question, fx)));
        });
    } else {
        row.make_accept_input_handler(fx);
    }
}

/// `openQuitMenu` (also Batocera's `openQuitMenu_static`, the web API's
/// `/quit?confirm=menu`).
pub fn open_quit_menu() {
    let mut s = GuiSettings::new(tr("QUIT"));
    add_quit_rows(&mut s);
    window::push_gui(gui_component::make(s));
}

/// The rows of `openQuitMenu`, shared with the QUICK ACCESS menu
/// (Batocera's on a Batocera installation).
fn add_quit_rows(s: &mut GuiSettings) {
    if crate::core::installation::is_batocera() {
        batocera::add_quit_rows(s);
        return;
    }

    // command line switch
    let confirm_quit = settings::get_bool("ConfirmQuit");

    // the labels name MiSTerStation where ES names itself
    let mut row = ComponentListRow::new();
    if ui_mode_controller::is_ui_mode_full() {
        make_quit_handler(&mut row, confirm_quit, tr("REALLY RESTART?"), restart_es_fx);
        row.add_element(
            menu_text(tr("RESTART MISTERSTATION"), Alignment::start()),
            true,
            true,
        );
        s.add_row(&row);

        if settings::get_bool("ShowExit") {
            row.elements.clear();
            make_quit_handler(&mut row, confirm_quit, tr("REALLY QUIT?"), quit_es_fx);
            row.add_element(
                menu_text(tr("QUIT MISTERSTATION"), Alignment::start()),
                true,
                true,
            );
            s.add_row(&row);
        }
    }

    row.elements.clear();
    make_quit_handler(&mut row, confirm_quit, tr("REALLY RESTART?"), reboot_sys_fx);
    row.add_element(
        menu_text(tr("RESTART SYSTEM"), Alignment::start()),
        true,
        true,
    );
    s.add_row(&row);

    // plain ES mode: Batocera's SUSPEND SYSTEM where the system can
    // suspend (`api_system::es_suspend_command`)
    if crate::app::api_system::is_plain_es_mode()
        && crate::app::api_system::is_scripting_supported(crate::app::api_system::ScriptId::Suspend)
    {
        batocera::add_suspend_row(s);
    }

    row.elements.clear();
    make_quit_handler(
        &mut row,
        confirm_quit,
        tr("REALLY SHUTDOWN?"),
        shutdown_sys_fx,
    );
    row.add_element(
        menu_text(tr("SHUTDOWN SYSTEM"), Alignment::start()),
        true,
        true,
    );
    s.add_row(&row);

    add_fast_shutdown(s, confirm_quit);
}

/// `openScreensaverOptions`.
fn open_screensaver_options() {
    window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new(tr(
        "SCREENSAVER SETTINGS",
    ))));
}

/// `openCollectionSystemSettings`.
fn open_collection_system_settings() {
    // Batocera: not while a background scraper or hasher changes games
    if menu_stubs::scraper_is_running() || hasher::is_running() {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr(
            "THIS FUNCTION IS DISABLED WHILE THE SCRAPER IS RUNNING",
        ))));
        return;
    }
    gui_collection_systems_options::open();
}

// Batocera additions ----------------------------------------------------------

/// Adds the save function acting on `flags` (Batocera's `onFinalize`
/// reading the menu variables): added last, it runs once every row saved,
/// whether the menu closes with B, BACK or START. The flags are cleared
/// once acted on (SCRAPE NOW saves before the menu closes).
fn add_finalizer(s: &mut GuiSettings, flags: MenuFlagsRef) {
    s.add_save_func(move || apply_flags(&flags));
}

/// Batocera's `onFinalize`: "REBOOT REQUIRED" (or quitting with
/// `--exit-on-reboot-required`), then the games or the views reloaded.
fn apply_flags(flags: &MenuFlags) {
    let exit_reboot = flags.exit_reboot.take();
    if flags.reboot.take() || exit_reboot {
        ext::reboot_required(exit_reboot);
    }
    let reload_all = flags.reload_all.take();
    if flags.reload_games.take() {
        ext::reload_all_games(false);
    } else if reload_all {
        ext::reload_all(false);
    }
}

/// An entry running a hook's action.
fn action(func: MenuAction) -> Option<Rc<dyn Fn()>> {
    Some(Rc::new(func))
}

/// Whether the MiSTer system menus are on (`mister::system::enabled`,
/// feature `mister-system`).
fn mister_system_enabled() -> bool {
    #[cfg(any(feature = "mister-system", test))]
    {
        crate::app::mister::system::enabled()
    }
    #[cfg(not(any(feature = "mister-system", test)))]
    {
        false
    }
}

/// Whether the main menu shows SYSTEM SETTINGS: the MiSTer system menus
/// are on and one of their entries exists.
fn has_system_settings() -> bool {
    (mister_system_enabled()
        && (menu_stubs::system_information().is_some()
            || menu_stubs::MISTER_SYSTEM_ENTRIES
                .iter()
                .any(|(_, hook)| hook().is_some())))
        || es_mode_brightness()
}

/// Plain ES mode with a controllable backlight
/// (`api_system::has_backlight`): Batocera's BRIGHTNESS, in SYSTEM
/// SETTINGS > HARDWARE as Batocera shows it.
fn es_mode_brightness() -> bool {
    crate::app::api_system::is_plain_es_mode() && crate::app::api_system::has_backlight()
}

/// SYSTEM SETTINGS (MiSTer system menus): INFORMATION, then the entries
/// of [`menu_stubs::MISTER_SYSTEM_ENTRIES`] that exist. In plain ES mode,
/// HARDWARE > BRIGHTNESS when the system has a backlight.
fn open_system_settings() {
    let mut s = GuiSettings::new(tr("SYSTEM SETTINGS"));
    if es_mode_brightness() {
        s.add_group(tr("HARDWARE"));
        batocera::add_brightness_rows(&mut s);
    }
    if let Some(func) = menu_stubs::system_information() {
        s.add_entry(tr("INFORMATION"), true, action(func), false, false);
    }
    for (label, hook) in menu_stubs::MISTER_SYSTEM_ENTRIES {
        if let Some(func) = hook() {
            s.add_entry(tr(label), true, action(func), false, false);
        }
    }
    gui_romm_settings::add_enable_switch(&mut s, reopen_main_menu);
    window::push_gui(gui_component::make(s));
}

/// ROMM, once its integration is on (Batocera's icon of it).
fn add_romm_entry(gui: &mut GuiMenu) {
    if crate::app::romm::config::is_enabled() {
        gui.add_entry(tr("ROMM"), true, gui_romm_settings::open, "iconCloud");
    }
}

/// Whether the menu offers UNLOCK USER INTERFACE MODE: not when the mode
/// is forced on the command line (`--force-kiosk` / `--force-kid`), which
/// the passkey cannot lift (upstream 2a275584).
fn can_unlock_ui_mode() -> bool {
    !settings::get_bool("ForceKiosk") && !settings::get_bool("ForceKid")
}

/// `exitKidMode`: the passkey box ("Basic", the only mode Batocera
/// unlocks without the passkey, is not ported).
fn exit_kid_mode() {
    window::push_gui(gui_component::make(GuiUnlockUiMode::new()));
}

/// Batocera's `ExitKidModeMsgBox`: a menu saying "ENTER THE CODE NOW TO
/// UNLOCK" that listens for the UI mode passkey. B is part of the passkey,
/// so only the BACK button closes it; once unlocked, every menu closes
/// (the view controller then reloads in the full mode).
pub struct GuiUnlockUiMode {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
}

impl GuiUnlockUiMode {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut gui = Self {
            base: GuiComponentBase::new(),
            menu: gui_component::make(MenuComponent::new(tr("UNLOCK USER INTERFACE MODE"))),
        };
        let id = gui.base.id();
        {
            let mut menu = gui.menu.borrow_mut();
            let mut row = ComponentListRow::new();
            row.add_element(
                menu_text(tr("ENTER THE CODE NOW TO UNLOCK"), Alignment::start()),
                true,
                true,
            );
            menu.add_row(&row, false);
            menu.add_button(tr("BACK"), "go back", move || window::remove_gui(id));
        }
        gui.base.add_child(gui.menu.clone());
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        // Batocera: centered when menus are full screen
        let pos = menu_position(gui.menu.borrow().get_size());
        gui.menu.borrow_mut().set_position(pos.x, pos.y, 0.0);
        gui
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

impl GuiComponent for GuiUnlockUiMode {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if ui_mode_controller::listen(config, input) {
            window::defer(gui_settings::delete_guis_above_view_controller);
            return true;
        }
        self.menu.borrow_mut().input(config, input)
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.menu.borrow_mut().get_help_prompts()
    }
}

/// UI SETTINGS rows Batocera adds after ES's: language, launch transition,
/// media while scrolling, Degauss's text scroll speed, quick jump letter,
/// game options with the north button, UI preloading, the display rows,
/// then the global game list rows (GAMELIST OPTIONS and ICONS).
fn add_batocera_ui_settings(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    // language
    let f = flags.clone();
    add_language_row(s, move || {
        // sorts, filters and theme `lang` filters follow the language
        f.reload_all.set(true);
        // Batocera: the main menu rebuilt in the new language
        // (`reloadGuiMenu`)
        window::defer(reopen_main_menu);
    });

    s.add_option_list(
        tr("GAME LAUNCH TRANSITION"),
        "",
        &[
            ("auto", "auto"),
            ("fade", "fade"),
            ("fast fade", "fast fade"),
            ("slide", "slide"),
            ("fast slide", "fast slide"),
            ("instant", "instant"),
        ],
        "GameTransitionStyle",
        true,
        None,
    );
    s.add_switch(
        tr("GAME MEDIAS DURING FAST SCROLLING"),
        "",
        "ScrollLoadMedias",
        true,
        None,
    );
    add_text_scroll_speed_row(s);
    add_artwork_aspect_row(s, flags);
    s.add_sub_menu(tr("HOLD SHORTCUTS"), open_hold_shortcuts);
    s.add_switch(tr("QUICK JUMP LETTER"), "", "QuickJumpLetter", true, None);
    let f = flags.clone();
    s.add_switch(
        tr("ACCESS GAME OPTIONS WITH NORTH BUTTON"),
        tr("Switches to short-press North for Savestates & long-press South button for Game Options"),
        "GameOptionsAtNorth",
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
    add_prefetch_row(s);
    s.add_switch(
        tr("PRELOAD UI ELEMENTS ON BOOT"),
        tr("Reduces lag when entering gamelists from the system menu, increases boot time"),
        "PreloadUI",
        true,
        None,
    );

    menu_stubs::ui_display_rows(s, flags);

    // Batocera: its GAMELIST OPTIONS and ICONS groups, after the display
    // rows as in its USER INTERFACE SETTINGS; the collections updated
    // before the finalizer reloads the views (Batocera's `onFinalize`)
    let reload_collections = Rc::new(Cell::new(false));
    batocera::add_gamelist_option_groups(s, flags, &reload_collections, true);
    s.add_save_func(move || {
        if reload_collections.take() {
            ext::update_systems_list();
        }
    });
}

/// Degauss's image preparation (`artwork_prefetch`), on by default (both
/// forms of the menu).
pub(crate) fn add_prefetch_row(s: &mut GuiSettings) {
    s.add_switch(
        tr("PREPARE NEARBY ARTWORK"),
        tr("Reads the artwork of the next games while the list is at rest."),
        crate::app::views::artwork_prefetch::SETTING,
        true,
        None,
    );
}

/// Degauss's HOLD SHORTCUTS (UI SETTINGS, both forms of the menu): the
/// shortcut run by a one-second hold of A, B, X or Y while browsing
/// (`app::views::hold_shortcuts`), NONE by default.
fn open_hold_shortcuts() {
    let mut s = GuiSettings::new(tr("HOLD SHORTCUTS"));
    crate::app::views::hold_shortcuts::add_rows(&mut s);
    window::push_gui(gui_component::make(s));
}

/// Degauss's ARTWORK ASPECT RATIO ("Artwork Scale Factor", UI SETTINGS,
/// both forms of the menu): the screen's shape the game lists' artwork is
/// sized for, FRAMEBUFFER (square pixels, the default), 4:3 or 16:9
/// (`image_component::ARTWORK_ASPECT_RATIO`); the views are rebuilt when
/// it changes.
fn add_artwork_aspect_row(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    let f = flags.clone();
    s.add_option_list(
        tr("ARTWORK ASPECT RATIO"),
        tr("The shape of the screen, for game artwork to keep its proportions on CRT modes."),
        &[(tr("FRAMEBUFFER"), ""), ("4:3", "4:3"), ("16:9", "16:9")],
        crate::core::components::image_component::ARTWORK_ASPECT_RATIO,
        true,
        Some(Rc::new(move || f.reload_all.set(true))),
    );
}

/// Degauss's TEXT SCROLL SPEED (UI SETTINGS, both forms of the menu): the
/// sideways scrolling speed of the texts too wide for their box, SLOW,
/// NORMAL (ES's pace, the default) or FAST
/// (`text_component::TEXT_SCROLL_SPEED`).
fn add_text_scroll_speed_row(s: &mut GuiSettings) {
    s.add_option_list(
        tr("TEXT SCROLL SPEED"),
        tr("How fast the texts too long for their box scroll sideways."),
        &[
            (tr("SLOW"), "slow"),
            (tr("NORMAL"), "normal"),
            (tr("FAST"), "fast"),
        ],
        crate::core::components::text_component::TEXT_SCROLL_SPEED,
        true,
        None,
    );
}

/// Batocera's `reloadGuiMenu`: the main menu under the closing submenu is
/// replaced by a new one, built in the new language.
fn reopen_main_menu() {
    let menu = window::gui_stack()
        .into_iter()
        .find(|g| g.borrow().as_any().is::<GuiMenu>());
    if let Some(menu) = menu {
        let id = menu.borrow().id();
        window::remove_gui(id);
        window::push_gui(gui_component::make(GuiMenu::with_animation(false)));
    }
}

/// The system configuration key of the language (`Language` setting).
const LANGUAGE_KEY: &str = "system.language";

/// Batocera's LANGUAGE (REGION) row (`system.language`, UI SETTINGS and
/// SYSTEM SETTINGS): its save function sets the language, applies its
/// catalog at once and calls `on_change` (what each menu rebuilds)
/// when the selection is not the one the menu opened with (Batocera's
/// `language_choice->changed()`: an alias such as `fr`, which selects
/// FRANÇAIS, is kept while that entry stays selected).
fn add_language_row(s: &mut GuiSettings, on_change: impl Fn() + 'static) {
    let language = system_conf::get(LANGUAGE_KEY);
    let language = if language.is_empty() {
        "en_US".to_owned()
    } else {
        language
    };
    let language_choice = OptionListComponent::<String>::new(tr("LANGUAGE"), false);
    // `firstSelected`
    let mut initial = None;
    {
        let mut list = language_choice.borrow_mut();
        for (name, code, alias) in LANGUAGES {
            let selected = language == *code || (!alias.is_empty() && language == *alias);
            if selected {
                initial = Some((*code).to_owned());
            }
            // Batocera: the Arabic and Hebrew names are put in display order
            // here when the UI is left to right (the right-to-left layout
            // does it otherwise)
            let shown = if locale::is_rtl() {
                std::borrow::Cow::Borrowed(*name)
            } else {
                rtl::visual(name)
            };
            list.add(&shown, (*code).to_owned(), selected);
        }
        if initial.is_none() {
            // a language set by hand stays selectable
            list.add(&language, language.clone(), true);
        }
    }
    let initial = initial.unwrap_or(language);
    s.add_with_label(tr("LANGUAGE (REGION)"), language_choice.clone());
    s.add_save_func(move || {
        let selected = language_choice.borrow().get_selected();
        if selected != initial && system_conf::set(LANGUAGE_KEY, &selected) {
            locale::set_language(&selected);
            on_change();
        }
    });
}

/// Batocera's LANGUAGE (REGION) list: native name (never translated), code,
/// and the short code also selecting it.
const LANGUAGES: &[(&str, &str, &str)] = &[
    ("العربية", "ar_YE", ""),
    ("CATALÀ", "ca_ES", ""),
    ("ČEŠTINA", "cs_CZ", ""),
    ("CYMRAEG", "cy_GB", ""),
    ("DEUTSCH", "de_DE", ""),
    ("ΕΛΛΗΝΙΚΆ", "el_GR", ""),
    ("ENGLISH (US)", "en_US", "en"),
    ("ENGLISH (UK)", "en_GB", ""),
    ("ESPAÑOL", "es_ES", "es"),
    ("ESPAÑOL MEXICANO", "es_MX", ""),
    ("EUSKARA", "eu_ES", ""),
    ("SUOMI", "fi_FI", ""),
    ("FRANÇAIS", "fr_FR", "fr"),
    ("GALEGO", "gl_ES", ""),
    ("עברית", "he_IL", ""),
    ("HRVATSKI", "hu_HU", ""),
    ("BAHASA INDONESIA", "id_ID", ""),
    ("ITALIANO", "it_IT", ""),
    ("日本語", "ja_JP", ""),
    ("한국어", "ko_KR", "ko"),
    ("NORSK BOKMÅL", "nb_NO", ""),
    ("NEDERLANDS", "nl_NL", ""),
    ("NORSK NYNORSK", "nn_NO", ""),
    ("OCCITAN", "oc_FR", ""),
    ("POLSKI", "pl_PL", ""),
    ("PORTUGUÊS BRASILEIRO", "pt_BR", ""),
    ("PORTUGUÊS", "pt_PT", ""),
    ("ROMÂNĂ", "ro_RO", ""),
    ("РУССКИЙ", "ru_RU", ""),
    ("SLOVENČINA", "sk_SK", ""),
    ("SVENSKA", "sv_SE", ""),
    ("TÜRKÇE", "tr_TR", ""),
    ("УКРАЇНСЬКА", "uk_UA", ""),
    ("TIẾNG VIỆT", "vi_VN", ""),
    ("简体中文", "zh_CN", ""),
    ("正體中文", "zh_TW", ""),
];

/// OTHER SETTINGS rows Batocera adds after ES's (its FRONTEND DEVELOPER
/// OPTIONS): video options, tools (startup game, gamelist tools), user
/// interface and optimizations, with the rows of
/// [`menu_stubs`](super::menu_stubs).
fn add_batocera_other_settings(s: &mut GuiSettings, flags: &MenuFlagsRef) {
    s.add_group(tr("VIDEO OPTIONS"));

    // VSync: applied by the renderer at startup; ES never saves `VSync`
    // (its `--vsync` option), so the value is kept under `SavedVSync`,
    // which the next start applies unless `--vsync` is given
    let f = flags.clone();
    s.add_switch(
        tr("VSYNC"),
        "",
        "VSync",
        true,
        Some(Rc::new(move || {
            settings::set_bool(settings::SAVED_VSYNC, settings::get_bool("VSync"));
            f.reboot.set(true);
        })),
    );

    // Antialiasing: GPU renderers only
    if has_gpu_renderer() {
        let anti_aliasing = OptionListComponent::<i32>::new(tr("ANTI-ALIASING (MSAA)"), false);
        {
            let current = settings::get_int("AntiAliasing");
            let mut list = anti_aliasing.borrow_mut();
            let found = matches!(current, 0 | 2 | 4);
            list.add(tr("DISABLED"), 0, current == 0 || !found);
            list.add("2X", 2, current == 2);
            list.add("4X", 4, current == 4);
        }
        s.add_with_label(tr("ANTI-ALIASING (MSAA)"), anti_aliasing.clone());
        let f = flags.clone();
        s.add_save_func(move || {
            let selected = anti_aliasing.borrow().get_selected();
            if settings::get_int("AntiAliasing") != selected {
                settings::set_int("AntiAliasing", selected);
                f.reboot.set(true);
            }
        });
    }

    menu_stubs::video_options_rows(s, flags);

    s.add_group(tr("TOOLS"));

    // in SYSTEM SETTINGS where that menu exists
    if !has_system_settings() {
        gui_romm_settings::add_enable_switch(s, reopen_main_menu);
    }

    // game at startup
    let boot_game = system_conf::get(file_data::STARTUP_GAME_PATH_KEY);
    if !boot_game.is_empty() {
        let label = format!(
            "{} [{}]",
            file_system_util::get_stem(&boot_game),
            file_system_util::get_stem(&file_system_util::get_parent(&boot_game))
        );
        let id = s.id();
        s.add_with_description(
            tr("STOP LAUNCHING THIS GAME AT STARTUP"),
            &label,
            None,
            Some(Rc::new(move || {
                file_data::clear_startup_game();
                settings::save_file();
                gui_settings::delete_gui(id);
            })),
            false,
            false,
        );
        add_startup_game_prompt_row(s);
    }

    menu_stubs::web_api_rows(s, flags);

    // log level
    s.add_option_list(
        tr("LOG LEVEL"),
        "",
        &[
            ("default", ""),
            ("disabled", "disabled"),
            ("warning", "warning"),
            ("error", "error"),
            ("debug", "debug"),
        ],
        "LogLevel",
        true,
        Some(Rc::new(apply_log_level)),
    );

    s.add_entry(
        tr("UPDATE GAMELISTS"),
        false,
        Some(Rc::new(|| update_game_lists(true))),
        false,
        false,
    );
    s.add_with_description(
        tr("CLEAN GAMELISTS & REMOVE UNUSED MEDIA"),
        tr("Remove unused entries, and clean references to missing medias."),
        None,
        Some(Rc::new(|| confirm(tr("ARE YOU SURE?"), clean_gamelists))),
        false,
        false,
    );
    s.add_with_description(
        tr("RESET GAMELISTS USAGE DATA"),
        tr("Reset values of GameTime, PlayCount and LastPlayed metadata."),
        None,
        Some(Rc::new(|| {
            confirm(tr("ARE YOU SURE?"), reset_gamelists_usage_data);
        })),
        false,
        false,
    );
    s.add_with_description(
        tr("RESET FILE EXTENSIONS"),
        tr("Reset customized file extensions filters to default."),
        None,
        Some(Rc::new(reset_file_extensions)),
        false,
        false,
    );
    s.add_entry(
        tr("REDETECT ALL GAMES' LANG/REGION"),
        false,
        Some(Rc::new(redetect_all_languages_and_regions)),
        false,
        false,
    );
    if let Some(func) = menu_stubs::find_achievement_games() {
        s.add_entry(
            tr("FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS"),
            false,
            action(func),
            false,
            false,
        );
    }
    s.add_entry(
        tr("CLEAR CACHES"),
        true,
        Some(Rc::new(clear_caches)),
        false,
        false,
    );
    menu_stubs::scripting_rows(s, flags);

    s.add_group(tr("USER INTERFACE"));

    // MiSTer releases the framebuffer to the core instead
    if !crate::app::mister::framebuffer::is_mister() {
        s.add_switch(
            tr("HIDE MISTERSTATION WHEN RUNNING A GAME"),
            "",
            "HideWindow",
            true,
            None,
        );
    }
    menu_stubs::input_options_rows(s, flags);
    menu_stubs::screensaver_video_rows(s, flags);
    menu_stubs::save_states_rows(s, flags);
    menu_stubs::accessibility_rows(s, flags);

    s.add_group(tr("OPTIMIZATIONS"));

    s.add_switch(
        tr("PRELOAD METADATA MEDIA ON BOOT"),
        tr("Reduces lag when scrolling through a fully scraped gamelist, increases boot time"),
        "PreloadMedias",
        true,
        None,
    );

    // directory depth to index
    let cur_depth = settings::get_int("IndexDirectoryDepth");
    let dir_depth = OptionListComponent::<i32>::new(tr("DIRECTORY DEPTH TO INDEX"), false);
    {
        let mut list = dir_depth.borrow_mut();
        list.add(tr("UNLIMITED"), 0, cur_depth <= 0);
        for i in 1..=10 {
            list.add(&i.to_string(), i, cur_depth == i);
        }
        if cur_depth > 10 {
            list.add(&cur_depth.to_string(), cur_depth, true);
        }
    }
    s.add_with_description(
        tr("DIRECTORY DEPTH TO INDEX"),
        tr("Maximum depth scanned inside each ROM folder, to ignore subfolders with many files."),
        Some(dir_depth.clone()),
        None,
        false,
        false,
    );
    let f = flags.clone();
    s.add_save_func(move || {
        let selected = dir_depth.borrow().get_selected();
        if settings::get_int("IndexDirectoryDepth") != selected {
            settings::set_int("IndexDirectoryDepth", selected);
            f.reload_games.set(true);
        }
    });

    add_loading_rows(s);
}

/// USER INTERFACE MODE's confirmation (ES's UI SETTINGS and Batocera's
/// SYSTEM SETTINGS): `msg` (the warning), then the pass key and the
/// question; YES sets and saves `UIMode` (logged as "Setting
/// `log_name` to ...").
fn confirm_restricted_ui_mode(mut msg: String, selected_mode: String, log_name: &'static str) {
    msg += &format!(
        "\"{}\"\n\n",
        ui_mode_controller::get_formatted_pass_key_str()
    );
    msg += tr("Do you want to proceed?");
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(&msg, move || {
        debug!("Setting {log_name} to {selected_mode}");
        settings::set_string("UIMode", &selected_mode);
        settings::save_file();
    })));
}

/// ENABLE FILTERS (`!ForceDisableFilters`) of ES's UI SETTINGS and
/// Batocera's FRONTEND DEVELOPER OPTIONS: a change reloads the views and
/// goes back to the start (`ReloadAndGoToStart`), so that the lists drop
/// or take the UI mode's filters.
fn add_enable_filters_row(s: &mut GuiSettings, label: &str, description: &str) {
    let enable_filter = gui_component::make(SwitchComponent::new(false));
    enable_filter
        .borrow_mut()
        .set_state(!settings::get_bool("ForceDisableFilters"));
    s.add_labelled(label, description, enable_filter.clone());
    s.add_save_func(move || {
        let filter_is_enabled = !settings::get_bool("ForceDisableFilters");
        let state = enable_filter.borrow().get_state();
        settings::set_bool("ForceDisableFilters", !state);
        if state != filter_is_enabled {
            reload_and_go_to_start();
        }
    });
}

/// `ViewController::get()->ReloadAndGoToStart()`.
#[cfg(not(test))]
fn reload_and_go_to_start() {
    view_controller::get().reload_and_go_to_start();
}

/// Tests: counts the reloads ([`tests::take_view_reloads`]).
#[cfg(test)]
fn reload_and_go_to_start() {
    tests::VIEW_RELOADS.with(|r| r.set(r.get() + 1));
}

/// The loading rows of OTHER SETTINGS and of Batocera's FRONTEND
/// DEVELOPER OPTIONS: THREADED LOADING, ASYNC IMAGE LOADING, OPTIMIZE
/// IMAGES VRAM USE (software renderer only), OPTIMIZE VIDEO VRAM USAGE
/// and USE FILESYSTEM CACHE.
fn add_loading_rows(s: &mut GuiSettings) {
    s.add_switch(tr("THREADED LOADING"), "", "ThreadedLoading", true, None);
    // AsyncImages: the switch shows whether images load when first drawn,
    // whose default follows the theme and the installation (see
    // `texture_resource::async_images`); stored only when changed
    let async_images = gui_component::make(SwitchComponent::new(false));
    async_images
        .borrow_mut()
        .set_state(texture_resource::async_images());
    s.add_with_label(tr("ASYNC IMAGE LOADING"), async_images.clone());
    s.add_save_func(move || {
        texture_resource::set_async_images(async_images.borrow().get_state());
    });
    // Deliberate difference: only the software renderer reduces images
    // (the GPU renderers sample them whole, see `texture_resource::
    // optimize_vram`): the switch is hidden where it would do nothing.
    if !has_gpu_renderer() {
        s.add_switch(
            tr("OPTIMIZE IMAGES VRAM USE"),
            "",
            "OptimizeVRAM",
            true,
            None,
        );
    }
    s.add_switch(
        tr("OPTIMIZE VIDEO VRAM USAGE"),
        "",
        "OptimizeVideo",
        true,
        None,
    );
    s.add_switch(
        tr("USE FILESYSTEM CACHE"),
        "",
        "UseFileCache",
        true,
        Some(Rc::new(|| {
            // FileSystemCache::reset
            file_system_util::reset_exists_cache();
            file_system_util::reset_directory_cache();
        })),
    );
}

/// Whether this build renders with a GPU (OpenGL or Vulkan), where
/// multisampling applies.
fn has_gpu_renderer() -> bool {
    cfg!(any(
        feature = "gl",
        feature = "gl14",
        feature = "gles1",
        feature = "vulkan"
    )) && settings::get_string("Renderer") != "software"
}

/// Batocera's `Log::init` level: `--debug` wins, then `LogLevel`
/// (`disabled` turns logging off); "default" is ES's level.
pub fn apply_log_level() {
    if settings::get_bool("Debug") {
        es_log::set_reporting_level(LogLevel::Debug);
        return;
    }
    match settings::get_string("LogLevel").as_str() {
        "debug" => es_log::set_reporting_level(LogLevel::Debug),
        "warning" => es_log::set_reporting_level(LogLevel::Warning),
        "error" => es_log::set_reporting_level(LogLevel::Error),
        "disabled" => {
            es_log::set_reporting_level(LogLevel::Error);
            log::set_max_level(log::LevelFilter::Off);
        }
        _ => es_log::set_reporting_level(LogLevel::Info),
    }
}

/// A YES / NO box running `func` on YES.
fn confirm(question: &str, func: fn()) {
    window::push_gui(gui_component::make(GuiMsgBox::yes_no(question, func)));
}

/// `GuiMenu::updateGameLists(window, confirm)`: refused while the
/// background scraper or hasher runs (each offers to stop), then (after
/// "REALLY UPDATE GAMELISTS?") the `update-gamelists` event and every
/// game reloaded from disk, the gamelists checked against the files;
/// without the question (the web API's `/reloadgames`), every game
/// reloaded, the settings' gamelist modes kept. Both run Batocera's
/// pre-gamelists hook (`view_controller::reload_all_games_with_triggers`).
/// Also for the collection menus (Batocera's UPDATE GAMELISTS there).
pub fn update_game_lists(confirm_first: bool) {
    if menu_stubs::scraper_is_running() {
        window::push_gui(gui_component::make(GuiMsgBox::yes_no(
            tr("SCRAPER IS RUNNING. DO YOU WANT TO STOP IT?"),
            menu_stubs::stop_scraper,
        )));
        return;
    }

    if hasher::is_running() {
        window::push_gui(gui_component::make(GuiMsgBox::yes_no(
            tr("GAME HASHING IS RUNNING. DO YOU WANT TO STOP IT?"),
            hasher::stop,
        )));
        return;
    }

    // Batocera: `reloadAllGames(window, true, true)` without the question
    // (the web API's `/reloadgames`), `(window, true, true, true)` after
    if !confirm_first {
        ext::reload_all_games_with_triggers(false);
        return;
    }

    confirm(tr("REALLY UPDATE GAMELISTS?"), || {
        scripting::fire_event("update-gamelists", &[]);
        ext::reload_all_games_with_triggers(true);
    });
}

/// UPDATE GAMELISTS asked for by a `SIGHUP`: without the question, and
/// left out (logged) while the scraper or the hashing runs, since nobody
/// may be there to answer.
pub fn update_game_lists_on_signal() {
    if menu_stubs::scraper_is_running() || hasher::is_running() {
        log::warn!("SIGHUP: the scraper or the game hashing runs, game lists not reloaded");
        return;
    }
    log::info!("SIGHUP: reloading the game lists");
    scripting::fire_event("update-gamelists", &[]);
    ext::reload_all_games_with_triggers(true);
}

/// The game systems the gamelist tools work on (collections and non-game
/// systems have no gamelist of their own).
fn game_systems() -> Vec<system_data::SystemDataRef> {
    system_data::system_vector()
        .into_iter()
        .filter(|s| s.is_game_system() && !s.is_collection())
        .collect()
}

/// CLEAN GAMELISTS & REMOVE UNUSED MEDIA (after "ARE YOU SURE?"): each
/// system cleaned under a "Cleaning: <system>" progress screen.
fn clean_gamelists() {
    let systems = game_systems();
    let count = systems.len();
    for (idx, system) in systems.iter().enumerate() {
        ext::progress(
            &format!("Cleaning: {}", system.get_full_name()),
            idx as f32 / count as f32,
        );
        let result = gamelist::cleanup_gamelist(system);
        debug!("Cleaned gamelist of {}: {result:?}", system.get_name());
    }
    ext::close_progress();
}

/// RESET GAMELISTS USAGE DATA (after "ARE YOU SURE?"): each system under
/// a progress screen, then the games reloaded.
fn reset_gamelists_usage_data() {
    let systems = game_systems();
    let count = systems.len();
    for (idx, system) in systems.iter().enumerate() {
        ext::progress(
            &format!("Cleaning: {}", system.get_full_name()),
            idx as f32 / count as f32,
        );
        gamelist::reset_gamelist_usage_data(system);
    }
    ext::close_progress();
    ext::reload_all_games(false);
}

/// RESET FILE EXTENSIONS: forgets every system's hidden extensions
/// (`<system>.HiddenExt`), then reloads the games.
fn reset_file_extensions() {
    for system in system_data::system_vector() {
        settings::set_string_unless_default(&format!("{}.HiddenExt", system.get_name()), "", "");
    }
    settings::save_file();
    ext::reload_all_games(false);
}

/// REDETECT ALL GAMES' LANG/REGION: a "PLEASE WAIT" popup while every
/// game's language and region are detected again from its file name and
/// saved. The games live on the UI thread: the popup's background call
/// hands the systems one by one to the UI thread, which redetects one
/// system per frame while the popup animates.
fn redetect_all_languages_and_regions() {
    let count = system_data::system_vector().len();
    let ui = window::ui_thread();
    let loading = GuiLoading::<usize>::new(
        tr("PLEASE WAIT"),
        move |_handler: &dyn GuiLoadingHandler| {
            let mut changed = 0;
            for i in 0..count {
                let (tx, rx) = mpsc::channel();
                ui.post(move || {
                    let n = system_data::system_vector().get(i).map_or(0, |system| {
                        gamelist::redetect_languages_and_regions(system, |game| {
                            game.detect_language_and_region(true);
                        })
                    });
                    let _ = tx.send(n);
                });
                match rx.recv() {
                    Ok(n) => changed += n,
                    // the UI thread is gone
                    Err(_) => break,
                }
            }
            changed
        },
        Some(Box::new(|changed: usize| {
            debug!("Language and region redetected for {changed} games");
        })),
    );
    window::push_gui(gui_component::make(loading));
}

/// CLEAR CACHES: empties the `tmp` and `pdftmp` folders of the
/// configuration folder (Batocera's temporary and PDF folders), then
/// reloads the games.
fn clear_caches() {
    let root = crate::core::paths::get().user_emulation_station.clone();
    delete_directory_files(&format!("{root}/tmp"));
    delete_directory_files(&format!("{root}/pdftmp"));
    ext::reload_all_games(false);
}

/// `deleteDirectoryFiles(path)`: removes what `path` holds, keeping the
/// folder. Symbolic links are removed, not followed.
fn delete_directory_files(path: &str) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let is_dir = std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir());
        let result = if is_dir {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        if let Err(e) = result {
            warn!("Cannot remove {}: {e}", p.display());
        }
    }
}

/// ASK BEFORE THE STARTUP GAME (Degauss, off by default: see
/// `gui_startup_game`), shown under the startup game when there is one.
pub(crate) fn add_startup_game_prompt_row(s: &mut GuiSettings) {
    s.add_switch(
        tr("ASK BEFORE THE STARTUP GAME"),
        tr("Shows the interface first, with three seconds to cancel the game."),
        crate::app::guis::gui_startup_game::SETTING,
        true,
        None,
    );
}

/// LAUNCH THIS GAME AT STARTUP (Batocera's game configuration menu):
/// a switch for `game`, saved (settings file included) when the menu
/// closes. For the game option menus.
pub fn add_startup_game_switch(s: &mut GuiSettings, game: &FileDataRef) {
    let switch = gui_component::make(SwitchComponent::new(false));
    switch.borrow_mut().set_state(game.is_startup_game());
    s.add_with_label(tr("LAUNCH THIS GAME AT STARTUP"), switch.clone());
    let game = game.clone();
    s.add_save_func(move || {
        let state = switch.borrow().get_state();
        if state != game.is_startup_game() {
            game.set_startup_game(state);
            settings::save_file();
        }
    });
}

/// FAST SHUTDOWN SYSTEM: shuts down without saving the gamelists.
fn add_fast_shutdown(s: &mut GuiSettings, confirm_quit: bool) {
    let func: Rc<dyn Fn()> = if confirm_quit {
        Rc::new(|| {
            confirm(
                tr("REALLY SHUTDOWN WITHOUT SAVING METADATA?"),
                fast_shutdown_sys_fx,
            );
        })
    } else {
        Rc::new(fast_shutdown_sys_fx)
    };
    s.add_with_description(
        tr("FAST SHUTDOWN SYSTEM"),
        tr("Shutdown without saving metadata."),
        None,
        Some(func),
        false,
        false,
    );
}

/// Batocera's `QuitMode::FAST_SHUTDOWN`: the exit skips the gamelists
/// (`IgnoreGamelist`, never saved, read by the exit's gamelist saves),
/// then shuts down like SHUTDOWN SYSTEM.
fn fast_shutdown_sys_fx() {
    settings::set_bool("IgnoreGamelist", true);
    shutdown_sys_fx();
}

/// `GuiMenu::openQuitMenu_static(window, quickAccessMenu = true)`:
/// the QUICK ACCESS menu SELECT opens on the system view (and SELECT
/// closes): the quick entries (music, screensaver, manual), then the quit
/// entries, centered on the screen.
pub fn open_quick_access_menu() {
    let mut s = GuiSettings::new(tr("QUICK ACCESS"));
    s.set_close_button("select");
    let id = s.id();

    s.add_group(tr("QUICK ACCESS"));
    menu_stubs::quick_access_music_rows(&mut s, Rc::new(move || gui_settings::delete_gui(id)));
    s.add_entry(
        tr("LAUNCH SCREENSAVER"),
        false,
        Some(Rc::new(move || {
            gui_settings::delete_gui(id);
            window::defer(|| window::start_screen_saver(None));
        })),
        true,
        false,
    );
    if let Some(func) = menu_stubs::user_manual() {
        s.add_entry(
            tr("VIEW USER MANUAL"),
            false,
            Some(Rc::new(move || {
                func();
                gui_settings::delete_gui(id);
            })),
            false,
            false,
        );
    }

    // Batocera installation: plane mode (`batocera-planemode`)
    if crate::core::installation::is_batocera() {
        batocera::add_plane_mode_row(&mut s, Rc::new(move || gui_settings::delete_gui(id)));
    }

    s.add_group(tr("QUIT"));
    add_quit_rows(&mut s);

    let menu = s.menu().clone();
    let size = menu.borrow().get_size();
    let center = Vec2::new(
        (renderer::get_screen_width() as f32 - size.x) / 2.0,
        (renderer::get_screen_height() as f32 - size.y) / 2.0,
    );
    if animate_menus() {
        // Batocera: `animateTo(center)`, a zoom and a fade
        menu.borrow_mut().animate_to(
            center,
            center,
            animate_flags::OPACITY | animate_flags::SCALE,
        );
    } else {
        menu.borrow_mut().set_position(center.x, center.y, 0.0);
    }
    window::push_gui(gui_component::make(s));
}

/// What the menus call on the view controller, the collection manager,
/// the mixer and the window. Unit tests run without a view controller or
/// mixer: they record the calls instead (`ext::take_log`).
#[cfg(not(test))]
pub(crate) mod ext {
    use std::rc::Rc;

    use crate::app::collection_system_manager;
    use crate::app::system_data::{self, SystemDataRef};
    use crate::app::views::view_controller::{self, ViewMode};
    use crate::app::volume_control;
    use crate::core::theme_data::ThemeData;
    use crate::core::window;

    /// `ViewController::get()->reloadAll(window)`.
    pub fn reload_all(theme_changed: bool) {
        view_controller::get().reload_all(theme_changed);
    }

    /// `ViewController::reloadAllGames(window, false, updateGameLists)`:
    /// the systems and games read again from disk (with
    /// `update_gamelists`, under a `gamelist::UpdateGamelists` guard).
    pub fn reload_all_games(update_gamelists: bool) {
        view_controller::reload_all_games(update_gamelists);
    }

    /// `ViewController::reloadAllGames(window, true, true,
    /// updateGameLists)`: the same, with the external triggers (Batocera's
    /// pre-gamelists hook).
    pub fn reload_all_games_with_triggers(update_gamelists: bool) {
        view_controller::reload_all_games_with_triggers(update_gamelists);
    }

    /// `CollectionSystemManager::get()->updateSystemsList()`.
    pub fn update_systems_list() {
        collection_system_manager::update_systems_list();
    }

    /// `ViewController::get()->reloadGameListView(system)` with its theme.
    pub fn reload_game_list_view(system: &SystemDataRef) {
        view_controller::get().reload_game_list_view_for(system, true);
    }

    /// `VolumeControl::getInstance()->setVolume(volume)`.
    pub fn set_volume(volume: i32) {
        volume_control::set_volume(volume);
    }

    /// `window::reboot_required`.
    pub fn reboot_required(exit_reboot: bool) {
        window::reboot_required(exit_reboot);
    }

    /// `renderSplashScreen(text, percent)`: a progress screen drawn now.
    pub fn progress(text: &str, percent: f32) {
        window::render_loading_screen(text, percent, 255);
    }

    /// `closeSplashScreen`.
    pub fn close_progress() {
        window::close_splash_screen();
    }

    /// `ViewController::get()->getState().getSystem()`: the system shown,
    /// else the first one.
    pub fn current_system() -> Option<SystemDataRef> {
        let state = view_controller::get().get_state();
        if matches!(state.viewing, ViewMode::GameList | ViewMode::SystemSelect) {
            Some(state.get_system())
        } else {
            system_data::system_vector().first().cloned()
        }
    }

    /// The current system's theme.
    pub fn current_theme() -> Option<Rc<ThemeData>> {
        current_system().map(|s| s.get_theme())
    }
}

#[cfg(test)]
pub(crate) mod ext {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::app::system_data::{self, SystemDataRef};
    use crate::core::theme_data::ThemeData;

    thread_local! {
        static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn log(line: String) {
        LOG.with(|l| l.borrow_mut().push(line));
    }

    /// The calls recorded since the last call.
    pub fn take_log() -> Vec<String> {
        LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }

    pub fn reload_all(theme_changed: bool) {
        log(format!("reload all {theme_changed}"));
    }

    pub fn reload_all_games(update_gamelists: bool) {
        log(format!("reload games {update_gamelists}"));
    }

    pub fn reload_all_games_with_triggers(update_gamelists: bool) {
        log(format!("reload games {update_gamelists} with triggers"));
    }

    pub fn update_systems_list() {
        log("update systems list".to_owned());
    }

    pub fn reload_game_list_view(system: &SystemDataRef) {
        log(format!("reload view {}", system.get_name()));
    }

    pub fn set_volume(volume: i32) {
        log(format!("volume {volume}"));
    }

    pub fn reboot_required(exit_reboot: bool) {
        log(format!("reboot required {exit_reboot}"));
    }

    pub fn progress(text: &str, percent: f32) {
        log(format!("progress {text} {percent}"));
    }

    pub fn close_progress() {
        log("close progress".to_owned());
    }

    pub fn current_system() -> Option<SystemDataRef> {
        system_data::system_vector().first().cloned()
    }

    pub fn current_theme() -> Option<Rc<ThemeData>> {
        current_system().map(|s| s.get_theme())
    }
}

impl GuiComponent for GuiMenu {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// Batocera's `onMouseClick`: a click outside the menu closes it
    /// (`delete this`).
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let over = self.menu.borrow().base().mouse_over;
        crate::core::mouse::menu_background_click(button, pressed, over, || {
            window::remove_gui(self.base.id());
        })
    }

    /// Batocera's `GuiMenu::hitTest`: always hit, as a full-screen
    /// GUI, so that a click outside the menu reaches it.
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        hits.push_self();
        crate::core::mouse::default_hit_test(self, x, y, parent_trans, hits);
        true
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let mut version = self.version.borrow_mut();
        version.set_size(size.x, 0.0);
        let h = version.get_size().y;
        version.set_position(0.0, size.y - h, 0.0);
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        if self.opening.is_some() {
            step_animate_to(self, |g| &mut g.opening);
            if self.opening.is_none() {
                self.menu.borrow_mut().set_parent_rest_transform(None);
            }
        }
        self.base.update_children(delta_time);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        if self.base.input_children(config, input) {
            return true;
        }

        if (config.is_mapped_to(crate::core::input_config::button_back(), input)
            || config.is_mapped_to("start", input))
            && input.value != 0
        {
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        false
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            ("up/down".to_owned(), "choose".to_owned()),
            (
                crate::core::input_config::button_ok().to_owned(),
                "select".to_owned(),
            ),
            ("start".to_owned(), "close".to_owned()),
        ]
    }
}

mod batocera;

pub(super) use batocera::add_bios_rows;
pub(crate) use batocera::fill_video_modes;
pub(crate) use batocera::legacy::add_legacy_feature_rows;

#[cfg(test)]
mod batocera_tests;
#[cfg(test)]
mod gamelist_options_tests;

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::super::gui_general_screensaver_options::GuiGeneralScreensaverOptions;
    use super::super::gui_settings::test_util::*;
    use super::*;
    use crate::app::system_data::{SystemData, SystemEnvironmentData};
    use crate::core::components::i_list::IListComponent;
    use crate::core::math::Vec3;

    thread_local! {
        /// What `quitES` was asked to do.
        pub(crate) static QUIT_REQUESTS: RefCell<Vec<QuitMode>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn take_quit_requests() -> Vec<QuitMode> {
        QUIT_REQUESTS.with(|q| std::mem::take(&mut *q.borrow_mut()))
    }

    thread_local! {
        /// How many times the views were reloaded (`ReloadAndGoToStart`).
        pub(crate) static VIEW_RELOADS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// The view reloads since the last call.
    pub(crate) fn take_view_reloads() -> u32 {
        VIEW_RELOADS.with(|r| r.replace(0))
    }

    #[test]
    fn enable_filters_reloads_the_views_only_when_changed() {
        let _env = Env::new();
        set_defaults();
        take_view_reloads();
        for description in ["", "A description."] {
            let mut s = GuiSettings::new("TEST");
            add_enable_filters_row(&mut s, "ENABLE FILTERS", description);
            assert_eq!(all_labels(s.menu()), ["ENABLE FILTERS"]);
            // unchanged: no reload
            s.save();
            assert_eq!(take_view_reloads(), 0);
            assert!(!settings::get_bool("ForceDisableFilters"));
            // turned off: ForceDisableFilters, one reload
            let switch = row_component(s.menu(), 0);
            switch
                .borrow_mut()
                .as_any_mut()
                .downcast_mut::<SwitchComponent>()
                .unwrap()
                .set_state(false);
            s.save();
            assert!(settings::get_bool("ForceDisableFilters"));
            assert_eq!(take_view_reloads(), 1);
            // (dropping the menu saves again: nothing changed since)
            drop(s);
            assert_eq!(take_view_reloads(), 0);
            settings::set_bool("ForceDisableFilters", false);
        }
    }

    #[test]
    fn loading_rows_hide_optimize_vram_under_a_gpu_renderer() {
        let _env = Env::new();
        set_defaults();
        let renderer = settings::get_string("Renderer");
        for name in ["software", "gl"] {
            settings::set_string("Renderer", name);
            let mut s = GuiSettings::new("TEST");
            add_loading_rows(&mut s);
            let mut expected = vec!["THREADED LOADING", "ASYNC IMAGE LOADING"];
            if !has_gpu_renderer() {
                expected.push("OPTIMIZE IMAGES VRAM USE");
            }
            expected.extend(["OPTIMIZE VIDEO VRAM USAGE", "USE FILESYSTEM CACHE"]);
            assert_eq!(all_labels(s.menu()), expected);
            // a GPU build under its GPU renderer hides the row
            assert_eq!(
                has_gpu_renderer(),
                name == "gl"
                    && cfg!(any(
                        feature = "gl",
                        feature = "gl14",
                        feature = "gles1",
                        feature = "vulkan"
                    ))
            );
        }
        settings::set_string("Renderer", &renderer);
    }

    /// Sets the settings the menus read to ES's defaults.
    pub(crate) fn set_defaults() {
        settings::set_string("UIMode", "Full");
        settings::set_bool("ForceKiosk", false);
        settings::set_bool("ForceKid", false);
        settings::set_bool("Debug", false);
        settings::set_bool("ShowExit", true);
        settings::set_bool("ConfirmQuit", true);
        settings::set_string("Scraper", "TheGamesDB");
        settings::set_bool("ScrapeRatings", true);
        settings::set_string("TransitionStyle", "fade");
        settings::set_string("GamelistViewStyle", "automatic");
        settings::set_bool("IgnoreLeadingArticles", false);
        settings::set_bool("ForceDisableFilters", false);
        settings::set_string("StartupSystem", "");
        settings::set_bool("QuickSystemSelect", true);
        settings::set_string("SaveGamelistsMode", "on exit");
        settings::set_bool("DrawFramerate", false);
        settings::set_string("PowerSaverMode", "disabled");
        settings::set_int("MaxVRAM", 100);
        settings::set_string("AudioCard", "default");
        settings::set_string("AudioDevice", "Master");
        // a theme set found on this machine would otherwise be "changed"
        if let Some(first) = ThemeData::get_theme_sets().keys().next() {
            settings::set_string("ThemeSet", first);
        } else {
            settings::set_string("ThemeSet", "");
        }
    }

    pub(crate) fn push_menu() {
        window::push_gui(gui_component::make(GuiMenu::new()));
        window::flush_deferred();
    }

    /// Takes the top GUI off the stack without dropping it (its save
    /// functions would set the system volume).
    pub(crate) fn take_without_saving() {
        let top = top();
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        std::mem::forget(top);
    }

    pub(crate) fn top_settings_labels() -> Vec<String> {
        with_top(|s: &GuiSettings| all_labels(s.menu()))
    }

    /// The labels of `menu`'s rows, description rows included.
    pub(crate) fn all_labels(menu: &Rc<RefCell<MenuComponent>>) -> Vec<String> {
        use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
        let m = menu.borrow();
        let list = m.list().borrow();
        (0..list.size() as usize)
            .map(|i| {
                let c = list.ilist().entries[i].data.elements[0].component.clone();
                let c = c.borrow();
                if let Some(t) = c.as_any().downcast_ref::<TextComponent>() {
                    t.text().to_owned()
                } else if let Some(e) = c.as_any().downcast_ref::<MultiLineMenuEntry>() {
                    e.get_text().to_owned()
                } else {
                    String::new()
                }
            })
            .collect()
    }

    /// The main menu entries in the full UI: ES's, and those of the hooks
    /// filled in.
    pub(crate) fn main_entries_full() -> Vec<&'static str> {
        let mut v = Vec::new();
        if menu_stubs::retro_achievements().is_some() {
            v.push("RETROACHIEVEMENTS");
        }
        v.extend(["SCRAPER", "SOUND SETTINGS", "UI SETTINGS"]);
        if menu_stubs::game_settings().is_some() {
            v.push("GAME SETTINGS");
        }
        v.push("GAME COLLECTION SETTINGS");
        if gui_emulator_settings::has_entries() {
            v.push("EMULATOR SETTINGS");
        }
        v.extend(["OTHER SETTINGS", "CONFIGURE INPUT"]);
        if menu_stubs::controllers_settings().is_some() {
            v.push("CONTROLLER SETTINGS");
        }
        if menu_stubs::updates_and_downloads().is_some() {
            v.push("UPDATES & DOWNLOADS");
        }
        if crate::app::romm::config::is_enabled() {
            v.push("ROMM");
        }
        if has_system_settings() {
            v.push("SYSTEM SETTINGS");
        }
        v.push("QUIT");
        v
    }

    /// The main menu entries in the Kid and Kiosk modes.
    pub(crate) fn main_entries_restricted() -> Vec<&'static str> {
        let mut v = Vec::new();
        if menu_stubs::retro_achievements().is_some() {
            v.push("RETROACHIEVEMENTS");
        }
        v.push("SOUND SETTINGS");
        if menu_stubs::system_information().is_some() {
            v.push("INFORMATION");
        }
        if can_unlock_ui_mode() {
            v.push("UNLOCK USER INTERFACE MODE");
        }
        v.push("QUIT");
        v
    }

    /// Checks that `actual` starts with ES's rows, followed by the rows
    /// Batocera adds in this order (the row hooks of later features may
    /// add rows between them).
    pub(crate) fn assert_rows(actual: &[String], es: &[&str], batocera: &[&str]) {
        assert!(
            actual.len() >= es.len() && actual[..es.len()] == *es,
            "{actual:?} does not start with {es:?}"
        );
        let mut rest = actual[es.len()..].iter();
        for row in batocera {
            assert!(
                rest.any(|r| r == row),
                "{row} missing or out of order in {actual:?}"
            );
        }
    }

    /// The rows Batocera adds to OTHER SETTINGS (no startup game).
    pub(crate) fn batocera_other_settings() -> Vec<&'static str> {
        let mut v = vec!["VSYNC"];
        if has_gpu_renderer() {
            v.push("ANTI-ALIASING (MSAA)");
        }
        v.extend([
            "LOG LEVEL",
            "UPDATE GAMELISTS",
            "CLEAN GAMELISTS & REMOVE UNUSED MEDIA",
            "RESET GAMELISTS USAGE DATA",
            "RESET FILE EXTENSIONS",
            "REDETECT ALL GAMES' LANG/REGION",
            "CLEAR CACHES",
        ]);
        if !crate::app::mister::framebuffer::is_mister() {
            v.push("HIDE MISTERSTATION WHEN RUNNING A GAME");
        }
        v.extend([
            "PRELOAD METADATA MEDIA ON BOOT",
            "DIRECTORY DEPTH TO INDEX",
            "THREADED LOADING",
            "ASYNC IMAGE LOADING",
        ]);
        if !has_gpu_renderer() {
            v.push("OPTIMIZE IMAGES VRAM USE");
        }
        v.extend(["OPTIMIZE VIDEO VRAM USAGE", "USE FILESYSTEM CACHE"]);
        v
    }

    /// The row of a main menu entry in the full UI.
    pub(crate) fn row_of(label: &str) -> usize {
        main_entries_full()
            .iter()
            .position(|l| *l == label)
            .unwrap()
    }

    #[test]
    fn full_mode_entries_layout_and_prompts() {
        let _env = Env::new();
        set_defaults();
        let mut menu = GuiMenu::new();
        assert_eq!(menu.menu().borrow().title().borrow().text(), "MAIN MENU");
        assert_eq!(labels(menu.menu()), main_entries_full());
        {
            let m = menu.menu().borrow();
            let list = m.list().borrow();
            for i in 0..list.size() as usize {
                let row = &list.ilist().entries[i].data;
                assert_eq!(row.elements.len(), 2);
                assert!(row.input_handler.is_some());
            }
        }
        assert!(menu.menu().borrow().buttons().is_empty());

        // size and position follow the menu
        let size = menu.menu().borrow().get_size();
        assert_eq!(menu.get_size(), size);
        assert_eq!(
            menu.get_position(),
            Vec3::new((1280.0 - size.x) / 2.0, 720.0 * 0.15, 0.0)
        );

        // version info at the bottom
        let version = menu.version().clone();
        assert_eq!(
            version.borrow().text(),
            format!(
                "MISTERSTATION V{}",
                string_util::to_upper(MISTERSTATION_VERSION_STRING)
            )
        );
        let vsize = version.borrow().get_size();
        assert_eq!(vsize.x, size.x);
        assert_eq!(
            version.borrow().get_position(),
            Vec3::new(0.0, size.y - vsize.y, 0.0)
        );

        assert_eq!(
            menu.get_help_prompts(),
            [
                ("up/down".to_owned(), "choose".to_owned()),
                ("a".to_owned(), "select".to_owned()),
                ("start".to_owned(), "close".to_owned()),
            ]
        );
    }

    #[test]
    fn debug_shows_the_build_date() {
        let _env = Env::new();
        set_defaults();
        settings::set_bool("Debug", true);
        let menu = GuiMenu::new();
        assert_eq!(
            menu.version().borrow().text(),
            format!(
                "MISTERSTATION V{}   ({})",
                string_util::to_upper(MISTERSTATION_VERSION_STRING),
                string_util::to_upper(PROGRAM_BUILT_STRING)
            )
        );
        settings::set_bool("Debug", false);
    }

    #[test]
    fn restricted_modes_only_have_sound_and_quit() {
        let _env = Env::new();
        set_defaults();
        settings::set_string("UIMode", "Kid");
        let menu = GuiMenu::new();
        // Batocera: UNLOCK USER INTERFACE MODE, INFORMATION when
        // it exists
        assert_eq!(labels(menu.menu()), main_entries_restricted());
        settings::set_string("UIMode", "Full");
    }

    #[test]
    fn forced_kiosk_is_restricted() {
        let _env = Env::new();
        set_defaults();
        settings::set_bool("ForceKiosk", true);
        let menu = GuiMenu::new();
        assert_eq!(labels(menu.menu()), main_entries_restricted());
        // upstream 2a275584: a forced mode cannot be unlocked
        assert!(
            !labels(menu.menu())
                .iter()
                .any(|l| l == "UNLOCK USER INTERFACE MODE")
        );
        settings::set_bool("ForceKiosk", false);
        settings::set_bool("ForceKid", true);
        let menu = GuiMenu::new();
        assert!(
            !labels(menu.menu())
                .iter()
                .any(|l| l == "UNLOCK USER INTERFACE MODE")
        );
        settings::set_bool("ForceKid", false);
    }

    #[test]
    fn b_and_start_close_the_menu() {
        let env = Env::new();
        set_defaults();
        push_menu();
        assert!(top_is::<GuiMenu>());
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        push_menu();
        env.press(KEY_START);
        assert_eq!(window::get_gui_stack_size(), 1);
    }

    #[test]
    fn scraper_settings() {
        let env = Env::new();
        set_defaults();
        push_menu();
        env.press(KEY_A);
        assert!(top_is::<GuiSettings>());
        with_top(|s: &GuiSettings| {
            assert_eq!(s.menu().borrow().title().borrow().text(), "SCRAPER");
            assert_eq!(
                options::<String>(s.menu(), 0),
                (
                    // Batocera's engines after ES's (HfsDB needs an account),
                    // then MiSTerStation's local databases
                    [
                        "ScreenScraper",
                        "TheGamesDB",
                        "IGDB",
                        "ArcadeDB",
                        "MiSTer Artwork",
                        "Libretro"
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                    vec!["TheGamesDB".to_owned()]
                )
            );
            assert!(switch_state(s.menu(), 1));
        });
        let rows = top_settings_labels();
        assert_rows(&rows, &["SCRAPE FROM", "SCRAPE RATINGS"], &["SCRAPE NOW"]);
        assert_eq!(rows.last().unwrap(), "SCRAPE NOW");

        // TheGamesDB -> ScreenScraper, ratings off, back
        env.press(KEY_LEFT);
        env.press(KEY_DOWN);
        env.press(KEY_A);
        env.press(KEY_B);
        assert!(top_is::<GuiMenu>());
        assert_eq!(settings::get_string("Scraper"), "ScreenScraper");
        assert!(!settings::get_bool("ScrapeRatings"));
        let file = env.settings_file();
        assert!(file.contains("<string name=\"Scraper\" value=\"ScreenScraper\" />"));
        assert!(file.contains("<bool name=\"ScrapeRatings\" value=\"false\" />"));
        set_defaults();
    }

    #[test]
    fn sound_settings_rows() {
        let _env = Env::new();
        set_defaults();
        settings::set_string("AudioCard", "mycard");
        open_sound_settings();
        let mut expected = vec!["SYSTEM VOLUME"];
        if cfg!(target_os = "linux") {
            expected.extend(["AUDIO CARD", "AUDIO DEVICE"]);
        }
        expected.extend(["ENABLE NAVIGATION SOUNDS", "ENABLE VIDEO AUDIO"]);
        if cfg!(feature = "omxplayer") {
            expected.push("OMX PLAYER AUDIO DEVICE");
        }
        assert_rows(&top_settings_labels(), &expected, &[]);
        if cfg!(target_os = "linux") {
            with_top(|s: &GuiSettings| {
                // the current card is appended when it is not a known one
                assert_eq!(
                    options::<String>(s.menu(), 1),
                    (
                        [
                            "default",
                            "sysdefault",
                            "dmix",
                            "hw",
                            "plughw",
                            "null",
                            "mycard"
                        ]
                        .map(str::to_owned)
                        .to_vec(),
                        vec!["mycard".to_owned()]
                    )
                );
                assert_eq!(
                    options::<String>(s.menu(), 2),
                    (
                        [
                            "PCM",
                            "HDMI",
                            "Headphone",
                            "Speaker",
                            "Master",
                            "Digital",
                            "Analogue"
                        ]
                        .map(str::to_owned)
                        .to_vec(),
                        vec!["Master".to_owned()]
                    )
                );
            });
        }
        take_without_saving();

        // restricted UI: the volume only
        settings::set_bool("ForceKiosk", true);
        open_sound_settings();
        assert_rows(&top_settings_labels(), &["SYSTEM VOLUME"], &[]);
        take_without_saving();
        set_defaults();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn closing_sound_settings_reopens_the_mixer_only_when_changed() {
        use crate::app::mister::framebuffer;
        use crate::app::volume_control;

        let env = Env::new();
        set_defaults();
        // a MiSTer: (re)opening the control reads Main's volume, 100 %
        // without its file
        framebuffer::set_test_is_mister(Some(true));
        volume_control::get_instance();
        volume_control::deinit();
        assert_eq!(volume_control::get_volume(), 0);

        // nothing changed: not re-opened
        open_sound_settings();
        clear_stack();
        assert_eq!(volume_control::get_volume(), 0);

        // AUDIO DEVICE changed: re-opened
        open_sound_settings();
        go_to_row(&env, 2);
        env.press(KEY_RIGHT);
        clear_stack();
        assert_ne!(settings::get_string("AudioDevice"), "Master");
        assert_eq!(volume_control::get_volume(), 100);

        // AUDIO CARD changed: re-opened once
        volume_control::deinit();
        open_sound_settings();
        go_to_row(&env, 1);
        env.press(KEY_RIGHT);
        clear_stack();
        assert_ne!(settings::get_string("AudioCard"), "default");
        assert_eq!(volume_control::get_volume(), 100);

        framebuffer::set_test_is_mister(None);
        set_defaults();
        volume_control::deinit();
        volume_control::init();
    }

    #[test]
    fn ui_settings_rows() {
        let env = Env::new();
        set_defaults();
        let env_data = Rc::new(SystemEnvironmentData::default());
        let snes = SystemData::new("snes", "Super Nintendo", env_data.clone(), "snes", true);
        let retropie = SystemData::new("retropie", "RetroPie", env_data, "retropie", true);
        system_data::with_system_vector(|v| {
            v.push(retropie);
            v.push(snes);
        });
        settings::set_string("StartupSystem", "snes");

        push_menu();
        go_to_row(&env, row_of("UI SETTINGS"));
        env.press(KEY_A);
        let mut expected = vec![
            "UI MODE",
            "SCREENSAVER SETTINGS",
            "QUICK SYSTEM SELECT",
            "CAROUSEL TRANSITIONS",
            "TRANSITION STYLE",
        ];
        if !ThemeData::get_theme_sets().is_empty() {
            expected.push("THEME SET");
        }
        let after_theme = expected.len();
        expected.extend([
            "GAMELIST VIEW STYLE",
            "IGNORE ARTICLES (NAME SORT ONLY)",
            "USE FULL SCREEN PAGING FOR LB/RB",
            "START ON SYSTEM",
            // Batocera's switch, after the row it completes
            "START ON GAMELIST",
            "ON-SCREEN HELP",
            "ENABLE FILTERS",
            "DISABLE START MENU",
        ]);
        assert_rows(
            &top_settings_labels(),
            &expected,
            &[
                "LANGUAGE (REGION)",
                "GAME LAUNCH TRANSITION",
                "GAME MEDIAS DURING FAST SCROLLING",
                "TEXT SCROLL SPEED",
                "ARTWORK ASPECT RATIO",
                "HOLD SHORTCUTS",
                "QUICK JUMP LETTER",
                "ACCESS GAME OPTIONS WITH NORTH BUTTON",
                "PRELOAD UI ELEMENTS ON BOOT",
                // Batocera's global game list rows
                "SHOW FAVORITES ON TOP",
                "SHOW FOLDERS",
                "SHOW FOLDERS FIRST",
                "SHOW '..' PARENT FOLDER",
                "SHOW FILENAMES INSTEAD",
                "SHOW TAGS ICONS",
                "SHOW REGION FLAG",
                "SHOW SAVESTATE ICON",
                "SHOW MANUAL ICON",
                "SHOW RETROACHIEVEMENTS ICON",
                "SHOW GUN ICON",
                "SHOW WHEEL ICON",
                "SHOW TRACKBALL ICON",
                "SHOW SPINNER ICON",
            ],
        );
        with_top(|s: &GuiSettings| {
            let m = s.menu();
            assert_eq!(m.borrow().title().borrow().text(), "UI SETTINGS");
            assert_eq!(
                options::<String>(m, 0),
                (
                    vec!["Full".to_owned(), "Kiosk".to_owned(), "Kid".to_owned()],
                    vec!["Full".to_owned()]
                )
            );
            assert_eq!(
                options::<String>(m, 4),
                (
                    ["fade", "slide", "instant", "fade & slide", "auto"]
                        .map(str::to_owned)
                        .to_vec(),
                    vec!["fade".to_owned()]
                )
            );
            assert_eq!(
                options::<String>(m, after_theme),
                (
                    ["automatic", "basic", "detailed", "video", "grid"]
                        .map(str::to_owned)
                        .to_vec(),
                    vec!["automatic".to_owned()]
                )
            );
            // "retropie" is not offered; Batocera's last system is
            assert_eq!(
                options::<String>(m, after_theme + 3),
                (
                    ["NONE", "RESTORE LAST SELECTED", "snes"]
                        .map(str::to_owned)
                        .to_vec(),
                    vec!["snes".to_owned()]
                )
            );
            // ENABLE FILTERS shows !ForceDisableFilters
            assert!(switch_state(m, after_theme + 6));
        });

        // the screensaver row opens the general screensaver options
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert!(top_is::<GuiGeneralScreensaverOptions>());
        with_top(|g: &GuiGeneralScreensaverOptions| {
            assert_eq!(
                g.menu().borrow().title().borrow().text(),
                "SCREENSAVER SETTINGS"
            );
        });
        env.press(KEY_B);
        assert!(top_is::<GuiSettings>());

        // quick system select off, START ON SYSTEM -> NONE
        env.press(KEY_DOWN);
        env.press(KEY_A);
        go_to_row(&env, after_theme + 1);
        env.press(KEY_LEFT);
        env.press(KEY_LEFT);
        env.press(KEY_B);
        assert!(top_is::<GuiMenu>());
        assert!(!settings::get_bool("QuickSystemSelect"));
        assert_eq!(settings::get_string("StartupSystem"), "");
        let file = env.settings_file();
        assert!(file.contains("<bool name=\"QuickSystemSelect\" value=\"false\" />"));
        assert!(file.contains("<string name=\"StartupSystem\" value=\"\" />"));

        system_data::with_system_vector(Vec::clear);
        set_defaults();
    }

    /// Degauss's HOLD SHORTCUTS (UI SETTINGS): a list per face button,
    /// NONE then every shortcut, saved to the button's setting.
    #[test]
    fn hold_shortcuts_rows() {
        use crate::app::views::hold_shortcuts::Shortcut;
        let env = Env::new();
        set_defaults();
        open_hold_shortcuts();
        with_top(|s: &GuiSettings| {
            let m = s.menu();
            assert_eq!(m.borrow().title().borrow().text(), "HOLD SHORTCUTS");
            assert_eq!(labels(m), ["HOLD A", "HOLD B", "HOLD X", "HOLD Y"]);
            for row in 0..4 {
                let (names, selected) = options::<String>(m, row);
                assert_eq!(names.len(), 1 + Shortcut::ALL.len());
                assert_eq!(names[0], "NONE");
                assert_eq!(names[1], "CHANGE GAMELIST VIEW STYLE");
                assert_eq!(names[10], "START SCREENSAVER");
                assert_eq!(selected, [String::new()]);
            }
        });
        // HOLD X: NONE -> CHANGE GAMELIST VIEW STYLE -> RANDOM GAME
        go_to_row(&env, 2);
        env.press(KEY_RIGHT);
        env.press(KEY_RIGHT);
        clear_stack();
        assert_eq!(settings::get_string("HoldShortcutX"), "random");
        assert_eq!(settings::get_string("HoldShortcutA"), "");
        settings::set_string("HoldShortcutX", "");
    }

    /// Degauss's ARTWORK ASPECT RATIO (UI SETTINGS): FRAMEBUFFER, 4:3 or
    /// 16:9; a change rebuilds the views.
    #[test]
    fn artwork_aspect_ratio_row_reloads_the_views() {
        use crate::core::components::image_component::ARTWORK_ASPECT_RATIO;
        let env = Env::new();
        set_defaults();
        let flags = MenuFlagsRef::default();
        let mut s = GuiSettings::new("TEST");
        add_artwork_aspect_row(&mut s, &flags);
        assert_eq!(
            options::<String>(s.menu(), 0),
            (
                ["FRAMEBUFFER", "4:3", "16:9"].map(str::to_owned).to_vec(),
                vec![String::new()]
            )
        );
        // unchanged: no reload
        s.save();
        assert!(!flags.reload_all.get());
        window::push_gui(gui_component::make(s));
        env.press(KEY_RIGHT);
        clear_stack();
        assert_eq!(settings::get_string(ARTWORK_ASPECT_RATIO), "4:3");
        assert!(flags.reload_all.get());
        settings::set_string(ARTWORK_ASPECT_RATIO, "");
    }

    #[test]
    fn ignoring_articles_sorts_again_with_the_current_sort() {
        let _env = Env::new();
        let env_data = Rc::new(SystemEnvironmentData::default());
        let snes = SystemData::new("snes", "Super Nintendo", env_data, "snes", true);
        let root = snes.get_root_folder().clone();
        root.sort(&get_sort_type_from_string("rating, descending"));
        sort_again(&root);
        // ES bug fixed: ES sorts "name, ascending" (the root's name is not a
        // sort description)
        assert_eq!(root.get_sort_description(), "rating, descending");
    }

    #[test]
    fn a_vanished_scraper_selects_the_first_one() {
        let env = Env::new();
        set_defaults();
        settings::set_string("Scraper", "TheArchive");
        push_menu();
        env.press(KEY_A);
        with_top(|s: &GuiSettings| {
            // ES bug fixed: ES selects nothing, and aborts when saving
            assert_eq!(
                options::<String>(s.menu(), 0).1,
                vec!["ScreenScraper".to_owned()]
            );
        });
        env.press(KEY_B);
        assert_eq!(settings::get_string("Scraper"), "ScreenScraper");
        set_defaults();
    }

    #[test]
    fn restricted_ui_mode_asks_for_confirmation() {
        let env = Env::new();
        set_defaults();
        push_menu();
        go_to_row(&env, row_of("UI SETTINGS"));
        env.press(KEY_A);
        // UI MODE: Full -> Kiosk -> Kid
        env.press(KEY_RIGHT);
        env.press(KEY_RIGHT);
        env.press(KEY_B);
        assert!(top_is::<GuiMsgBox>());
        with_top(|m: &GuiMsgBox| {
            assert_eq!(
                m.msg().borrow().text(),
                "You are changing the UI to a restricted mode:\nKid\nThis will hide most menu-options to prevent changes to the system.\nTo unlock and return to the full UI, enter this code: \n\"A, A, A, B, A\"\n\nDo you want to proceed?"
            );
            let buttons: Vec<String> = m
                .buttons()
                .iter()
                .map(|b| b.borrow().get_text().to_owned())
                .collect();
            assert_eq!(buttons, ["YES", "NO"]);
        });
        // the settings were saved without the mode
        assert_eq!(settings::get_string("UIMode"), "Full");
        // YES
        env.press(KEY_A);
        assert_eq!(settings::get_string("UIMode"), "Kid");
        assert!(
            env.settings_file()
                .contains("<string name=\"UIMode\" value=\"Kid\" />")
        );
        assert!(top_is::<GuiMenu>());
        set_defaults();
    }

    #[test]
    fn start_deletes_the_ui_mode_confirmation() {
        let env = Env::new();
        set_defaults();
        push_menu();
        go_to_row(&env, row_of("UI SETTINGS"));
        env.press(KEY_A);
        env.press(KEY_RIGHT);
        // ES quirk: the box pushed by the save function is deleted by the
        // "close everything" loop
        env.press(KEY_START);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(settings::get_string("UIMode"), "Full");
        set_defaults();
    }

    #[test]
    fn other_settings() {
        let env = Env::new();
        set_defaults();
        push_menu();
        go_to_row(&env, row_of("OTHER SETTINGS"));
        env.press(KEY_A);
        let mut expected = vec![
            "VRAM LIMIT",
            "POWER SAVER MODES",
            "SAVE METADATA",
            "PARSE GAMESLISTS ONLY",
            "ASYNC FILE IO",
            "SEARCH FOR LOCAL ART",
            "SHOW HIDDEN FILES",
        ];
        if cfg!(feature = "omxplayer") {
            expected.push("USE OMX PLAYER (HW ACCELERATED)");
        }
        expected.extend(["INDEX FILES DURING SCREENSAVER", "SHOW FRAMERATE"]);
        let framerate = expected.len() - 1;
        assert_rows(
            &top_settings_labels(),
            &expected,
            &batocera_other_settings(),
        );
        with_top(|s: &GuiSettings| {
            let m = s.menu();
            assert_eq!(m.borrow().title().borrow().text(), "OTHER SETTINGS");
            assert_eq!(
                options::<String>(m, 1),
                (
                    ["disabled", "default", "enhanced", "instant"]
                        .map(str::to_owned)
                        .to_vec(),
                    vec!["disabled".to_owned()]
                )
            );
            assert_eq!(
                options::<String>(m, 2),
                (
                    ["on exit", "always", "never"].map(str::to_owned).to_vec(),
                    vec!["on exit".to_owned()]
                )
            );
        });

        // VRAM 100 -> 110, metadata "always", framerate on
        env.press(KEY_RIGHT);
        go_to_row(&env, 2);
        env.press(KEY_RIGHT);
        go_to_row(&env, framerate - 2);
        env.press(KEY_A);
        env.press(KEY_B);
        assert_eq!(settings::get_int("MaxVRAM"), 110);
        assert_eq!(settings::get_string("SaveGamelistsMode"), "always");
        assert!(settings::get_bool("DrawFramerate"));
        let file = env.settings_file();
        assert!(file.contains("<int name=\"MaxVRAM\" value=\"110\" />"));
        assert!(file.contains("<string name=\"SaveGamelistsMode\" value=\"always\" />"));
        assert!(file.contains("<bool name=\"DrawFramerate\" value=\"true\" />"));
        set_defaults();
    }

    #[test]
    fn configure_input_asks_first() {
        let env = Env::new();
        set_defaults();
        push_menu();
        go_to_row(&env, row_of("CONFIGURE INPUT"));
        env.press(KEY_A);
        assert!(top_is::<GuiMsgBox>());
        with_top(|m: &GuiMsgBox| {
            assert_eq!(
                m.msg().borrow().text(),
                "ARE YOU SURE YOU WANT TO CONFIGURE INPUT?"
            );
        });
        // NO
        env.press(KEY_RIGHT);
        env.press(KEY_A);
        assert!(top_is::<GuiMenu>());
        // YES
        env.press(KEY_A);
        env.press(KEY_A);
        assert!(top_is::<GuiDetectDevice>());
        assert_eq!(window::get_gui_stack_size(), 3);
    }

    #[test]
    fn quit_menu_confirms() {
        let env = Env::new();
        set_defaults();
        take_quit_requests();
        push_menu();
        go_to_row(&env, row_of("QUIT"));
        env.press(KEY_A);
        assert_eq!(
            top_settings_labels(),
            [
                "RESTART MISTERSTATION",
                "QUIT MISTERSTATION",
                "RESTART SYSTEM",
                "SHUTDOWN SYSTEM",
                "FAST SHUTDOWN SYSTEM",
            ]
        );
        with_top(|s: &GuiSettings| {
            assert_eq!(s.menu().borrow().title().borrow().text(), "QUIT");
        });

        let questions = [
            ("REALLY RESTART?", QuitMode::Restart),
            ("REALLY QUIT?", QuitMode::Quit),
            ("REALLY RESTART?", QuitMode::Reboot),
            ("REALLY SHUTDOWN?", QuitMode::Shutdown),
        ];
        for (i, (question, mode)) in questions.into_iter().enumerate() {
            if i > 0 {
                env.press(KEY_DOWN);
            }
            env.press(KEY_A);
            with_top(|m: &GuiMsgBox| assert_eq!(m.msg().borrow().text(), question));
            // NO does nothing
            env.press(KEY_RIGHT);
            env.press(KEY_A);
            assert!(take_quit_requests().is_empty());
            // YES quits
            env.press(KEY_A);
            env.press(KEY_A);
            assert_eq!(take_quit_requests(), [mode]);
            assert!(top_is::<GuiSettings>());
        }
        set_defaults();
    }

    #[test]
    fn quit_menu_without_confirmation_or_exit() {
        let env = Env::new();
        set_defaults();
        take_quit_requests();
        settings::set_bool("ConfirmQuit", false);
        settings::set_bool("ShowExit", false);
        open_quit_menu();
        assert_eq!(
            top_settings_labels(),
            [
                "RESTART MISTERSTATION",
                "RESTART SYSTEM",
                "SHUTDOWN SYSTEM",
                "FAST SHUTDOWN SYSTEM"
            ]
        );
        env.press(KEY_A);
        assert_eq!(take_quit_requests(), [QuitMode::Restart]);
        env.press(KEY_DOWN);
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert_eq!(take_quit_requests(), [QuitMode::Shutdown]);
        env.press(KEY_B);

        // restricted UI: no EmulationStation entries
        settings::set_bool("ForceKiosk", true);
        let menu = GuiMenu::new();
        assert_eq!(labels(menu.menu()), main_entries_restricted());
        open_quit_menu();
        assert_eq!(
            top_settings_labels(),
            ["RESTART SYSTEM", "SHUTDOWN SYSTEM", "FAST SHUTDOWN SYSTEM"]
        );
        set_defaults();
    }

    /// Plain ES mode on generic Linux: Batocera's SUSPEND SYSTEM where
    /// systemd (or elogind) can suspend, BRIGHTNESS in SYSTEM SETTINGS
    /// where a backlight can be set; neither elsewhere.
    #[test]
    fn plain_es_mode_suspend_and_brightness() {
        use crate::app::api_system::{self, runner};
        let env = Env::new();
        set_defaults();
        take_quit_requests();
        runner::reset();
        let es_rows = [
            "RESTART MISTERSTATION",
            "QUIT MISTERSTATION",
            "RESTART SYSTEM",
            "SHUTDOWN SYSTEM",
            "FAST SHUTDOWN SYSTEM",
        ];

        // the kernel cannot sleep: ES's quit menu
        runner::add_files(&["/run/systemd/system", "/usr/bin/systemctl"]);
        api_system::set_power_state_for_test("disk");
        open_quit_menu();
        assert_eq!(top_settings_labels(), es_rows);
        env.press(KEY_B);

        // logind refuses: no row either
        api_system::set_power_state_for_test("freeze mem disk");
        runner::add_files(&["/usr/bin/busctl"]);
        runner::set_output(api_system::LOGIND_CAN_SUSPEND, &["s \"challenge\""], 0);
        open_quit_menu();
        assert_eq!(top_settings_labels(), es_rows);
        env.press(KEY_B);

        // it can: SUSPEND SYSTEM after RESTART SYSTEM, as Batocera
        runner::set_output(api_system::LOGIND_CAN_SUSPEND, &["s \"yes\""], 0);
        open_quit_menu();
        assert_eq!(
            top_settings_labels(),
            [
                "RESTART MISTERSTATION",
                "QUIT MISTERSTATION",
                "RESTART SYSTEM",
                "SUSPEND SYSTEM",
                "SHUTDOWN SYSTEM",
                "FAST SHUTDOWN SYSTEM",
            ]
        );
        go_to_row(&env, 3);
        env.press(KEY_A);
        with_top(|m: &GuiMsgBox| assert_eq!(m.msg().borrow().text(), "REALLY SUSPEND ?"));
        runner::take_commands();
        env.press(KEY_A);
        window::flush_deferred();
        // (test builds ask logind again; the program asks once per run)
        assert_eq!(
            runner::take_commands().last().map(String::as_str),
            Some("systemctl suspend")
        );
        assert!(take_quit_requests().is_empty());
        assert!(!top_is::<GuiSettings>(), "the quit menu closed");

        // elogind without systemd
        runner::reset();
        runner::add_files(&["/usr/bin/loginctl"]);
        assert_eq!(api_system::es_suspend_command(), Some("loginctl suspend"));
        // a MiSTer: never
        crate::app::mister::framebuffer::set_test_is_mister(Some(true));
        assert!(!api_system::is_scripting_supported(
            api_system::ScriptId::Suspend
        ));
        crate::app::mister::framebuffer::set_test_is_mister(None);

        // no backlight: no SYSTEM SETTINGS
        assert!(!has_system_settings());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        std::fs::create_dir_all(format!("{root}/acpi_video0")).unwrap();
        std::fs::write(format!("{root}/acpi_video0/brightness"), "3\n").unwrap();
        std::fs::write(format!("{root}/acpi_video0/max_brightness"), "0\n").unwrap();
        api_system::set_backlight_root_for_test(root);
        assert!(!has_system_settings(), "a backlight without steps");
        std::fs::create_dir_all(format!("{root}/intel_backlight")).unwrap();
        std::fs::write(format!("{root}/intel_backlight/brightness"), "60\n").unwrap();
        std::fs::write(format!("{root}/intel_backlight/max_brightness"), "120\n").unwrap();
        assert!(has_system_settings());
        assert!(
            labels(GuiMenu::new().menu())
                .iter()
                .any(|l| l == "SYSTEM SETTINGS")
        );
        open_system_settings();
        // upstream 7f5010e5: the brightness box's switch after the slider
        let labels = top_settings_labels();
        assert_eq!(
            labels[labels.len() - 3..],
            [
                "BRIGHTNESS",
                "SHOW OVERLAY WHEN BRIGHTNESS CHANGES",
                "ENABLE ROMM INTEGRATION"
            ]
        );
        // a MiSTer: its own system settings only
        crate::app::mister::framebuffer::set_test_is_mister(Some(true));
        assert!(!es_mode_brightness());
        crate::app::mister::framebuffer::set_test_is_mister(None);

        api_system::set_backlight_root_for_test("");
        api_system::set_power_state_for_test("");
        runner::reset();
        set_defaults();
    }
}
