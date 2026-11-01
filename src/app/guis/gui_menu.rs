//! Port of `es-app/src/guis/GuiMenu.{h,cpp}`: the main menu (START) and
//! its settings submenus.
//!
//! The `open*` member functions only use `mWindow`; they are free
//! functions here, so the row handlers (which run while the menu is being
//! dispatched to) don't need the menu. Preprocessor branches:
//! `#if defined(__linux__)` is `#[cfg(target_os = "linux")]` (the audio
//! card and device rows), `#ifdef _OMX_` is the `omxplayer` feature.

use std::cell::RefCell;
use std::rc::Rc;

use log::{debug, warn};

use super::gui_collection_systems_options::GuiCollectionSystemsOptions;
use super::gui_general_screensaver_options::GuiGeneralScreensaverOptions;
use super::gui_info_popup::GuiInfoPopup;
use super::gui_scraper_start::GuiScraperStart;
use super::gui_settings::{GuiSettings, system_help_style};
use crate::app::collection_system_manager;
use crate::app::emulation_station::{PROGRAM_BUILT_STRING, PROGRAM_VERSION_STRING};
use crate::app::file_data::{FileChangeType, FileDataRef, get_sort_type_from_string};
use crate::app::scrapers::scraper::get_scraper_list;
use crate::app::system_data;
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::app::volume_control;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::{MenuComponent, make_arrow};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_detect_device::GuiDetectDevice;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math;
use crate::core::platform::QuitMode;
use crate::core::power_saver::{self, Mode};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_medium, font_size_small};
use crate::core::scripting;
use crate::core::settings;
use crate::core::theme_data::ThemeData;
use crate::core::utils::string_util;
use crate::core::window;

/// `class GuiMenu`.
///
/// ES's `mListSort` member (an `OptionListComponent<const
/// FileData::SortType*>`) is never set nor used and is not ported.
pub struct GuiMenu {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    version: Rc<RefCell<TextComponent>>,
}

/// `Font::get(FONT_SIZE_MEDIUM)`.
fn font_medium() -> Rc<Font> {
    Font::get(font_size_medium() as i32, Font::get_default_path())
}

/// `std::make_shared<TextComponent>(window, text, Font::get(FONT_SIZE_MEDIUM), 0x777777FF)`.
fn medium_text(text: &str) -> Rc<RefCell<TextComponent>> {
    gui_component::make(TextComponent::with_text(
        text,
        font_medium(),
        0x777777FF,
        Alignment::Left,
    ))
}

impl GuiMenu {
    /// `GuiMenu(Window*)`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut gui = Self {
            base: GuiComponentBase::new(),
            menu: gui_component::make(MenuComponent::new("MAIN MENU")),
            version: gui_component::make(TextComponent::new()),
        };

        let is_full_ui = ui_mode_controller::is_ui_mode_full();

        if is_full_ui {
            gui.add_entry("SCRAPER", 0x777777FF, true, open_scraper_settings);
            gui.add_entry("SOUND SETTINGS", 0x777777FF, true, open_sound_settings);
            gui.add_entry("UI SETTINGS", 0x777777FF, true, open_ui_settings);
            gui.add_entry(
                "GAME COLLECTION SETTINGS",
                0x777777FF,
                true,
                open_collection_system_settings,
            );
            gui.add_entry("OTHER SETTINGS", 0x777777FF, true, open_other_settings);
            gui.add_entry("CONFIGURE INPUT", 0x777777FF, true, open_config_input);
        } else {
            gui.add_entry("SOUND SETTINGS", 0x777777FF, true, open_sound_settings);
        }

        gui.add_entry("QUIT", 0x777777FF, true, open_quit_menu);

        gui.base.add_child(gui.menu.clone());
        gui.add_version_info();
        let size = gui.menu.borrow().get_size();
        gui.set_size_v(size);
        let size = gui.base.size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            renderer::get_screen_height() as f32 * 0.15,
            0.0,
        );
        gui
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
            version.set_font(Some(Font::get(
                font_size_small() as i32,
                Font::get_default_path(),
            )));
            version.set_color(0x5E5E5EFF);
            version.set_text(&format!(
                "EMULATIONSTATION V{}{build_date}",
                string_util::to_upper(PROGRAM_VERSION_STRING)
            ));
            version.set_horizontal_alignment(Alignment::Center);
        }
        self.base.add_child(self.version.clone());
    }

    /// `addEntry`.
    fn add_entry(&mut self, name: &str, color: u32, add_arrow: bool, func: impl Fn() + 'static) {
        let font = font_medium();

        // populate the list
        let mut row = ComponentListRow::new();
        row.add_element(
            gui_component::make(TextComponent::with_text(name, font, color, Alignment::Left)),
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
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// `mVersion`.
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
    let mut s = GuiSettings::new("SCRAPER");

    // scrape from
    let scraper_list = OptionListComponent::<String>::new("SCRAPE FROM", false);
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

    s.add_with_label("SCRAPE FROM", scraper_list.clone());
    s.add_save_func(move || settings::set_string("Scraper", &scraper_list.borrow().get_selected()));

    // scrape ratings
    let scrape_ratings = gui_component::make(SwitchComponent::new(false));
    scrape_ratings
        .borrow_mut()
        .set_state(settings::get_bool("ScrapeRatings"));
    s.add_with_label("SCRAPE RATINGS", scrape_ratings.clone());
    s.add_save_func(move || {
        settings::set_bool("ScrapeRatings", scrape_ratings.borrow().get_state())
    });

    // scrape now
    let mut row = ComponentListRow::new();
    let open_scrape_now = || window::push_gui(gui_component::make(GuiScraperStart::new()));
    let saver = s.save_handle();
    let open_and_save = move || {
        saver.save();
        open_scrape_now();
    };
    row.make_accept_input_handler(open_and_save);

    let scrape_now = medium_text("SCRAPE NOW");
    let bracket = make_arrow();
    row.add_element(scrape_now, true, true);
    row.add_element(bracket, false, true);
    s.add_row(&row);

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
    let mut s = GuiSettings::new("SOUND SETTINGS");

    // volume
    let volume = gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"));
    volume
        .borrow_mut()
        .set_value(volume_control::get_volume() as f32);
    s.add_with_label("SYSTEM VOLUME", volume.clone());
    s.add_save_func(move || {
        volume_control::set_volume(math::round(volume.borrow().get_value()) as i32);
    });

    if ui_mode_controller::is_ui_mode_full() {
        #[cfg(target_os = "linux")]
        {
            // audio card
            let audio_card = OptionListComponent::<String>::new("AUDIO CARD", false);
            add_setting_values(
                &audio_card,
                &["default", "sysdefault", "dmix", "hw", "plughw", "null"],
                "AudioCard",
            );
            s.add_with_label("AUDIO CARD", audio_card.clone());
            s.add_save_func(move || {
                settings::set_string("AudioCard", &audio_card.borrow().get_selected());
                volume_control::deinit();
                volume_control::init();
            });

            // volume control device
            let vol_dev = OptionListComponent::<String>::new("AUDIO DEVICE", false);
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
            s.add_with_label("AUDIO DEVICE", vol_dev.clone());
            s.add_save_func(move || {
                settings::set_string("AudioDevice", &vol_dev.borrow().get_selected());
                volume_control::deinit();
                volume_control::init();
            });
        }

        // disable sounds
        let sounds_enabled = gui_component::make(SwitchComponent::new(false));
        sounds_enabled
            .borrow_mut()
            .set_state(settings::get_bool("EnableSounds"));
        s.add_with_label("ENABLE NAVIGATION SOUNDS", sounds_enabled.clone());
        s.add_save_func(move || {
            if sounds_enabled.borrow().get_state()
                && !settings::get_bool("EnableSounds")
                && power_saver::get_mode() == Mode::Instant
            {
                settings::set_string("PowerSaverMode", "default");
                power_saver::init();
            }
            settings::set_bool("EnableSounds", sounds_enabled.borrow().get_state());
        });

        let video_audio = gui_component::make(SwitchComponent::new(false));
        video_audio
            .borrow_mut()
            .set_state(settings::get_bool("VideoAudio"));
        s.add_with_label("ENABLE VIDEO AUDIO", video_audio.clone());
        s.add_save_func(move || settings::set_bool("VideoAudio", video_audio.borrow().get_state()));

        #[cfg(feature = "omxplayer")]
        {
            // OMX player Audio Device
            let omx_audio_dev =
                OptionListComponent::<String>::new("OMX PLAYER AUDIO DEVICE", false);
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
            s.add_with_label("OMX PLAYER AUDIO DEVICE", omx_audio_dev.clone());
            s.add_save_func(move || {
                let selected = omx_audio_dev.borrow().get_selected();
                if settings::get_string("OMXAudioDev") != selected {
                    settings::set_string("OMXAudioDev", &selected);
                }
            });
        }
    }

    window::push_gui(gui_component::make(s));
}

/// `openUISettings`.
fn open_ui_settings() {
    let mut s = GuiSettings::new("UI SETTINGS");

    //UI mode
    let ui_mode_selection = OptionListComponent::<String>::new("UI MODE", false);
    let ui_modes = ui_mode_controller::get_ui_modes();
    for it in &ui_modes {
        ui_mode_selection
            .borrow_mut()
            .add(it, it.clone(), settings::get_string("UIMode") == *it);
    }
    s.add_with_label("UI MODE", ui_mode_selection.clone());
    s.add_save_func(move || {
        let selected_mode = ui_mode_selection.borrow().get_selected();
        if selected_mode != "Full" {
            let mut msg =
                format!("You are changing the UI to a restricted mode:\n{selected_mode}\n");
            msg += "This will hide most menu-options to prevent changes to the system.\n";
            msg += "To unlock and return to the full UI, enter this code: \n";
            msg += &format!(
                "\"{}\"\n\n",
                ui_mode_controller::get_formatted_pass_key_str()
            );
            msg += "Do you want to proceed?";
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                &msg,
                "YES",
                Some(Rc::new(move || {
                    debug!("Setting UI mode to {selected_mode}");
                    settings::set_string("UIMode", &selected_mode);
                    settings::save_file();
                })),
                "NO",
                None,
                "",
                None,
            )));
        }
    });

    // screensaver
    let mut screensaver_row = ComponentListRow::new();
    screensaver_row.elements.clear();
    screensaver_row.add_element(medium_text("SCREENSAVER SETTINGS"), true, true);
    screensaver_row.add_element(make_arrow(), false, true);
    screensaver_row.make_accept_input_handler(open_screensaver_options);
    s.add_row(&screensaver_row);

    // quick system select (left/right in game list view)
    let quick_sys_select = gui_component::make(SwitchComponent::new(false));
    quick_sys_select
        .borrow_mut()
        .set_state(settings::get_bool("QuickSystemSelect"));
    s.add_with_label("QUICK SYSTEM SELECT", quick_sys_select.clone());
    s.add_save_func(move || {
        settings::set_bool("QuickSystemSelect", quick_sys_select.borrow().get_state());
    });

    // carousel transition option
    let move_carousel = gui_component::make(SwitchComponent::new(false));
    move_carousel
        .borrow_mut()
        .set_state(settings::get_bool("MoveCarousel"));
    s.add_with_label("CAROUSEL TRANSITIONS", move_carousel.clone());
    s.add_save_func(move || {
        if move_carousel.borrow().get_state()
            && !settings::get_bool("MoveCarousel")
            && power_saver::get_mode() == Mode::Instant
        {
            settings::set_string("PowerSaverMode", "default");
            power_saver::init();
        }
        settings::set_bool("MoveCarousel", move_carousel.borrow().get_state());
    });

    // transition style
    let transition_style = OptionListComponent::<String>::new("TRANSITION STYLE", false);
    let transitions = ["fade", "slide", "instant"];
    for it in transitions {
        transition_style.borrow_mut().add(
            it,
            it.to_owned(),
            settings::get_string("TransitionStyle") == it,
        );
    }
    s.add_with_label("TRANSITION STYLE", transition_style.clone());
    s.add_save_func(move || {
        if settings::get_string("TransitionStyle") == "instant"
            && transition_style.borrow().get_selected() != "instant"
            && power_saver::get_mode() == Mode::Instant
        {
            settings::set_string("PowerSaverMode", "default");
            power_saver::init();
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

        let theme_set = OptionListComponent::<String>::new("THEME SET", false);
        for name in theme_sets.keys() {
            theme_set
                .borrow_mut()
                .add(name, name.clone(), *name == selected_set);
        }
        s.add_with_label("THEME SET", theme_set.clone());

        s.add_save_func(move || {
            let mut need_reload = false;
            let old_theme = settings::get_string("ThemeSet");
            let selected = theme_set.borrow().get_selected();
            if old_theme != selected {
                need_reload = true;
            }

            settings::set_string("ThemeSet", &selected);

            if need_reload {
                scripting::fire_event("theme-changed", &[&selected, &old_theme]);
                collection_system_manager::update_systems_list();
                view_controller::get().reload_all(true); // TODO - replace this with some sort of signal-based implementation
            }
        });
    }

    // GameList view style
    let gamelist_style = OptionListComponent::<String>::new("GAMELIST VIEW STYLE", false);
    let styles = ["automatic", "basic", "detailed", "video", "grid"];

    for it in styles {
        gamelist_style.borrow_mut().add(
            it,
            it.to_owned(),
            settings::get_string("GamelistViewStyle") == it,
        );
    }
    s.add_with_label("GAMELIST VIEW STYLE", gamelist_style.clone());
    s.add_save_func(move || {
        let mut need_reload = false;
        let selected = gamelist_style.borrow().get_selected();
        if settings::get_string("GamelistViewStyle") != selected {
            need_reload = true;
        }
        settings::set_string("GamelistViewStyle", &selected);
        if need_reload {
            view_controller::get().reload_all(false);
        }
    });

    // Optionally ignore leading articles when sorting game titles
    let ignore_articles = gui_component::make(SwitchComponent::new(false));
    ignore_articles
        .borrow_mut()
        .set_state(settings::get_bool("IgnoreLeadingArticles"));
    s.add_with_label("IGNORE ARTICLES (NAME SORT ONLY)", ignore_articles.clone());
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
            let popup = GuiInfoPopup::new("Files sorted", 4000, 500, 500);
            window::set_info_popup(Some(Rc::new(RefCell::new(popup))));
        }
    });

    // lb/rb uses full screen size paging instead of -10/+10 steps
    let use_fullscreen_paging = gui_component::make(SwitchComponent::new(false));
    use_fullscreen_paging
        .borrow_mut()
        .set_state(settings::get_bool("UseFullscreenPaging"));
    s.add_with_label(
        "USE FULL SCREEN PAGING FOR LB/RB",
        use_fullscreen_paging.clone(),
    );
    s.add_save_func(move || {
        settings::set_bool(
            "UseFullscreenPaging",
            use_fullscreen_paging.borrow().get_state(),
        );
    });

    // Optionally start in selected system
    let systemfocus_list = OptionListComponent::<String>::new("START ON SYSTEM", false);
    systemfocus_list.borrow_mut().add(
        "NONE",
        String::new(),
        settings::get_string("StartupSystem").is_empty(),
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
    s.add_with_label("START ON SYSTEM", systemfocus_list.clone());
    s.add_save_func(move || {
        settings::set_string("StartupSystem", &systemfocus_list.borrow().get_selected());
    });

    // show help
    let show_help = gui_component::make(SwitchComponent::new(false));
    show_help
        .borrow_mut()
        .set_state(settings::get_bool("ShowHelpPrompts"));
    s.add_with_label("ON-SCREEN HELP", show_help.clone());
    s.add_save_func(move || settings::set_bool("ShowHelpPrompts", show_help.borrow().get_state()));

    // enable filters (ForceDisableFilters)
    let enable_filter = gui_component::make(SwitchComponent::new(false));
    enable_filter
        .borrow_mut()
        .set_state(!settings::get_bool("ForceDisableFilters"));
    s.add_with_label("ENABLE FILTERS", enable_filter.clone());
    s.add_save_func(move || {
        let filter_is_enabled = !settings::get_bool("ForceDisableFilters");
        let state = enable_filter.borrow().get_state();
        settings::set_bool("ForceDisableFilters", !state);
        if state != filter_is_enabled {
            view_controller::get().reload_and_go_to_start();
        }
    });

    // hide start menu in Kid Mode
    let disable_start = gui_component::make(SwitchComponent::new(false));
    disable_start
        .borrow_mut()
        .set_state(settings::get_bool("DisableKidStartMenu"));
    s.add_with_label("DISABLE START MENU IN KID MODE", disable_start.clone());
    s.add_save_func(move || {
        settings::set_bool("DisableKidStartMenu", disable_start.borrow().get_state());
    });

    window::push_gui(gui_component::make(s));
}

/// `openOtherSettings`.
fn open_other_settings() {
    let mut s = GuiSettings::new("OTHER SETTINGS");

    // maximum vram
    let max_vram = gui_component::make(SliderComponent::new(0.0, 1000.0, 10.0, "Mb"));
    max_vram
        .borrow_mut()
        .set_value(settings::get_int("MaxVRAM") as f32);
    s.add_with_label("VRAM LIMIT", max_vram.clone());
    s.add_save_func(move || {
        settings::set_int("MaxVRAM", math::round(max_vram.borrow().get_value()) as i32);
    });

    // power saver
    let power_saver_list = OptionListComponent::<String>::new("POWER SAVER MODES", false);
    let modes = ["disabled", "default", "enhanced", "instant"];
    for it in modes {
        power_saver_list.borrow_mut().add(
            it,
            it.to_owned(),
            settings::get_string("PowerSaverMode") == it,
        );
    }
    s.add_with_label("POWER SAVER MODES", power_saver_list.clone());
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
    let gamelists_save_mode = OptionListComponent::<String>::new("SAVE METADATA", false);
    let save_modes = ["on exit", "always", "never"];

    for it in save_modes {
        gamelists_save_mode.borrow_mut().add(
            it,
            it.to_owned(),
            settings::get_string("SaveGamelistsMode") == it,
        );
    }
    s.add_with_label("SAVE METADATA", gamelists_save_mode.clone());
    s.add_save_func(move || {
        settings::set_string(
            "SaveGamelistsMode",
            &gamelists_save_mode.borrow().get_selected(),
        );
    });

    let parse_gamelists = gui_component::make(SwitchComponent::new(false));
    parse_gamelists
        .borrow_mut()
        .set_state(settings::get_bool("ParseGamelistOnly"));
    s.add_with_label("PARSE GAMESLISTS ONLY", parse_gamelists.clone());
    s.add_save_func(move || {
        settings::set_bool("ParseGamelistOnly", parse_gamelists.borrow().get_state());
    });

    let async_file_io = gui_component::make(SwitchComponent::new(false));
    async_file_io
        .borrow_mut()
        .set_state(settings::get_bool("AsyncFileIO"));
    s.add_with_label("ASYNC FILE IO", async_file_io.clone());
    s.add_save_func(move || settings::set_bool("AsyncFileIO", async_file_io.borrow().get_state()));

    let local_art = gui_component::make(SwitchComponent::new(false));
    local_art
        .borrow_mut()
        .set_state(settings::get_bool("LocalArt"));
    s.add_with_label("SEARCH FOR LOCAL ART", local_art.clone());
    s.add_save_func(move || settings::set_bool("LocalArt", local_art.borrow().get_state()));

    // hidden files
    let hidden_files = gui_component::make(SwitchComponent::new(false));
    hidden_files
        .borrow_mut()
        .set_state(settings::get_bool("ShowHiddenFiles"));
    s.add_with_label("SHOW HIDDEN FILES", hidden_files.clone());
    s.add_save_func(move || {
        settings::set_bool("ShowHiddenFiles", hidden_files.borrow().get_state())
    });

    #[cfg(feature = "omxplayer")]
    {
        // Video Player - VideoOmxPlayer
        let omx_player = gui_component::make(SwitchComponent::new(false));
        omx_player
            .borrow_mut()
            .set_state(settings::get_bool("VideoOmxPlayer"));
        s.add_with_label("USE OMX PLAYER (HW ACCELERATED)", omx_player.clone());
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
    let background_indexing = gui_component::make(SwitchComponent::new(false));
    background_indexing
        .borrow_mut()
        .set_state(settings::get_bool("BackgroundIndexing"));
    s.add_with_label(
        "INDEX FILES DURING SCREENSAVER",
        background_indexing.clone(),
    );
    s.add_save_func(move || {
        settings::set_bool(
            "BackgroundIndexing",
            background_indexing.borrow().get_state(),
        );
    });

    // framerate
    let framerate = gui_component::make(SwitchComponent::new(false));
    framerate
        .borrow_mut()
        .set_state(settings::get_bool("DrawFramerate"));
    s.add_with_label("SHOW FRAMERATE", framerate.clone());
    s.add_save_func(move || settings::set_bool("DrawFramerate", framerate.borrow().get_state()));

    window::push_gui(gui_component::make(s));
}

/// `openConfigInput`.
fn open_config_input() {
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        "ARE YOU SURE YOU WANT TO CONFIGURE INPUT?",
        "YES",
        Some(Rc::new(|| {
            window::push_gui(gui_component::make(GuiDetectDevice::new(false, None)));
        })),
        "NO",
        None,
        "",
        None,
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
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                question,
                "YES",
                Some(Rc::new(fx)),
                "NO",
                None,
                "",
                None,
            )));
        });
    } else {
        row.make_accept_input_handler(fx);
    }
}

/// `openQuitMenu`.
fn open_quit_menu() {
    let mut s = GuiSettings::new("QUIT");

    // command line switch
    let confirm_quit = settings::get_bool("ConfirmQuit");

    let mut row = ComponentListRow::new();
    if ui_mode_controller::is_ui_mode_full() {
        make_quit_handler(&mut row, confirm_quit, "REALLY RESTART?", restart_es_fx);
        row.add_element(medium_text("RESTART EMULATIONSTATION"), true, true);
        s.add_row(&row);

        if settings::get_bool("ShowExit") {
            row.elements.clear();
            make_quit_handler(&mut row, confirm_quit, "REALLY QUIT?", quit_es_fx);
            row.add_element(medium_text("QUIT EMULATIONSTATION"), true, true);
            s.add_row(&row);
        }
    }

    row.elements.clear();
    make_quit_handler(&mut row, confirm_quit, "REALLY RESTART?", reboot_sys_fx);
    row.add_element(medium_text("RESTART SYSTEM"), true, true);
    s.add_row(&row);

    row.elements.clear();
    make_quit_handler(&mut row, confirm_quit, "REALLY SHUTDOWN?", shutdown_sys_fx);
    row.add_element(medium_text("SHUTDOWN SYSTEM"), true, true);
    s.add_row(&row);
    window::push_gui(gui_component::make(s));
}

/// `openScreensaverOptions`.
fn open_screensaver_options() {
    window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new(
        "SCREENSAVER SETTINGS",
    )));
}

/// `openCollectionSystemSettings`.
fn open_collection_system_settings() {
    window::push_gui(gui_component::make(GuiCollectionSystemsOptions::new()));
}

impl GuiComponent for GuiMenu {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let mut version = self.version.borrow_mut();
        version.set_size(size.x, 0.0);
        let h = version.get_size().y;
        version.set_position(0.0, size.y - h, 0.0);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }

        if (config.is_mapped_to("b", input) || config.is_mapped_to("start", input))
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
            ("a".to_owned(), "select".to_owned()),
            ("start".to_owned(), "close".to_owned()),
        ]
    }
}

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

    fn take_quit_requests() -> Vec<QuitMode> {
        QUIT_REQUESTS.with(|q| std::mem::take(&mut *q.borrow_mut()))
    }

    /// Sets the settings the menus read to ES's defaults.
    fn set_defaults() {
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

    fn push_menu() {
        window::push_gui(gui_component::make(GuiMenu::new()));
        window::flush_deferred();
    }

    /// Takes the top GUI off the stack without dropping it (its save
    /// functions would set the system volume).
    fn take_without_saving() {
        let top = top();
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        std::mem::forget(top);
    }

    fn top_settings_labels() -> Vec<String> {
        with_top(|s: &GuiSettings| labels(s.menu()))
    }

    #[test]
    fn full_mode_entries_layout_and_prompts() {
        let _env = Env::new();
        set_defaults();
        let mut menu = GuiMenu::new();
        assert_eq!(menu.menu().borrow().title().borrow().text(), "MAIN MENU");
        assert_eq!(
            labels(menu.menu()),
            [
                "SCRAPER",
                "SOUND SETTINGS",
                "UI SETTINGS",
                "GAME COLLECTION SETTINGS",
                "OTHER SETTINGS",
                "CONFIGURE INPUT",
                "QUIT",
            ]
        );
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
                "EMULATIONSTATION V{}",
                string_util::to_upper(PROGRAM_VERSION_STRING)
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
                "EMULATIONSTATION V{}   ({})",
                string_util::to_upper(PROGRAM_VERSION_STRING),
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
        assert_eq!(labels(menu.menu()), ["SOUND SETTINGS", "QUIT"]);
        settings::set_string("UIMode", "Full");
    }

    #[test]
    fn forced_kiosk_is_restricted() {
        let _env = Env::new();
        set_defaults();
        settings::set_bool("ForceKiosk", true);
        let menu = GuiMenu::new();
        assert_eq!(labels(menu.menu()), ["SOUND SETTINGS", "QUIT"]);
        settings::set_bool("ForceKiosk", false);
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
                    vec!["ScreenScraper".to_owned(), "TheGamesDB".to_owned()],
                    vec!["TheGamesDB".to_owned()]
                )
            );
            assert!(switch_state(s.menu(), 1));
        });
        assert_eq!(
            top_settings_labels(),
            ["SCRAPE FROM", "SCRAPE RATINGS", "SCRAPE NOW"]
        );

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
        assert_eq!(top_settings_labels(), expected);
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
        assert_eq!(top_settings_labels(), ["SYSTEM VOLUME"]);
        take_without_saving();
        set_defaults();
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
        go_to_row(&env, 2);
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
            "ON-SCREEN HELP",
            "ENABLE FILTERS",
            "DISABLE START MENU IN KID MODE",
        ]);
        assert_eq!(top_settings_labels(), expected);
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
                    vec!["fade".to_owned(), "slide".to_owned(), "instant".to_owned()],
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
            // "retropie" is not offered
            assert_eq!(
                options::<String>(m, after_theme + 3),
                (
                    vec!["NONE".to_owned(), "snes".to_owned()],
                    vec!["snes".to_owned()]
                )
            );
            // ENABLE FILTERS shows !ForceDisableFilters
            assert!(switch_state(m, after_theme + 5));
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
        go_to_row(&env, 2);
        env.press(KEY_A);
        // UI MODE: Full -> Kiosk -> Kid
        env.press(KEY_RIGHT);
        env.press(KEY_RIGHT);
        env.press(KEY_B);
        assert!(top_is::<GuiMsgBox>());
        with_top(|m: &GuiMsgBox| {
            assert_eq!(
                m.msg().borrow().text(),
                "You are changing the UI to a restricted mode:\nKid\nThis will hide most menu-options to prevent changes to the system.\nTo unlock and return to the full UI, enter this code: \n\"\u{2191}, \u{2191}, \u{2193}, \u{2193}, \u{2190}, \u{2192}, \u{2190}, \u{2192}, B, A\"\n\nDo you want to proceed?"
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
        go_to_row(&env, 2);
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
        go_to_row(&env, 4);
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
        assert_eq!(top_settings_labels(), expected);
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
        go_to_row(&env, expected.len() - 3);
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
        go_to_row(&env, 5);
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
        go_to_row(&env, 6);
        env.press(KEY_A);
        assert_eq!(
            top_settings_labels(),
            [
                "RESTART EMULATIONSTATION",
                "QUIT EMULATIONSTATION",
                "RESTART SYSTEM",
                "SHUTDOWN SYSTEM",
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
                "RESTART EMULATIONSTATION",
                "RESTART SYSTEM",
                "SHUTDOWN SYSTEM"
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
        assert_eq!(labels(menu.menu()), ["SOUND SETTINGS", "QUIT"]);
        open_quit_menu();
        assert_eq!(top_settings_labels(), ["RESTART SYSTEM", "SHUTDOWN SYSTEM"]);
        set_defaults();
    }
}
