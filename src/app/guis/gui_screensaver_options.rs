//! Port of `es-app/src/guis/GuiScreensaverOptions.{h,cpp}`.
//!
//! This is just a really simple template for a GUI that calls some save
//! functions when closed (the base of the screensaver menus). ES's class
//! is a copy of `GuiSettings`: here it wraps a
//! [`GuiSettings`](super::gui_settings::GuiSettings), whose code covers
//! ES's constructor, destructor, `save`, `addRow`, `addWithLabel`,
//! `addSaveFunc`, `input`, `getHelpPrompts` and `getHelpStyle`.
//!
//! The subclasses (`GuiGeneralScreensaverOptions`, ...) wrap this struct
//! and dereference to it, like the inherited members.

use std::rc::Rc;

use super::gui_settings::GuiSettings;
use crate::app::guis::gui_file_browser::{FileTypes, GuiFileBrowser, OkCallback};
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_theme::menu_text;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentRef, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{n_, tr};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::settings;
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// `class GuiScreensaverOptions`: ES's class repeats `GuiSettings`'
/// (the same menu, BACK button, B and START handling, help and
/// destructor), so it wraps one and dereferences to it (`new`, `save`,
/// `addRow`, `addWithLabel`, `addSaveFunc`, `mMenu`). ES quirk kept: the
/// destructor calls this class's `save()`, never a subclass override
/// (`GuiVideoScreensaverOptions::save`): it runs the save functions only,
/// as `GuiSettings`' does.
pub struct GuiScreensaverOptions {
    settings: GuiSettings,
}

impl std::ops::Deref for GuiScreensaverOptions {
    type Target = GuiSettings;
    fn deref(&self) -> &GuiSettings {
        &self.settings
    }
}

impl std::ops::DerefMut for GuiScreensaverOptions {
    fn deref_mut(&mut self) -> &mut GuiSettings {
        &mut self.settings
    }
}

impl GuiScreensaverOptions {
    /// `GuiScreensaverOptions(window, title)`.
    pub fn new(title: &str) -> Self {
        Self {
            settings: GuiSettings::new(title),
        }
    }

    /// `addEditableTextComponent(row, label, ed, value)`.
    pub fn add_editable_text_component(
        &mut self,
        row: &ComponentListRow,
        label: &str,
        ed: ComponentRef,
        value: &str,
    ) {
        let mut row = row.clone();
        row.elements.clear();

        let lbl = menu_text(&string_util::to_upper(label), Alignment::start());
        let letter_height = lbl
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        row.add_element(lbl, true, true); // label

        row.add_element(ed.clone(), true, true);

        let spacer = gui_component::make(BasicComponent::default());
        spacer
            .borrow_mut()
            .set_size(renderer::get_screen_width() as f32 * 0.005, 0.0);
        row.add_element(spacer, false, true);

        let bracket = gui_component::make(ImageComponent::new());
        {
            let mut b = bracket.borrow_mut();
            b.set_image(":/arrow.svg", false);
            b.set_resize(0.0, letter_height);
        }
        row.add_element(bracket, false, true);

        // ok callback (apply new value to ed)
        let update_val = {
            let ed = ed.clone();
            Rc::new(move |new_val: &str| ed.borrow_mut().set_value(new_val))
        };
        let label = label.to_owned();
        let ed_for_popup = ed.clone();
        row.make_accept_input_handler(move || {
            let value = ed_for_popup.borrow().get_value();
            window::push_gui(gui_component::make(GuiTextEditPopup::new(
                &label,
                &value,
                update_val.clone(),
                false,
            )));
        });
        self.add_row(&row);
        ed.borrow_mut().set_value(value);
    }

    /// Batocera's `addBrowsablePath(label, value)`: a row like
    /// [`Self::add_editable_text_component`]'s whose A opens the file
    /// browser (`types`) in the folder of the value, instead of a text
    /// entry.
    pub fn add_browsable_path(
        &mut self,
        row: &ComponentListRow,
        label: &str,
        ed: ComponentRef,
        value: &str,
        types: FileTypes,
    ) {
        let mut row = row.clone();
        row.elements.clear();

        let lbl = menu_text(&string_util::to_upper(label), Alignment::start());
        let letter_height = lbl
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        row.add_element(lbl, true, true); // label

        row.add_element(ed.clone(), true, true);

        let spacer = gui_component::make(BasicComponent::default());
        spacer
            .borrow_mut()
            .set_size(renderer::get_screen_width() as f32 * 0.005, 0.0);
        row.add_element(spacer, false, true);

        let bracket = gui_component::make(ImageComponent::new());
        {
            let mut b = bracket.borrow_mut();
            b.set_image(":/arrow.svg", false);
            b.set_resize(0.0, letter_height);
        }
        row.add_element(bracket, false, true);

        // ok callback (apply new value to ed)
        let update_val: OkCallback = {
            let ed = ed.clone();
            Rc::new(move |new_val: &str| ed.borrow_mut().set_value(new_val))
        };
        let label = label.to_owned();
        let ed_for_browser = ed.clone();
        row.make_accept_input_handler(move || {
            let value = ed_for_browser.borrow().get_value();
            let parent = file_system_util::get_parent(&value);
            window::push_gui(gui_component::make(GuiFileBrowser::new(
                &parent,
                &value,
                types,
                Some(update_val.clone()),
                &label,
            )));
        });
        self.add_row(&row);
        ed.borrow_mut().set_value(value);
    }
}

impl GuiComponent for GuiScreensaverOptions {
    fn base(&self) -> &GuiComponentBase {
        self.settings.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.settings.base_mut()
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.settings.input(config, input)
    }
    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }
    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.settings.get_help_prompts()
    }
}

// ---------------------------------------------------------------------------
// Batocera's screensaver rows (`GuiGeneralScreensaverOptions.cpp`), added to
// ES's video and slideshow menus.

/// A switch bound to the bool setting `key`, saved with the menu.
pub(crate) fn add_setting_switch(s: &mut GuiScreensaverOptions, label: &str, key: &'static str) {
    let switch = gui_component::make(SwitchComponent::new(false));
    switch.borrow_mut().set_state(settings::get_bool(key));
    s.add_with_label(label, switch.clone());
    s.add_save_func(move || settings::set_bool(key, switch.borrow().get_state()));
}

/// An option list of `values` bound to the string setting `key` (the first
/// value selected when the setting holds another), saved with the menu;
/// each value is shown translated (`n_`-marked by the caller).
pub(crate) fn add_setting_options(
    s: &mut GuiScreensaverOptions,
    label: &str,
    key: &'static str,
    values: &[&str],
) {
    let list = OptionListComponent::<String>::new(label, false);
    let current = settings::get_string(key);
    let known = values.contains(&current.as_str());
    for (i, value) in values.iter().enumerate() {
        list.borrow_mut().add(
            tr(value),
            (*value).to_owned(),
            *value == current || (!known && i == 0),
        );
    }
    s.add_with_label(label, list.clone());
    s.add_save_func(move || settings::set_string(key, &list.borrow().get_selected()));
}

/// SHOW DATE TIME, DATE FORMAT, TIME FORMAT (Batocera shows the formats
/// only while the clock is on, rebuilding the menu; here they are always
/// listed, like ES's custom media rows).
pub(crate) fn add_date_time_rows(s: &mut GuiScreensaverOptions) {
    add_setting_switch(s, tr("SHOW DATE TIME"), "ScreenSaverDateTime");
    add_setting_options(
        s,
        tr("DATE FORMAT"),
        "ScreenSaverDateFormat",
        &["%Y-%m-%d", "%d-%m-%Y", "%A, %B %d", "%b %d, %Y"],
    );
    add_setting_options(
        s,
        tr("TIME FORMAT"),
        "ScreenSaverTimeFormat",
        &["%H:%M:%S", "%I:%M %p", "%p %I:%M"],
    );
}

/// USE MARQUEE AS GAME INFO, then DECORATION SET USED when a decoration
/// folder exists (Batocera: when its decorations script is there).
pub(crate) fn add_marquee_and_decoration_rows(s: &mut GuiScreensaverOptions) {
    add_setting_switch(s, tr("USE MARQUEE AS GAME INFO"), "ScreenSaverMarquee");
    if crate::app::system_screen_saver::has_decoration_folders() {
        add_setting_options(
            s,
            tr("DECORATION SET USED"),
            "ScreenSaverDecorations",
            &[n_("none"), n_("systems"), n_("random")],
        );
    }
}

/// Implements `GuiComponent` for a subclass of `GuiScreensaverOptions`
/// holding it in its `inner` field (ES's inherited virtual methods).
macro_rules! forward_screensaver_options {
    ($t:ty) => {
        impl std::ops::Deref for $t {
            type Target = $crate::app::guis::gui_screensaver_options::GuiScreensaverOptions;
            fn deref(&self) -> &Self::Target {
                &self.inner
            }
        }

        impl std::ops::DerefMut for $t {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.inner
            }
        }

        impl $crate::core::gui_component::GuiComponent for $t {
            fn base(&self) -> &$crate::core::gui_component::GuiComponentBase {
                self.inner.base()
            }
            fn base_mut(&mut self) -> &mut $crate::core::gui_component::GuiComponentBase {
                self.inner.base_mut()
            }
            fn input(
                &mut self,
                config: &$crate::core::input_config::InputConfig,
                input: $crate::core::input_config::Input,
            ) -> bool {
                self.inner.input(config, input)
            }
            fn get_help_style(&mut self) -> $crate::core::help_style::HelpStyle {
                self.inner.get_help_style()
            }
            fn get_help_prompts(&mut self) -> Vec<$crate::core::help_prompt::HelpPrompt> {
                self.inner.get_help_prompts()
            }
        }
    };
}
pub(crate) use forward_screensaver_options;

#[cfg(test)]
mod tests {
    use super::super::gui_settings::test_util::*;
    use super::*;
    use crate::core::components::i_list::IListComponent;
    use crate::core::components::text_component::TextComponent;
    use crate::core::settings;

    #[test]
    fn editable_text_row_edits_through_a_popup() {
        let env = Env::new();
        let mut s = GuiScreensaverOptions::new("editable");
        assert_eq!(s.menu().borrow().title().borrow().text(), "EDITABLE");
        let ed = gui_component::make(TextComponent::new());
        let ed_ref: ComponentRef = ed.clone();
        s.add_editable_text_component(&ComponentListRow::new(), "my value", ed_ref, "first");
        let ed_save = ed.clone();
        s.add_save_func(move || settings::set_string("ThemeSet", &ed_save.borrow().get_value()));
        let menu = s.menu().clone();
        assert_eq!(labels(&menu), ["MY VALUE"]);
        {
            let m = menu.borrow();
            let list = m.list().borrow();
            assert_eq!(list.ilist().entries[0].data.elements.len(), 4);
        }
        assert_eq!(ed.borrow().text(), "first");

        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        env.press(KEY_A);
        assert!(top_is::<GuiTextEditPopup>());
        with_top(|p: &GuiTextEditPopup| assert_eq!(p.text().borrow().get_value(), "first"));
        // the on-screen keyboard: A starts editing, RETURN stops
        env.press(KEY_A);
        window::text_input("X");
        env.press(KEY_A);
        // its OK key (down to the keys, then the right column's second
        // row)
        env.press(KEY_DOWN);
        env.press(KEY_LEFT);
        env.press(KEY_DOWN);
        env.press(KEY_A);
        assert!(top_is::<GuiScreensaverOptions>());
        assert_eq!(ed.borrow().text(), "firstX");

        // B saves
        env.press(KEY_B);
        assert_eq!(settings::get_string("ThemeSet"), "firstX");
        assert_eq!(window::get_gui_stack_size(), 1);
        settings::set_string("ThemeSet", "");
    }

    #[test]
    fn start_closes_everything_and_saves() {
        let env = Env::new();
        let calls = Rc::new(std::cell::Cell::new(0));
        let mut s = GuiScreensaverOptions::new("start");
        let c = calls.clone();
        s.add_save_func(move || c.set(c.get() + 1));
        let prompts = s.get_help_prompts();
        assert_eq!(
            &prompts[prompts.len() - 2..],
            [
                ("b".to_owned(), "back".to_owned()),
                ("start".to_owned(), "close".to_owned())
            ]
        );
        window::push_gui(gui_component::make(GuiScreensaverOptions::new("below")));
        window::push_gui(gui_component::make(s));
        window::flush_deferred();
        env.press(KEY_START);
        assert_eq!(calls.get(), 1);
        assert_eq!(window::get_gui_stack_size(), 1);
    }
}
