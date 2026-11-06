//! Port of `es-app/src/guis/GuiSlideshowScreensaverOptions.{h,cpp}`: the
//! "SLIDESHOW SCREENSAVER" menu.
//!
//! Batocera: the background audio file and the custom media folder are
//! picked with the file browser (`addBrowsablePath`), and its slideshow
//! rows follow ES's (game info, clock, marquee and decoration).

use std::cell::RefCell;
use std::rc::Rc;

use super::gui_file_browser::FileTypes;
use super::gui_screensaver_options::{
    GuiScreensaverOptions, add_date_time_rows, add_marquee_and_decoration_rows, add_setting_switch,
    forward_screensaver_options,
};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent};
use crate::core::locale::tr;
use crate::core::math::{self, Vec2};
use crate::core::power_saver;
use crate::core::resources::font::Alignment;
use crate::core::settings;
use crate::core::utils::string_util;

/// `class GuiSlideshowScreensaverOptions : public GuiScreensaverOptions`.
pub struct GuiSlideshowScreensaverOptions {
    inner: GuiScreensaverOptions,
}

forward_screensaver_options!(GuiSlideshowScreensaverOptions);

impl GuiSlideshowScreensaverOptions {
    /// `GuiSlideshowScreensaverOptions(window, title)`.
    pub fn new(title: &str) -> Self {
        let mut s = Self {
            inner: GuiScreensaverOptions::new(title),
        };

        let row = ComponentListRow::new();

        // media duration (seconds)
        let sss_media_sec = gui_component::make(SliderComponent::new(1.0, 60.0, 1.0, "s"));
        sss_media_sec
            .borrow_mut()
            .set_value((settings::get_int("ScreenSaverSwapMediaTimeout") / 1000) as f32);
        s.add_with_label(&row, tr("SWAP MEDIA AFTER (SECS)"), sss_media_sec.clone());
        s.add_save_func(move || {
            let play_next_timeout = math::round(sss_media_sec.borrow().get_value()) as i32 * 1000;
            settings::set_int("ScreenSaverSwapMediaTimeout", play_next_timeout);
            power_saver::update_timeouts();
        });

        // stretch
        let sss_stretch = gui_component::make(SwitchComponent::new(false));
        sss_stretch
            .borrow_mut()
            .set_state(settings::get_bool("SlideshowScreenSaverStretch"));
        s.add_with_label(&row, tr("STRETCH MEDIA"), sss_stretch.clone());
        s.add_save_func(move || {
            settings::set_bool(
                "SlideshowScreenSaverStretch",
                sss_stretch.borrow().get_state(),
            );
        });

        // background audio file (Batocera: browsed)
        let sss_bg_audio_file = small_text();
        s.add_browsable_path(
            &row,
            tr("BACKGROUND AUDIO"),
            sss_bg_audio_file.clone(),
            &settings::get_string("SlideshowScreenSaverBackgroundAudioFile"),
            FileTypes::FILES,
        );
        s.add_save_func(move || {
            settings::set_string(
                "SlideshowScreenSaverBackgroundAudioFile",
                &sss_bg_audio_file.borrow().get_value(),
            );
        });

        // media source
        let sss_custom_source = gui_component::make(SwitchComponent::new(false));
        sss_custom_source
            .borrow_mut()
            .set_state(settings::get_bool("SlideshowScreenSaverCustomMediaSource"));
        s.add_with_label(&row, tr("USE CUSTOM MEDIA"), sss_custom_source.clone());
        s.add_save_func(move || {
            settings::set_bool(
                "SlideshowScreenSaverCustomMediaSource",
                sss_custom_source.borrow().get_state(),
            );
        });

        // custom media directory (Batocera: browsed)
        let sss_media_dir = small_text();
        s.add_browsable_path(
            &row,
            tr("CUSTOM MEDIA DIR"),
            sss_media_dir.clone(),
            &settings::get_string("SlideshowScreenSaverMediaDir"),
            FileTypes::DIRECTORY,
        );
        s.add_save_func(move || {
            settings::set_string(
                "SlideshowScreenSaverMediaDir",
                &sss_media_dir.borrow().get_value(),
            );
        });

        // recurse custom media directory
        let sss_recurse = gui_component::make(SwitchComponent::new(false));
        sss_recurse
            .borrow_mut()
            .set_state(settings::get_bool("SlideshowScreenSaverRecurse"));
        s.add_with_label(&row, tr("CUSTOM MEDIA DIR RECURSIVE"), sss_recurse.clone());
        s.add_save_func(move || {
            settings::set_bool(
                "SlideshowScreenSaverRecurse",
                sss_recurse.borrow().get_state(),
            );
        });

        // custom image filter
        let sss_image_filter = small_text();
        s.add_editable_text_component(
            &row,
            tr("CUSTOM IMAGE FILTER"),
            sss_image_filter.clone(),
            &settings::get_string("SlideshowScreenSaverImageFilter"),
        );
        s.add_save_func(move || {
            settings::set_string(
                "SlideshowScreenSaverImageFilter",
                &sss_image_filter.borrow().get_value(),
            );
        });

        // custom video filter
        let sss_video_filter = small_text();
        // set y-size >0 on last TextComponent in menu to assure proper fit into available row height
        sss_video_filter.borrow_mut().set_size_v(Vec2::new(
            0.0,
            menu_theme().text_small_font().get_letter_height(),
        ));
        s.add_editable_text_component(
            &row,
            tr("CUSTOM VIDEO FILTER"),
            sss_video_filter.clone(),
            &settings::get_string("SlideshowScreenSaverVideoFilter"),
        );
        s.add_save_func(move || {
            settings::set_string(
                "SlideshowScreenSaverVideoFilter",
                &sss_video_filter.borrow().get_value(),
            );
        });

        // Batocera's slideshow rows
        add_setting_switch(&mut s, tr("SHOW GAME INFO"), "SlideshowScreenSaverGameName");
        add_date_time_rows(&mut s);
        add_marquee_and_decoration_rows(&mut s);

        s
    }

    /// `addWithLabel(row, label, component)` (hides the base class's
    /// `addWithLabel(label, comp)`).
    fn add_with_label(&mut self, row: &ComponentListRow, label: &str, component: ComponentRef) {
        let mut row = row.clone();
        row.elements.clear();

        let lbl = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(label),
            menu_theme().text_font(),
            menu_theme().text_color,
            Alignment::start(),
        ));
        row.add_element(lbl, true, true); // label

        row.add_element(component, false, true);

        self.add_row(&row);
    }
}

/// `std::make_shared<TextComponent>(mWindow, "", Font::get(FONT_SIZE_SMALL), 0x777777FF)`.
/// Batocera: the menu theme's font and color (the same by default).
fn small_text() -> Rc<RefCell<TextComponent>> {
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
        settings::set_int("ScreenSaverSwapMediaTimeout", 10000);
        settings::set_bool("SlideshowScreenSaverRecurse", false);
        settings::set_string("SlideshowScreenSaverImageFilter", ".png,.jpg");
        let s = GuiSlideshowScreensaverOptions::new("SLIDESHOW SCREENSAVER");
        assert_eq!(
            labels(s.menu()),
            [
                "SWAP MEDIA AFTER (SECS)",
                "STRETCH MEDIA",
                "BACKGROUND AUDIO",
                "USE CUSTOM MEDIA",
                "CUSTOM MEDIA DIR",
                "CUSTOM MEDIA DIR RECURSIVE",
                "CUSTOM IMAGE FILTER",
                "CUSTOM VIDEO FILTER",
                "SHOW GAME INFO",
                "SHOW DATE TIME",
                "DATE FORMAT",
                "TIME FORMAT",
                "USE MARQUEE AS GAME INFO",
            ]
        );
        // the editable texts show the settings
        {
            let m = s.menu().borrow();
            let list = m.list().borrow();
            use crate::core::components::i_list::IListComponent;
            let elements = &list.ilist().entries[6].data.elements;
            assert_eq!(elements.len(), 4);
            assert_eq!(elements[1].component.borrow().get_value(), ".png,.jpg");
        }

        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        // 10 -> 9 s
        env.press(KEY_LEFT);
        go_to_row(&env, 5);
        env.press(KEY_A);
        env.press(KEY_B);
        assert_eq!(settings::get_int("ScreenSaverSwapMediaTimeout"), 9000);
        assert!(settings::get_bool("SlideshowScreenSaverRecurse"));
        assert!(
            env.settings_file()
                .contains("<bool name=\"SlideshowScreenSaverRecurse\" value=\"true\" />")
        );
        settings::set_int("ScreenSaverSwapMediaTimeout", 10000);
        settings::set_bool("SlideshowScreenSaverRecurse", false);
    }

    #[test]
    fn paths_are_browsed_and_batocera_rows_saved() {
        use super::super::gui_file_browser::GuiFileBrowser;
        let env = Env::new();
        settings::set_string("SlideshowScreenSaverMediaDir", "");
        window::push_gui(gui_component::make(GuiSlideshowScreensaverOptions::new(
            "SLIDESHOW SCREENSAVER",
        )));
        window::flush_deferred();
        // BACKGROUND AUDIO (row 2) and CUSTOM MEDIA DIR (row 4) open the
        // file browser (go_to_row moves down from the current row)
        for _ in 0..2 {
            go_to_row(&env, 2);
            env.press(KEY_A);
            assert!(top_is::<GuiFileBrowser>());
            env.press(KEY_B);
        }
        // SHOW GAME INFO (row 8), USE MARQUEE AS GAME INFO (row 12)
        go_to_row(&env, 4);
        env.press(KEY_A);
        go_to_row(&env, 4);
        env.press(KEY_A);
        env.press(KEY_B);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert!(!settings::get_bool("SlideshowScreenSaverGameName"));
        assert!(!settings::get_bool("ScreenSaverMarquee"));
        settings::set_bool("SlideshowScreenSaverGameName", true);
        settings::set_bool("ScreenSaverMarquee", true);
    }
}
