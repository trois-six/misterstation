//! Port of `es-app/src/guis/GuiGeneralScreensaverOptions.{h,cpp}`: the
//! "SCREENSAVER SETTINGS" menu, with Batocera's STOP MUSIC ON SCREENSAVER
//! after the screensaver type (when the background music is on).

use std::rc::Rc;

use super::gui_screensaver_options::{
    GuiScreensaverOptions, add_setting_switch, forward_screensaver_options,
};
use super::gui_slideshow_screensaver_options::GuiSlideshowScreensaverOptions;
use super::gui_video_screensaver_options::GuiVideoScreensaverOptions;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::make_arrow;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, n_, tr};
use crate::core::math;
use crate::core::power_saver;
use crate::core::resources::font::Alignment;
use crate::core::settings::{self, ONE_MINUTE_IN_MS};
use crate::core::window;

/// `class GuiGeneralScreensaverOptions : public GuiScreensaverOptions`.
pub struct GuiGeneralScreensaverOptions {
    inner: GuiScreensaverOptions,
}

forward_screensaver_options!(GuiGeneralScreensaverOptions);

impl GuiGeneralScreensaverOptions {
    /// `GuiGeneralScreensaverOptions(window, title)`.
    pub fn new(title: &str) -> Self {
        let mut s = Self {
            inner: GuiScreensaverOptions::new(title),
        };

        // screensaver time
        let screensaver_time = gui_component::make(SliderComponent::new(0.0, 30.0, 1.0, "m"));
        screensaver_time
            .borrow_mut()
            .set_value((settings::get_int("ScreenSaverTime") / ONE_MINUTE_IN_MS) as f32);
        s.add_with_label(tr("SCREENSAVER AFTER"), screensaver_time.clone());
        {
            let screensaver_time = screensaver_time.clone();
            s.add_save_func(move || {
                settings::set_int(
                    "ScreenSaverTime",
                    math::round(screensaver_time.borrow().get_value()) as i32 * ONE_MINUTE_IN_MS,
                );
                power_saver::update_timeouts();
            });
        }

        // Allow ScreenSaver Controls - ScreenSaverControls
        let ss_controls = gui_component::make(SwitchComponent::new(false));
        ss_controls
            .borrow_mut()
            .set_state(settings::get_bool("ScreenSaverControls"));
        s.add_with_label(tr("SCREENSAVER CONTROLS"), ss_controls.clone());
        s.add_save_func(move || {
            settings::set_bool("ScreenSaverControls", ss_controls.borrow().get_state());
        });

        // screensaver behavior
        let screensaver_behavior =
            OptionListComponent::<String>::new(tr("SCREENSAVER BEHAVIOR"), false);
        let screensavers = [n_("dim"), n_("black"), n_("random video"), n_("slideshow")];
        for it in screensavers {
            // Batocera: the behavior's name translated, the setting ES's value
            screensaver_behavior.borrow_mut().add(
                tr(it),
                it.to_owned(),
                settings::get_string("ScreenSaverBehavior") == it,
            );
        }
        s.add_with_label(tr("SCREENSAVER BEHAVIOR"), screensaver_behavior.clone());
        s.add_save_func(move || {
            let selected = screensaver_behavior.borrow().get_selected();
            if settings::get_string("ScreenSaverBehavior") != "random video"
                && selected == "random video"
            {
                // if before it wasn't risky but now there's a risk of problems, show warning
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    tr("The \"Random Video\" screensaver shows videos from your gamelist.\n\nIf you do not have videos, or if in several consecutive attempts the games it selects don't have videos it will default to black.\n\nMore options in the \"UI Settings\" > \"Video Screensaver\" menu."),
                    tr("OK"),
                    Some(Rc::new(|| {})),
                    "",
                    None,
                    "",
                    None,
                )));
            }
            settings::set_string("ScreenSaverBehavior", &selected);
            power_saver::update_timeouts();
        });

        // Batocera: screensaver stops music
        if settings::get_bool("audio.bgmusic") {
            add_setting_switch(
                &mut s,
                tr("STOP MUSIC ON SCREENSAVER"),
                "StopMusicOnScreenSaver",
            );
        }

        let mut row = ComponentListRow::new();

        // show filtered menu
        row.elements.clear();
        row.add_element(medium_text(tr("VIDEO SCREENSAVER SETTINGS")), true, true);
        row.add_element(make_arrow(), false, true);
        row.make_accept_input_handler(Self::open_video_screensaver_options);
        s.add_row(&row);

        row.elements.clear();
        row.add_element(
            medium_text(tr("SLIDESHOW SCREENSAVER SETTINGS")),
            true,
            true,
        );
        row.add_element(make_arrow(), false, true);
        row.make_accept_input_handler(Self::open_slideshow_screensaver_options);
        s.add_row(&row);

        // system sleep time
        let stepw: f32 = 5.0;
        let max: f32 = 120.0;
        let system_sleep_time = gui_component::make(SliderComponent::new(0.0, max, stepw, "m"));
        system_sleep_time
            .borrow_mut()
            .set_value((settings::get_int("SystemSleepTime") / ONE_MINUTE_IN_MS) as f32);
        s.add_with_label(tr("SYSTEM SLEEP AFTER"), system_sleep_time.clone());
        s.add_save_func(move || {
            let screensaver_value = screensaver_time.borrow().get_value();
            let sleep_value = system_sleep_time.borrow().get_value();
            if screensaver_value > sleep_value && sleep_value > 0.0 {
                let steps = (1 + (screensaver_value / stepw) as i32).min((max / stepw) as i32);
                let adj_system_sleep_time = (steps as f32 * stepw) as i32;
                system_sleep_time
                    .borrow_mut()
                    .set_value(adj_system_sleep_time as f32);
                let mut msg = String::new();
                if !settings::get_bool("SystemSleepTimeHintDisplayed") {
                    msg += tr("One time note: Enabling the system sleep time will trigger user-defined scripts.");
                    msg += tr("\nPlease see Retropie/Emulationstation Wiki on events for details.");
                    settings::set_bool("SystemSleepTimeHintDisplayed", true);
                }
                if !msg.is_empty() {
                    msg += "\n\n";
                }
                msg += tr("The system sleep delay is enabled, but is less than or equal to the screen saver start delay.");
                msg += &locale::fmt(
                    tr("\n\nAdjusted system sleep time to {} minutes."),
                    &[&adj_system_sleep_time],
                );
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    &msg,
                    tr("OK"),
                    Some(Rc::new(|| {})),
                    "",
                    None,
                    "",
                    None,
                )));
            }
            settings::set_int(
                "SystemSleepTime",
                math::round(system_sleep_time.borrow().get_value()) as i32 * ONE_MINUTE_IN_MS,
            );
        });

        s
    }

    /// `openVideoScreensaverOptions`.
    fn open_video_screensaver_options() {
        window::push_gui(gui_component::make(GuiVideoScreensaverOptions::new(tr(
            "VIDEO SCREENSAVER",
        ))));
    }

    /// `openSlideshowScreensaverOptions`.
    fn open_slideshow_screensaver_options() {
        window::push_gui(gui_component::make(GuiSlideshowScreensaverOptions::new(
            tr("SLIDESHOW SCREENSAVER"),
        )));
    }
}

/// `std::make_shared<TextComponent>(mWindow, text, Font::get(FONT_SIZE_MEDIUM), 0x777777FF)`.
/// Batocera: the menu theme's font and color (the same by default).
fn medium_text(text: &str) -> Rc<std::cell::RefCell<TextComponent>> {
    gui_component::make(TextComponent::with_text(
        text,
        menu_theme().text_font(),
        menu_theme().text_color,
        Alignment::start(),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::gui_settings::test_util::*;
    use super::*;
    use crate::core::components::slider_component::SliderComponent;

    fn set_defaults() {
        settings::set_int("ScreenSaverTime", 5 * ONE_MINUTE_IN_MS);
        settings::set_bool("ScreenSaverControls", true);
        settings::set_string("ScreenSaverBehavior", "dim");
        settings::set_int("SystemSleepTime", 0);
        settings::set_bool("SystemSleepTimeHintDisplayed", false);
        // ES's _OMX_ default (not in settings.rs yet), read by the video menu
        settings::set_string("SubtitleAlignment", "left");
    }

    fn slider_value(s: &GuiGeneralScreensaverOptions, i: usize) -> f32 {
        let c = row_component(s.menu(), i);
        let c = c.borrow();
        c.as_any()
            .downcast_ref::<SliderComponent>()
            .unwrap()
            .get_value()
    }

    #[test]
    fn rows() {
        let _env = Env::new();
        set_defaults();
        let s = GuiGeneralScreensaverOptions::new("SCREENSAVER SETTINGS");
        assert_eq!(
            labels(s.menu()),
            [
                "SCREENSAVER AFTER",
                "SCREENSAVER CONTROLS",
                "SCREENSAVER BEHAVIOR",
                "STOP MUSIC ON SCREENSAVER",
                "VIDEO SCREENSAVER SETTINGS",
                "SLIDESHOW SCREENSAVER SETTINGS",
                "SYSTEM SLEEP AFTER",
            ]
        );
        assert!(switch_state(s.menu(), 3));
        assert_eq!(slider_value(&s, 0), 5.0);
        assert!(switch_state(s.menu(), 1));
        assert_eq!(
            options::<String>(s.menu(), 2),
            (
                vec![
                    "dim".to_owned(),
                    "black".to_owned(),
                    "random video".to_owned(),
                    "slideshow".to_owned()
                ],
                vec!["dim".to_owned()]
            )
        );
        assert_eq!(slider_value(&s, 6), 0.0);

        // no background music: no STOP MUSIC row
        settings::set_bool("audio.bgmusic", false);
        let s = GuiGeneralScreensaverOptions::new("SCREENSAVER SETTINGS");
        assert_eq!(labels(s.menu())[3], "VIDEO SCREENSAVER SETTINGS");
        settings::set_bool("audio.bgmusic", true);
    }

    #[test]
    fn stop_music_is_saved() {
        let env = Env::new();
        set_defaults();
        window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new("SS")));
        window::flush_deferred();
        go_to_row(&env, 3);
        env.press(KEY_A);
        env.press(KEY_B);
        assert!(!settings::get_bool("StopMusicOnScreenSaver"));
        assert!(
            env.settings_file()
                .contains("<bool name=\"StopMusicOnScreenSaver\" value=\"false\" />")
        );
        settings::set_bool("StopMusicOnScreenSaver", true);
    }

    #[test]
    fn random_video_warns_and_saves() {
        let env = Env::new();
        set_defaults();
        window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new("SS")));
        window::flush_deferred();
        // SCREENSAVER BEHAVIOR: dim -> black -> random video
        go_to_row(&env, 2);
        env.press(KEY_RIGHT);
        env.press(KEY_RIGHT);
        env.press(KEY_B);
        assert!(top_is::<GuiMsgBox>());
        with_top(|m: &GuiMsgBox| {
            assert!(
                m.msg()
                    .borrow()
                    .text()
                    .starts_with("The \"Random Video\" screensaver")
            );
        });
        assert_eq!(settings::get_string("ScreenSaverBehavior"), "random video");
        assert!(
            env.settings_file()
                .contains("<string name=\"ScreenSaverBehavior\" value=\"random video\" />")
        );
        env.press(KEY_A);
        assert_eq!(window::get_gui_stack_size(), 1);
        set_defaults();
    }

    #[test]
    fn system_sleep_is_adjusted_above_the_screensaver_delay() {
        let env = Env::new();
        set_defaults();
        settings::set_int("SystemSleepTime", 5 * ONE_MINUTE_IN_MS);
        settings::set_int("ScreenSaverTime", 7 * ONE_MINUTE_IN_MS);
        window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new("SS")));
        window::flush_deferred();
        env.press(KEY_B);
        assert!(top_is::<GuiMsgBox>());
        with_top(|m: &GuiMsgBox| {
            assert_eq!(
                m.msg().borrow().text(),
                "One time note: Enabling the system sleep time will trigger user-defined scripts.\nPlease see Retropie/Emulationstation Wiki on events for details.\n\nThe system sleep delay is enabled, but is less than or equal to the screen saver start delay.\n\nAdjusted system sleep time to 10 minutes."
            );
        });
        assert_eq!(settings::get_int("SystemSleepTime"), 10 * ONE_MINUTE_IN_MS);
        assert!(settings::get_bool("SystemSleepTimeHintDisplayed"));
        env.press(KEY_A);

        // the hint is only shown once
        settings::set_int("SystemSleepTime", 5 * ONE_MINUTE_IN_MS);
        window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new("SS")));
        window::flush_deferred();
        env.press(KEY_B);
        with_top(|m: &GuiMsgBox| {
            assert!(
                m.msg()
                    .borrow()
                    .text()
                    .starts_with("The system sleep delay")
            );
        });
        env.press(KEY_A);
        set_defaults();
    }

    #[test]
    fn opens_the_video_and_slideshow_menus() {
        let env = Env::new();
        set_defaults();
        window::push_gui(gui_component::make(GuiGeneralScreensaverOptions::new("SS")));
        window::flush_deferred();
        go_to_row(&env, 4);
        env.press(KEY_A);
        assert!(top_is::<GuiVideoScreensaverOptions>());
        with_top(|v: &GuiVideoScreensaverOptions| {
            assert_eq!(
                v.menu().borrow().title().borrow().text(),
                "VIDEO SCREENSAVER"
            );
        });
        env.press(KEY_B);
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert!(top_is::<GuiSlideshowScreensaverOptions>());
        with_top(|v: &GuiSlideshowScreensaverOptions| {
            assert_eq!(
                v.menu().borrow().title().borrow().text(),
                "SLIDESHOW SCREENSAVER"
            );
        });
        let mut prompts = top().borrow_mut().get_help_prompts();
        assert_eq!(
            prompts.pop(),
            Some(("start".to_owned(), "close".to_owned()))
        );
        env.press(KEY_START);
        assert_eq!(window::get_gui_stack_size(), 1);
        set_defaults();
    }

    /// A `batocera` menu theme: the rows take the menu theme's text font
    /// and color (ES's hard-coded ones with RetroPie themes), and the menu
    /// fills a small screen, centered.
    #[test]
    fn batocera_menu_theme_styles_the_rows() {
        use crate::core::components::i_list::IListComponent;
        use crate::core::components::test_util::use_blur_menu_theme;
        use crate::core::gui_component::GuiComponent;
        let _env = Env::new();
        set_defaults();
        let label = |s: &GuiGeneralScreensaverOptions| {
            let menu = s.menu().borrow();
            let list = menu.list().borrow();
            let c = list.ilist().entries[0].data.elements[0].component.clone();
            let c = c.borrow();
            let t = c.as_any().downcast_ref::<TextComponent>().unwrap();
            (t.get_color(), t.get_font().unwrap())
        };
        use_blur_menu_theme(true);
        let s = GuiGeneralScreensaverOptions::new("SS");
        let (color, font) = label(&s);
        assert_eq!(color, 0x969696FF);
        assert!(Rc::ptr_eq(
            &font,
            &crate::core::components::menu_theme::menu_theme().text_font()
        ));
        settings::set_string("FullScreenMenu", "true");
        let s = GuiGeneralScreensaverOptions::new("SS");
        assert_eq!(s.menu().borrow().get_position().y, 0.0);
        assert_eq!(s.menu().borrow().get_size().y, 720.0);
        settings::set_string("FullScreenMenu", "");

        use_blur_menu_theme(false);
        let s = GuiGeneralScreensaverOptions::new("SS");
        assert_eq!(label(&s).0, 0x777777FF);
        assert_eq!(s.menu().borrow().get_position().y, 720.0 * 0.15);
    }
}
