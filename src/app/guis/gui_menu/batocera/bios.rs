//! MISSING BIOS CHECK: Batocera's `GuiBios`, re-implemented from its
//! behavior. `batocera-systems`, or on a MiSTer
//! [`mister::bios`](crate::app::mister::bios), lists the systems with a
//! missing (or invalid) BIOS file; the screen shows them in two tabs
//! (the installed systems, all), each system a group, each file a row (an
//! icon, the file, its status and expected MD5). REFRESH (or START) runs
//! the script again.
//!
//! Built on ES's menu ([`GuiSettings`] with tabs) in Batocera's window:
//! `max(the screen height, 65 % of its width)` wide, 87.5 % of the screen
//! high, centered; the whole screen with full-screen menus.
//!
//! Cost: nothing until opened. Opening runs `batocera-systems` once (a
//! Python script hashing the BIOS files: about a second on a Pi 4), or on a
//! MiSTer looks for a few files per system, behind
//! a "PLEASE WAIT" popup, on the shared background worker.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use super::super::super::gui_loading::{GuiLoading, GuiLoadingHandler};
use super::super::super::gui_settings::{self, GuiSettings};
use crate::app::api_system::{self, BiosFile, BiosSystem};
use crate::app::file_data::FileType;
use crate::app::mister;
use crate::app::mister::bios::{self, Query};
use crate::app::mister::game_drives::Layout;
use crate::app::system_data;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::{menu_theme, screen_full_screen_menus};
use crate::core::components::multi_line_menu_entry::MultiLineMenuEntry;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, BasicComponent, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig, button_back};
use crate::core::locale::{self, tr};
use crate::core::math::Vec2;
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::utils::string_util;
use crate::core::window;

/// `INVALID_ICON` (``).
const INVALID_ICON: &str = "\u{F071}";
/// `MISSING_ICON` (``).
const MISSING_ICON: &str = "\u{F127}";

/// What lists the missing files, for the background worker. On a MiSTer,
/// the games' kinds and folders are gathered here, on the GUI thread.
fn source() -> impl FnOnce(&dyn GuiLoadingHandler) -> Vec<BiosSystem> + Send + 'static {
    let queries = mister::framebuffer::is_mister().then(mister_queries);
    move |_| match queries {
        Some(queries) => mister_missing(&Layout::current(), &queries),
        None => api_system::get_bios_informations(""),
    }
}

/// The systems to check on a MiSTer: those shown, with their games, then
/// the others of the table.
pub(super) fn mister_queries() -> Vec<Query> {
    let mut queries = Vec::new();
    for system in system_data::system_vector() {
        let Some(spec) = &system.get_system_env_data().mister else {
            continue;
        };
        if bios::knows(&spec.system) {
            let games = system
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false);
            let paths: Vec<PathBuf> = games.iter().map(|g| g.get_path().into()).collect();
            queries.push(Query::library(spec, paths.iter().map(PathBuf::as_path)));
        }
    }
    for system in bios::systems() {
        if !queries.iter().any(|q| q.system == system) {
            queries.push(Query {
                system: system.to_owned(),
                extensions: Some(BTreeSet::new()),
                ..Query::default()
            });
        }
    }
    queries
}

/// The missing files of `queries`, as `batocera-systems` lists them.
pub(super) fn mister_missing(layout: &Layout, queries: &[Query]) -> Vec<BiosSystem> {
    queries
        .iter()
        .map(|q| BiosSystem {
            name: q.system.clone(),
            bios: bios::missing(layout, q)
                .into_iter()
                .map(|m| BiosFile {
                    status: "MISSING".to_owned(),
                    md5: String::new(),
                    path: m.to_string(),
                })
                .collect(),
        })
        .filter(|s| !s.bios.is_empty())
        .collect()
}

/// `GuiBios::show`: `batocera-systems` behind "PLEASE WAIT", then "NO
/// MISSING BIOS FILES" or the screen.
pub(in super::super) fn show() {
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        source(),
        Some(Box::new(|bios: Vec<BiosSystem>| {
            if bios.is_empty() {
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    tr("NO MISSING BIOS FILES"),
                    tr("OK"),
                    None,
                    "",
                    None,
                    "",
                    None,
                )));
            } else {
                window::push_gui(gui_component::make(GuiBios::new(bios)));
            }
        })),
    )));
}

/// The screen's list: its BIOS files and its menu.
struct BiosList {
    menu: Weak<RefCell<MenuComponent>>,
    bios: RefCell<Vec<BiosSystem>>,
}

impl BiosList {
    /// `loadList`: the systems of the tab (the installed ones, or all),
    /// each a group of its files.
    fn load_list(&self) {
        let Some(menu) = self.menu.upgrade() else {
            return;
        };
        let Ok(mut menu) = menu.try_borrow_mut() else {
            // called while the menu handles an event: right after it
            let menu = self.menu.clone();
            let bios = self.bios.borrow().clone();
            window::defer(move || {
                BiosList {
                    menu,
                    bios: RefCell::new(bios),
                }
                .load_list();
            });
            return;
        };
        let theme = menu_theme();
        let all = menu.get_tab_index() == 1;
        menu.clear();

        let bios = self.bios.borrow();
        if bios.is_empty() {
            let mut row = ComponentListRow::new();
            let mut text = TextComponent::with_text(
                tr("NO MISSING BIOS"),
                theme.text_font(),
                theme.text_color,
                Alignment::Left,
            );
            if locale::is_rtl() {
                text.set_horizontal_alignment(Alignment::Right);
            }
            row.add_element(gui_component::make(text), true, true);
            menu.add_row_ex(&row, false, false, "");
        }

        let systems = system_data::system_vector();
        for system_bios in bios.iter() {
            let mut name = proper(&system_bios.name);
            let known = systems
                .iter()
                .rev()
                .find(|s| s.get_name() == system_bios.name);
            match known {
                Some(system) => name = system.get_full_name().to_owned(),
                None if !all => continue,
                None => {}
            }

            menu.add_group(&name, true, false);

            for bios_file in &system_bios.bios {
                let mut row = ComponentListRow::new();

                let font = theme.text_font();
                let mut icon = TextComponent::with_text(
                    if bios_file.status == "INVALID" {
                        INVALID_ICON
                    } else {
                        MISSING_ICON
                    },
                    font.clone(),
                    theme.text_color,
                    Alignment::Left,
                );
                icon.set_size(font.get_letter_height() * 1.5, 0.0);
                row.add_element(gui_component::make(icon), false, true);

                let mut spacer = BasicComponent::default();
                spacer.set_size(14.0, 0.0);
                row.add_element(gui_component::make(spacer), false, true);

                let line = MultiLineMenuEntry::new(&bios_file.path, &status_text(bios_file), false);
                row.add_element(gui_component::make(line), true, true);

                menu.add_row_ex(&row, false, false, "");
            }
        }

        menu.update_size();
    }
}

/// A file's status line: the translated status, then its MD5 unless `-`.
pub(super) fn status_text(file: &api_system::BiosFile) -> String {
    let mut status = tr(&file.status).to_owned();
    if !(file.md5.is_empty() || file.md5 == "-") {
        status += " - MD5: ";
        status += &file.md5;
    }
    status
}

/// `Utils::String::proper`: the first letter in capitals, the rest in
/// lower case.
fn proper(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            string_util::to_upper(&first.to_string()) + &string_util::to_lower(chars.as_str())
        }
    }
}

/// The window's size (`centerWindow`): the screen with full-screen menus,
/// else `max(screen height, 65 % of the width)` by 87.5 % of the height.
fn window_size() -> Vec2 {
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    if screen_full_screen_menus() {
        Vec2::new(sw, sh)
    } else {
        Vec2::new(sh.max((sw * 0.65).trunc()), sh * 0.875)
    }
}

/// `class GuiBios`.
pub(in super::super) struct GuiBios {
    settings: GuiSettings,
    list: Rc<BiosList>,
}

impl GuiBios {
    fn new(bios: Vec<BiosSystem>) -> Self {
        let mut settings = GuiSettings::new_tabbed(tr("MISSING BIOS CHECK"));
        settings.add_tab(tr("Installed systems"), "0", true);
        settings.add_tab(tr("All"), "1", false);
        // START refreshes (see `input`)
        settings.set_close_button("");

        let list = Rc::new(BiosList {
            menu: Rc::downgrade(settings.menu()),
            bios: RefCell::new(bios),
        });

        // the buttons: REFRESH, BACK
        let id = settings.id();
        {
            let mut menu = settings.menu().borrow_mut();
            menu.clear_buttons();
            let weak = Rc::downgrade(&list);
            menu.add_button(tr("REFRESH"), tr("refresh"), move || {
                if let Some(list) = weak.upgrade() {
                    refresh(&list);
                }
            });
            menu.add_button(tr("BACK"), tr("BACK"), move || gui_settings::delete_gui(id));

            // centerWindow
            menu.set_fixed_size(Some(window_size()));
            let size = menu.get_size();
            menu.set_position(
                (renderer::get_screen_width() as f32 - size.x) / 2.0,
                (renderer::get_screen_height() as f32 - size.y) / 2.0,
                0.0,
            );
        }

        let tabs = list.clone();
        settings.set_on_tab_index_changed(move || tabs.load_list());
        list.load_list();

        Self { settings, list }
    }

    /// The menu (tests).
    #[cfg(test)]
    pub(super) fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        self.settings.menu()
    }
}

/// `refresh`: `batocera-systems` again behind "PLEASE WAIT", then the
/// list rebuilt.
fn refresh(list: &Rc<BiosList>) {
    let weak = Rc::downgrade(list);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        source(),
        Some(Box::new(move |bios: Vec<BiosSystem>| {
            if let Some(list) = weak.upgrade() {
                *list.bios.borrow_mut() = bios;
                list.load_list();
            }
        })),
    )));
}

impl GuiComponent for GuiBios {
    fn base(&self) -> &GuiComponentBase {
        GuiComponent::base(&self.settings)
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        GuiComponent::base_mut(&mut self.settings)
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to("start", input) && input.value != 0 {
            refresh(&self.list);
            return true;
        }
        self.settings.input(config, input)
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            (button_back().to_owned(), tr("BACK").to_owned()),
            ("start".to_owned(), tr("REFRESH").to_owned()),
        ]
    }
}
