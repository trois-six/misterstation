//! Port of `es-app/src/guis/GuiVideoScreensaverOptions.{h,cpp}`: the
//! "VIDEO SCREENSAVER" menu. ES's `_OMX_` parts are built with the
//! `omxplayer` feature.
//!
//! Batocera's random video rows follow ES's (its `addVideoScreensaverOptions`):
//! the clock, the marquee and decoration, and the custom video folder
//! (picked with the file browser).

use std::rc::Rc;

use super::gui_file_browser::FileTypes;
use super::gui_screensaver_options::{
    GuiScreensaverOptions, add_date_time_rows, add_marquee_and_decoration_rows, add_setting_switch,
    forward_screensaver_options,
};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component;
use crate::core::gui_component::GuiComponent;
#[cfg(feature = "omxplayer")]
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{n_, tr};
use crate::core::math;
use crate::core::power_saver;
use crate::core::resources::font::Alignment;
use crate::core::settings;
#[cfg(feature = "omxplayer")]
use crate::core::window;

/// `class GuiVideoScreensaverOptions : public GuiScreensaverOptions`.
pub struct GuiVideoScreensaverOptions {
    inner: GuiScreensaverOptions,
}

forward_screensaver_options!(GuiVideoScreensaverOptions);

impl GuiVideoScreensaverOptions {
    /// `GuiVideoScreensaverOptions(window, title)`.
    pub fn new(title: &str) -> Self {
        let mut s = Self {
            inner: GuiScreensaverOptions::new(title),
        };

        // timeout to swap videos
        let swap = gui_component::make(SliderComponent::new(10.0, 1000.0, 1.0, "s"));
        swap.borrow_mut()
            .set_value((settings::get_int("ScreenSaverSwapVideoTimeout") / 1000) as f32);
        s.add_with_label(tr("SWAP VIDEO AFTER (SECS)"), swap.clone());
        s.add_save_func(move || {
            let play_next_timeout = math::round(swap.borrow().get_value()) as i32 * 1000;
            settings::set_int("ScreenSaverSwapVideoTimeout", play_next_timeout);
            power_saver::update_timeouts();
        });

        let stretch_screensaver = gui_component::make(SwitchComponent::new(false));
        stretch_screensaver
            .borrow_mut()
            .set_state(settings::get_bool("StretchVideoOnScreenSaver"));
        s.add_with_label(
            tr("STRETCH VIDEO ON SCREENSAVER"),
            stretch_screensaver.clone(),
        );
        s.add_save_func(move || {
            settings::set_bool(
                "StretchVideoOnScreenSaver",
                stretch_screensaver.borrow().get_state(),
            );
        });

        #[cfg(feature = "omxplayer")]
        {
            let ss_omx = gui_component::make(SwitchComponent::new(false));
            ss_omx
                .borrow_mut()
                .set_state(settings::get_bool("ScreenSaverOmxPlayer"));
            s.add_with_label(tr("USE OMX PLAYER FOR SCREENSAVER"), ss_omx.clone());
            s.add_save_func(move || {
                settings::set_bool("ScreenSaverOmxPlayer", ss_omx.borrow().get_state());
            });
        }

        // Render Video Game Name as subtitles
        let ss_info = OptionListComponent::<String>::new(tr("SHOW GAME INFO"), false);
        let info_type = [n_("always"), n_("start & end"), n_("never")];
        for it in info_type {
            // Batocera: the choice's name translated, the setting ES's value
            ss_info.borrow_mut().add(
                tr(it),
                it.to_owned(),
                settings::get_string("ScreenSaverGameInfo") == it,
            );
        }
        s.add_with_label(tr("SHOW GAME INFO ON SCREENSAVER"), ss_info.clone());
        s.add_save_func(move || {
            settings::set_string("ScreenSaverGameInfo", &ss_info.borrow().get_selected());
        });

        let ss_video_mute = gui_component::make(SwitchComponent::new(false));
        ss_video_mute
            .borrow_mut()
            .set_state(settings::get_bool("ScreenSaverVideoMute"));
        s.add_with_label(tr("MUTE SCREENSAVER AUDIO"), ss_video_mute.clone());
        s.add_save_func(move || {
            settings::set_bool("ScreenSaverVideoMute", ss_video_mute.borrow().get_state());
        });

        let ss_vlc_resolution = OptionListComponent::<String>::new(tr("VIDEO RESOLUTION"), false);
        let vlc_res = [
            n_("original"), // renders at original video resolution, stretched to fit screen
            n_("low"),      // 25% of screen resolution
            n_("medium"),   // 50% of screen resolution
            n_("high"),     // 75% of screen resolution
            n_("max"),      // full screen resolution
        ];
        for it in vlc_res {
            ss_vlc_resolution.borrow_mut().add(
                tr(it),
                it.to_owned(),
                settings::get_string("VlcScreenSaverResolution") == it,
            );
        }
        s.add_with_label(
            tr("VLC: SCREENSAVER VIDEO RESOLUTION"),
            ss_vlc_resolution.clone(),
        );
        s.add_save_func(move || {
            settings::set_string(
                "VlcScreenSaverResolution",
                &ss_vlc_resolution.borrow().get_selected(),
            );
        });

        #[cfg(feature = "omxplayer")]
        {
            let row = ComponentListRow::new();

            // Set subtitle position
            let ss_omx_subs_align =
                OptionListComponent::<String>::new(tr("GAME INFO ALIGNMENT"), false);
            let align_mode = [n_("left"), n_("center")];
            for it in align_mode {
                ss_omx_subs_align.borrow_mut().add(
                    tr(it),
                    it.to_owned(),
                    settings::get_string("SubtitleAlignment") == it,
                );
            }
            s.add_with_label(tr("OMX: GAME INFO ALIGNMENT"), ss_omx_subs_align.clone());
            s.add_save_func(move || {
                settings::set_string(
                    "SubtitleAlignment",
                    &ss_omx_subs_align.borrow().get_selected(),
                );
            });

            // Set font size
            let ss_omx_font_size = gui_component::make(SliderComponent::new(1.0, 64.0, 1.0, "h"));
            ss_omx_font_size
                .borrow_mut()
                .set_value(settings::get_int("SubtitleSize") as f32);
            s.add_with_label(tr("OMX: GAME INFO FONT SIZE"), ss_omx_font_size.clone());
            s.add_save_func(move || {
                let sub_size = math::round(ss_omx_font_size.borrow().get_value()) as i32;
                settings::set_int("SubtitleSize", sub_size);
            });

            // Define subtitle font
            let ss_omx_font_file = small_text();
            s.add_editable_text_component(
                &row,
                tr("OMX: PATH TO FONT FILE"),
                ss_omx_font_file.clone(),
                &settings::get_string("SubtitleFont"),
            );
            s.add_save_func(move || {
                settings::set_string("SubtitleFont", &ss_omx_font_file.borrow().get_value());
            });

            // Define subtitle italic font
            let ss_omx_italic_font_file = small_text();
            s.add_editable_text_component(
                &row,
                tr("OMX: PATH TO ITALIC FONT FILE"),
                ss_omx_italic_font_file.clone(),
                &settings::get_string("SubtitleItalicFont"),
            );
            s.add_save_func(move || {
                settings::set_string(
                    "SubtitleItalicFont",
                    &ss_omx_italic_font_file.borrow().get_value(),
                );
            });
        }

        s.add_batocera_rows();
        s
    }

    /// Batocera's rows: the clock, the marquee and decoration (not drawn
    /// over omxplayer), the custom videos.
    fn add_batocera_rows(&mut self) {
        let omx = cfg!(feature = "omxplayer") && settings::get_bool("ScreenSaverOmxPlayer");
        add_date_time_rows(self);
        if !omx {
            add_marquee_and_decoration_rows(self);
        }

        // video source
        add_setting_switch(
            self,
            tr("USE CUSTOM VIDEOS"),
            "SlideshowScreenSaverCustomVideoSource",
        );
        let row = ComponentListRow::new();

        // custom video directory
        let video_dir = small_text();
        self.add_browsable_path(
            &row,
            tr("CUSTOM VIDEO DIRECTORY"),
            video_dir.clone(),
            &settings::get_string("SlideshowScreenSaverVideoDir"),
            FileTypes::DIRECTORY,
        );
        self.add_save_func(move || {
            settings::set_string(
                "SlideshowScreenSaverVideoDir",
                &video_dir.borrow().get_value(),
            );
        });

        // recurse custom video directory
        add_setting_switch(
            self,
            tr("USE VIDEOS IN SUBFOLDERS OF CUSTOM DIRECTORY"),
            "SlideshowScreenSaverVideoRecurse",
        );

        // custom video filter
        let video_filter = small_text();
        self.add_editable_text_component(
            &row,
            tr("CUSTOM VIDEO FILE EXTENSIONS"),
            video_filter.clone(),
            &settings::get_string("SlideshowScreenSaverVideoFilter"),
        );
        self.add_save_func(move || {
            settings::set_string(
                "SlideshowScreenSaverVideoFilter",
                &video_filter.borrow().get_value(),
            );
        });
    }

    /// `save()` override.
    ///
    /// ES quirk: only the destructor calls `save()`, from
    /// `~GuiScreensaverOptions`, where the virtual call resolves to the
    /// base class: this override (and its OMX warning) never runs.
    pub fn save(&self) {
        #[cfg(feature = "omxplayer")]
        let starting_status_not_risky = settings::get_string("ScreenSaverGameInfo") == "never"
            || !settings::get_bool("ScreenSaverOmxPlayer");
        self.inner.save();

        #[cfg(feature = "omxplayer")]
        {
            let end_status_risky = settings::get_string("ScreenSaverGameInfo") != "never"
                && settings::get_bool("ScreenSaverOmxPlayer");
            if starting_status_not_risky && end_status_risky {
                // if before it wasn't risky but now there's a risk of problems, show warning
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    "Using OMX Player and displaying Game Info may result in the video flickering in some TV modes. If that happens, consider:\n\n\u{2022} Disabling the \"Show Game Info\" option;\n\u{2022} Disabling \"Overscan\" on the Pi configuration menu might help:\nRetroPie > Raspi-Config > Advanced Options > Overscan > \"No\".\n\u{2022} Disabling the use of OMX Player for the screensaver.",
                    tr("GOT IT!"),
                    Some(Rc::new(|| {})),
                    "",
                    None,
                    "",
                    None,
                )));
            }
        }
    }
}

/// `std::make_shared<TextComponent>(mWindow, "", Font::get(FONT_SIZE_SMALL), 0x777777FF)`.
/// Batocera: the menu theme's font and color (the same by default).
fn small_text() -> Rc<std::cell::RefCell<TextComponent>> {
    gui_component::make(TextComponent::with_text(
        "",
        menu_theme().text_small_font(),
        menu_theme().text_small_color,
        Alignment::start(),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::gui_settings::test_util::*;
    use super::*;
    use crate::core::window;

    #[test]
    fn rows_and_save() {
        let env = Env::new();
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
        settings::set_string("ScreenSaverGameInfo", "never");
        settings::set_bool("ScreenSaverVideoMute", false);
        // ES's _OMX_ default (not in settings.rs yet)
        settings::set_string("SubtitleAlignment", "left");
        let s = GuiVideoScreensaverOptions::new("VIDEO SCREENSAVER");
        let mut expected = vec!["SWAP VIDEO AFTER (SECS)", "STRETCH VIDEO ON SCREENSAVER"];
        if cfg!(feature = "omxplayer") {
            expected.push("USE OMX PLAYER FOR SCREENSAVER");
        }
        expected.extend([
            "SHOW GAME INFO ON SCREENSAVER",
            "MUTE SCREENSAVER AUDIO",
            "VLC: SCREENSAVER VIDEO RESOLUTION",
        ]);
        if cfg!(feature = "omxplayer") {
            expected.extend([
                "OMX: GAME INFO ALIGNMENT",
                "OMX: GAME INFO FONT SIZE",
                "OMX: PATH TO FONT FILE",
                "OMX: PATH TO ITALIC FONT FILE",
            ]);
        }
        // Batocera's rows
        expected.extend([
            "SHOW DATE TIME",
            "DATE FORMAT",
            "TIME FORMAT",
            "USE MARQUEE AS GAME INFO",
            "USE CUSTOM VIDEOS",
            "CUSTOM VIDEO DIRECTORY",
            "USE VIDEOS IN SUBFOLDERS OF CUSTOM DIRECTORY",
            "CUSTOM VIDEO FILE EXTENSIONS",
        ]);
        assert_eq!(labels(s.menu()), expected);
        let date = expected.iter().position(|l| *l == "DATE FORMAT").unwrap();
        assert_eq!(
            options::<String>(s.menu(), date),
            (
                vec![
                    "%Y-%m-%d".to_owned(),
                    "%d-%m-%Y".to_owned(),
                    "%A, %B %d".to_owned(),
                    "%b %d, %Y".to_owned()
                ],
                vec!["%Y-%m-%d".to_owned()]
            )
        );
        let info = expected
            .iter()
            .position(|l| *l == "SHOW GAME INFO ON SCREENSAVER")
            .unwrap();
        assert_eq!(
            options::<String>(s.menu(), info),
            (
                vec![
                    "always".to_owned(),
                    "start & end".to_owned(),
                    "never".to_owned()
                ],
                vec!["never".to_owned()]
            )
        );
        let res = info + 2;
        assert_eq!(options::<String>(s.menu(), res).0.len(), 5);

        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        // swap video: 30 -> 31 s
        env.press(KEY_RIGHT);
        // mute screensaver audio
        go_to_row(&env, info + 1);
        env.press(KEY_A);
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(settings::get_int("ScreenSaverSwapVideoTimeout"), 31000);
        assert!(settings::get_bool("ScreenSaverVideoMute"));
        let file = env.settings_file();
        assert!(file.contains("<int name=\"ScreenSaverSwapVideoTimeout\" value=\"31000\" />"));
        assert!(file.contains("<bool name=\"ScreenSaverVideoMute\" value=\"true\" />"));
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
        settings::set_bool("ScreenSaverVideoMute", false);
    }

    #[test]
    fn batocera_rows_save_and_browse() {
        use super::super::gui_file_browser::GuiFileBrowser;
        let env = Env::new();
        settings::set_string("SubtitleAlignment", "left");
        let videos = tempfile::tempdir().unwrap();
        let dir = videos.path().to_str().unwrap().to_owned();
        settings::set_string("SlideshowScreenSaverVideoDir", &dir);
        let s = GuiVideoScreensaverOptions::new("VIDEO SCREENSAVER");
        let rows = labels(s.menu());
        let at = |l: &str| rows.iter().position(|r| r == l).unwrap();
        let (clock, custom, folder) = (
            at("SHOW DATE TIME"),
            at("USE CUSTOM VIDEOS"),
            at("CUSTOM VIDEO DIRECTORY"),
        );
        window::push_gui(gui_component::make(s));
        window::flush_deferred();

        // (go_to_row moves down from the current row)
        go_to_row(&env, clock);
        env.press(KEY_A);
        go_to_row(&env, custom - clock);
        env.press(KEY_A);
        // the folder row opens the file browser in the folder's parent
        go_to_row(&env, folder - custom);
        env.press(KEY_A);
        assert!(top_is::<GuiFileBrowser>());
        env.press(KEY_B);
        assert!(top_is::<GuiVideoScreensaverOptions>());
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(settings::get_bool("ScreenSaverDateTime"));
        assert!(settings::get_bool("SlideshowScreenSaverCustomVideoSource"));
        assert_eq!(settings::get_string("SlideshowScreenSaverVideoDir"), dir);
        settings::set_bool("ScreenSaverDateTime", false);
        settings::set_bool("SlideshowScreenSaverCustomVideoSource", false);
        settings::set_string("SlideshowScreenSaverVideoDir", "");
    }
}
