//! PAD TO KEYBOARD CONFIGURATION (Batocera's `GuiKeyMappingEditor`,
//! `es-app/src/guis/GuiKeyMappingEditor.{h,cpp}`), re-implemented from its
//! behavior for a Batocera installation (not in RetroPie ES).
//!
//! The keys `evmapy` sends for the pad inputs of a game or a system
//! ([`keyboard_mapping`]): a tab per player (PLAYER 1, and the players
//! with mappings when read only), a row per input (the D-pad, the
//! buttons, the sticks' directions, the shoulders and triggers, then
//! HOTKEY + START / EAST / SOUTH / NORTH / WEST and the other combinations
//! of the file under COMBINATIONS), with its keys and description, and
//! EMULATE MOUSE CURSOR (a stick moving the mouse). A on a row opens the
//! key picker ([`gui_keyboard_layout`]), Y edits the description, X
//! deletes the mapping; START saves and closes every menu; back asks
//! whether to save the changes. SAVE, DELETE (the file) and CANCEL, or
//! CLOSE when read only.
//!
//! The look is ES's menu (a tabbed menu with Batocera's window size), the
//! rows Batocera's columns: icons, input, keys, description.
//!
//! Free when unused: built when a menu opens it, the file parsed then and
//! written only on save.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};

use crate::app::guis::gui_keyboard_layout::{self, GuiKeyboardLayout};
use crate::app::guis::gui_settings;
use crate::app::keyboard_mapping::{KeyMapping, KeyMappingFile, MapContainer};
use crate::app::views::ui_mode_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::{full_screen_menus, menu_text, menu_theme};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentRef, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig, button_back};
use crate::core::locale::{self, n_, tr};
use crate::core::math::Vec2;
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::utils::string_util;
use crate::core::window;

/// `MappingInfo`: an input as the editor lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MappingInfo {
    /// The trigger (`"a"`, `"hotkey + start"`).
    pub name: String,
    pub disp_name: String,
    pub icon: String,
    /// The second icon of a combination.
    pub combination: String,
}

/// `initMappingNames`: the inputs, in Batocera's order. The east and
/// south buttons are Batocera's (`InputConfig::buttonDisplayName` /
/// `buttonImage`: `a` is east, `b` south).
pub fn mapping_names() -> Vec<MappingInfo> {
    let m = |name: &str, disp: &str, icon: &str, combi: &str| MappingInfo {
        name: name.to_owned(),
        disp_name: disp.to_owned(),
        icon: icon.to_owned(),
        combination: combi.to_owned(),
    };
    vec![
        m("up", n_("D-PAD UP"), ":/help/dpad_up.svg", ""),
        m("down", n_("D-PAD DOWN"), ":/help/dpad_down.svg", ""),
        m("left", n_("D-PAD LEFT"), ":/help/dpad_left.svg", ""),
        m("right", n_("D-PAD RIGHT"), ":/help/dpad_right.svg", ""),
        m("start", n_("START"), ":/help/button_start.svg", ""),
        m("select", n_("SELECT"), ":/help/button_select.svg", ""),
        m("a", n_("EAST"), ":/help/buttons_east.svg", ""),
        m("b", n_("SOUTH"), ":/help/buttons_south.svg", ""),
        m("x", n_("NORTH"), ":/help/buttons_north.svg", ""),
        m("y", n_("WEST"), ":/help/buttons_west.svg", ""),
        m(
            "joystick1up",
            n_("LEFT ANALOG UP"),
            ":/help/analog_up.svg",
            "",
        ),
        m(
            "joystick1down",
            n_("LEFT ANALOG DOWN"),
            ":/help/analog_down.svg",
            "",
        ),
        m(
            "joystick1left",
            n_("LEFT ANALOG LEFT"),
            ":/help/analog_left.svg",
            "",
        ),
        m(
            "joystick1right",
            n_("LEFT ANALOG RIGHT"),
            ":/help/analog_right.svg",
            "",
        ),
        m(
            "joystick2up",
            n_("RIGHT ANALOG UP"),
            ":/help/analog_up.svg",
            "",
        ),
        m(
            "joystick2down",
            n_("RIGHT ANALOG DOWN"),
            ":/help/analog_down.svg",
            "",
        ),
        m(
            "joystick2left",
            n_("RIGHT ANALOG LEFT"),
            ":/help/analog_left.svg",
            "",
        ),
        m(
            "joystick2right",
            n_("RIGHT ANALOG RIGHT"),
            ":/help/analog_right.svg",
            "",
        ),
        m("pageup", n_("LEFT SHOULDER"), ":/help/button_l.svg", ""),
        m("pagedown", n_("RIGHT SHOULDER"), ":/help/button_r.svg", ""),
        m("l2", n_("LEFT TRIGGER"), ":/help/button_lt.svg", ""),
        m("r2", n_("RIGHT TRIGGER"), ":/help/button_rt.svg", ""),
        m("l3", n_("LEFT STICK PRESS"), ":/help/analog_thumb.svg", ""),
        m("r3", n_("RIGHT STICK PRESS"), ":/help/analog_thumb.svg", ""),
        m(
            "hotkey + start",
            n_("HOTKEY + START"),
            ":/help/button_hotkey.svg",
            ":/help/button_start.svg",
        ),
        m(
            "hotkey + a",
            n_("HOTKEY + EAST"),
            ":/help/button_hotkey.svg",
            ":/help/buttons_east.svg",
        ),
        m(
            "hotkey + b",
            n_("HOTKEY + SOUTH"),
            ":/help/button_hotkey.svg",
            ":/help/buttons_south.svg",
        ),
        m(
            "hotkey + x",
            n_("HOTKEY + NORTH"),
            ":/help/button_hotkey.svg",
            ":/help/buttons_north.svg",
        ),
        m(
            "hotkey + y",
            n_("HOTKEY + WEST"),
            ":/help/button_hotkey.svg",
            ":/help/buttons_west.svg",
        ),
    ]
}

/// The row of an unknown combination of the file (two inputs or more,
/// none of the listed ones): its inputs' names and icons joined; `None`
/// when an input is not listed at all.
pub fn combination_info(mapping: &KeyMapping, names: &[MappingInfo]) -> Option<MappingInfo> {
    let mut ifo = MappingInfo::default();
    for trigger in &mapping.triggers {
        let Some(known) = names.iter().find(|m| m.name == *trigger) else {
            continue;
        };
        if ifo.icon.is_empty() {
            ifo.icon = known.icon.clone();
        } else {
            ifo.combination = known.icon.clone();
        }
        if ifo.disp_name.is_empty() {
            ifo.disp_name = known.disp_name.clone();
        } else {
            ifo.disp_name = format!("{} + {}", ifo.disp_name, known.disp_name);
        }
        if ifo.name.is_empty() {
            ifo.name = known.name.clone();
        } else {
            ifo.name = format!("{} + {}", ifo.name, known.name);
        }
    }
    (!ifo.disp_name.is_empty()).then_some(ifo)
}

/// `WINDOW_WIDTH`: the larger of the screen height and 73 % of its width.
fn window_width() -> f32 {
    (renderer::get_screen_height()).max((renderer::get_screen_width() as f32 * 0.73) as i32) as f32
}

/// `centerWindow`'s size: the screen with full-screen menus, else
/// `WINDOW_WIDTH` by 87.5 % of the screen height.
fn window_size() -> Vec2 {
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    if full_screen_menus() {
        Vec2::new(sw, sh)
    } else {
        Vec2::new(window_width(), sh * 0.875)
    }
}

/// A text in the menu theme's font and color.
fn text(value: &str) -> Rc<RefCell<TextComponent>> {
    menu_text(value, Alignment::start())
}

/// An icon in the text color, `h` high.
fn icon(path: &str, h: f32) -> ComponentRef {
    let image = gui_component::make(ImageComponent::new_ex(true, true));
    {
        let mut i = image.borrow_mut();
        i.set_image(path, false);
        i.set_color_shift(menu_theme().text_color);
        i.set_max_size(h, h * 0.80);
    }
    image
}

/// A gap `w` wide.
fn spacer(w: f32) -> ComponentRef {
    let spacer = gui_component::make(BasicComponent::default());
    spacer.borrow_mut().set_size(w, 0.0);
    spacer
}

/// `GuiKeyMappingEditorEntry`: the row of an input (icons, name, keys,
/// description in Batocera's columns: the keys from 42 % of the window,
/// the description on its last 32 %).
fn entry_row(info: &MappingInfo, target: &KeyMapping) -> ComponentListRow {
    let theme = menu_theme();
    let font = theme.text_font();
    let h = font.get_height(1.5);
    let ww = window_width();

    let mut row = ComponentListRow::new();
    let mut used = 0.0;

    // the icon columns are `h * 1.15` wide, then a 1.5 % gap
    let mut add_icon = |row: &mut ComponentListRow, path: &str| {
        let image = icon(path, h);
        let w = image.borrow().get_size().x;
        row.add_element(image, false, true);
        row.add_element(spacer((h * 1.15 - w).max(0.0)), false, true);
        used += h * 1.15;
    };
    add_icon(&mut row, &info.icon);
    if !info.combination.is_empty() {
        add_icon(&mut row, &info.combination);
    }
    row.add_element(spacer(ww * 0.015), false, true);
    used += ww * 0.015;

    let name = text(tr(&string_util::to_upper(&info.disp_name)));
    name.borrow_mut().set_size((ww * 0.42 - used).max(0.0), 0.0);
    row.add_element(name, false, true);

    let target_text = text(&target.to_target_string());
    row.add_element(target_text, true, true);

    let description = if target.description.is_empty() {
        String::new()
    } else {
        format!(
            "\u{F05A}  {}",
            locale::tr_ctx("keys_files", &target.description)
        )
    };
    let description = text(&description);
    description.borrow_mut().set_size(ww * 0.32, 0.0);
    row.add_element(description, false, true);
    row
}

/// The tabs' labels, by player (Batocera translates each one).
const PLAYER_TABS: [&str; 4] = [
    n_("PLAYER 1"),
    n_("PLAYER 2"),
    n_("PLAYER 3"),
    n_("PLAYER 4"),
];

/// The editor's state, shared with its rows and popups.
struct Editor {
    id: gui_component::ComponentId,
    menu: Weak<RefCell<MenuComponent>>,
    mapping: RefCell<KeyMappingFile>,
    /// `mPlayer`.
    player: Cell<usize>,
    /// The player of each tab.
    tab_players: Vec<usize>,
    dirty: Cell<bool>,
    editable: bool,
    names: Vec<MappingInfo>,
}

impl Editor {
    /// Runs `f` on the menu, now or right after the event it handles.
    fn with_menu(self: &Rc<Self>, f: impl FnOnce(&Rc<Self>, &mut MenuComponent) + 'static) {
        let Some(menu) = self.menu.upgrade() else {
            return;
        };
        if let Ok(mut m) = menu.try_borrow_mut() {
            f(self, &mut m);
            return;
        }
        let this = Rc::downgrade(self);
        window::defer(move || {
            if let Some(this) = this.upgrade()
                && let Some(menu) = this.menu.upgrade()
            {
                f(&this, &mut menu.borrow_mut());
            }
        });
    }

    /// A change of the mapping: the list shown again.
    fn changed(self: &Rc<Self>, changed: bool) {
        if changed {
            self.dirty.set(true);
            self.load_list(true);
        }
    }

    /// `loadList(restoreIndex)`.
    fn load_list(self: &Rc<Self>, restore_index: bool) {
        self.with_menu(move |this, menu| this.fill(menu, restore_index));
    }

    fn fill(self: &Rc<Self>, menu: &mut MenuComponent, restore_index: bool) {
        let idx = if restore_index {
            menu.get_cursor_index()
        } else {
            -1
        };
        let last = idx == menu.size() - 1;
        menu.clear();

        let player = self.player.get();
        let mapping = self.mapping.borrow();
        let mouse_mapping = mapping.get_mouse_mapping(player);

        let mut i = 0;
        let mut gp = false;

        for info in &self.names {
            if !mouse_mapping.is_empty() && info.name.starts_with(&mouse_mapping) {
                continue;
            }

            let km = mapping.get_key_mapping(player, &info.name);
            if !self.editable && km.targets.is_empty() {
                continue;
            }

            if !gp && info.name.contains('+') && self.editable {
                menu.add_group(tr("COMBINATIONS"), false, false);
                gp = true;
                i += 1;
            }

            let mut row = entry_row(info, &km);
            if self.editable {
                let this = Rc::downgrade(self);
                let trigger = info.name.clone();
                let targets = km.targets.clone();
                row.make_accept_input_handler(move || {
                    if let Some(this) = this.upgrade() {
                        this.pick_keys(&trigger, &targets);
                    }
                });
            }

            let user_data = if km.targets.is_empty() {
                ""
            } else {
                info.name.as_str()
            };
            menu.add_row_ex(&row, i == idx, false, user_data);
            i += 1;
        }

        // Show alternative unknown combinations ( with 2 triggers )
        for extra in mapping.get_player_mappings(player) {
            if extra.triggers.len() < 2 {
                continue;
            }
            if self.names.iter().any(|m| extra.trigger_equals(&m.name)) {
                continue;
            }
            let Some(ifo) = combination_info(extra, &self.names) else {
                continue;
            };

            if !gp && self.editable {
                menu.add_group(tr("COMBINATIONS"), false, false);
                gp = true;
            }

            let mut row = entry_row(&ifo, extra);
            if self.editable {
                let this = Rc::downgrade(self);
                let targets = extra.targets.clone();
                let trigger = ifo.name.clone();
                row.make_accept_input_handler(move || {
                    if let Some(this) = this.upgrade() {
                        this.pick_keys(&trigger, &targets);
                    }
                });
            }
            // (Batocera gives these rows no user data: X and Y don't
            // apply to them)
            menu.add_row_ex(&row, idx > 0 && last, false, "");
        }

        if self.editable || !mouse_mapping.is_empty() {
            menu.add_group(tr("MOUSE CURSOR"), false, false);

            let mut mouse_row = ComponentListRow::new();
            mouse_row.add_element(text(tr("EMULATE MOUSE CURSOR")), true, true);

            if self.editable {
                let image_source =
                    OptionListComponent::<String>::new(tr("EMULATE MOUSE CURSOR"), false);
                {
                    let mut l = image_source.borrow_mut();
                    for (label, value) in [
                        (tr("NO"), ""),
                        (tr("LEFT ANALOG STICK"), "joystick1"),
                        (tr("RIGHT ANALOG STICK"), "joystick2"),
                    ] {
                        l.add(label, value.to_owned(), mouse_mapping == value);
                    }
                    if !l.has_selection() {
                        l.select_first_item();
                    }
                    let this = Rc::downgrade(self);
                    l.set_selected_changed_callback(Some(Rc::new(move |name: &String| {
                        let Some(this) = this.upgrade() else {
                            return;
                        };
                        let player = this.player.get();
                        let changed = this.mapping.borrow_mut().set_mouse_mapping(player, name);
                        this.changed(changed);
                    })));
                }
                mouse_row.add_element(image_source, false, true);
            } else {
                let info = text(if mouse_mapping == "joystick1" {
                    tr("LEFT ANALOG STICK")
                } else {
                    tr("RIGHT ANALOG STICK")
                });
                mouse_row.add_element(info, false, true);
            }
            menu.add_row_ex(&mouse_row, idx > 0 && last, false, "");
        }

        menu.update_size();
        window::request_help_prompts_update();
    }

    /// The key picker of `trigger`, starting from `targets`.
    fn pick_keys(self: &Rc<Self>, trigger: &str, targets: &BTreeSet<String>) {
        if !gui_keyboard_layout::is_enabled() {
            return;
        }
        let this = Rc::downgrade(self);
        let trigger = trigger.to_owned();
        let accept: gui_keyboard_layout::OkCallback = Rc::new(move |target| {
            if let Some(this) = this.upgrade() {
                let player = this.player.get();
                let changed = this
                    .mapping
                    .borrow_mut()
                    .update_mapping(player, &trigger, target);
                this.changed(changed);
            }
        });
        window::push_gui(gui_component::make(GuiKeyboardLayout::new(
            Some(accept),
            Some(targets),
        )));
    }

    /// `save`: writes the file when it changed.
    fn save(&self) {
        if !self.dirty.get() {
            return;
        }
        self.mapping.borrow().save("");
        self.dirty.set(false);
    }

    /// `delete this`.
    fn delete(&self) {
        window::remove_gui(self.id);
    }

    /// `close`: asks whether to save the changes first.
    fn close(self: &Rc<Self>) {
        if !self.dirty.get() {
            self.delete();
            return;
        }
        let yes = Rc::downgrade(self);
        let no = Rc::downgrade(self);
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            tr("SAVE CHANGES?"),
            tr("YES"),
            Some(Rc::new(move || {
                if let Some(this) = yes.upgrade() {
                    this.save();
                    this.delete();
                }
            })),
            tr("NO"),
            Some(Rc::new(move || {
                if let Some(this) = no.upgrade() {
                    this.delete();
                }
            })),
            "",
            None,
        )));
    }

    /// `deleteMapping`: removes the file, after a confirmation.
    fn delete_mapping(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            tr("ARE YOU SURE?"),
            tr("YES"),
            Some(Rc::new(move || {
                if let Some(this) = this.upgrade() {
                    this.mapping.borrow().delete_file();
                    this.delete();
                }
            })),
            tr("NO"),
            Some(Rc::new(|| {})),
            "",
            None,
        )));
    }

    /// The trigger of the selected row, when it has keys.
    fn selected(&self) -> Option<String> {
        let menu = self.menu.upgrade()?;
        let menu = menu.try_borrow().ok()?;
        if menu.size() == 0 {
            return None;
        }
        Some(menu.get_selected()).filter(|s| !s.is_empty())
    }
}

/// Batocera's `GuiKeyMappingEditor`.
pub struct GuiKeyMappingEditor {
    base: GuiComponentBase,
    menu: Rc<RefCell<MenuComponent>>,
    editor: Rc<Editor>,
}

/// `GuiMenu::editKeyboardMappings(window, mapping, editable)`.
pub fn edit_keyboard_mappings(container: &MapContainer, editable: bool) {
    window::push_gui(gui_component::make(GuiKeyMappingEditor::new(
        container, editable,
    )));
}

impl GuiKeyMappingEditor {
    /// `GuiKeyMappingEditor(window, mapping, editable)`: read only outside
    /// the full UI mode.
    pub fn new(container: &MapContainer, editable: bool) -> Self {
        let editable = editable && ui_mode_controller::is_ui_mode_full();
        let mapping = container.get_keyboard_mapping();

        let base = GuiComponentBase::new();
        let id = base.id();

        let menu = gui_component::make(MenuComponent::new_tabbed(tr(
            "PAD TO KEYBOARD CONFIGURATION",
        )));
        if editable {
            menu.borrow_mut()
                .set_subtitle(tr("SELECT ACTIONS TO CHANGE"));
        }

        let mut tab_players = vec![0];
        for p in 1..4 {
            if editable || !mapping.get_player_mappings(p).is_empty() {
                tab_players.push(p);
            }
        }

        let is_valid = mapping.is_valid();
        let editor = Rc::new(Editor {
            id,
            menu: Rc::downgrade(&menu),
            mapping: RefCell::new(mapping),
            player: Cell::new(0),
            tab_players,
            dirty: Cell::new(false),
            editable,
            names: mapping_names(),
        });

        {
            let mut m = menu.borrow_mut();
            if editable {
                let e = Rc::downgrade(&editor);
                m.add_button(tr("SAVE"), tr("SAVE"), move || {
                    if let Some(e) = e.upgrade() {
                        e.save();
                        e.delete();
                    }
                });
                if is_valid {
                    let e = Rc::downgrade(&editor);
                    m.add_button(tr("DELETE"), tr("DELETE"), move || {
                        if let Some(e) = e.upgrade() {
                            e.delete_mapping();
                        }
                    });
                }
                m.add_button(tr("CANCEL"), tr("CANCEL"), move || window::remove_gui(id));
            } else {
                m.add_button(tr("CLOSE"), tr("CLOSE"), move || window::remove_gui(id));
            }

            for (i, p) in editor.tab_players.iter().enumerate() {
                // Batocera's tabs: _("PLAYER 1").. _("PLAYER 4")
                let label = tr(PLAYER_TABS[*p]);
                m.add_tab(label, &p.to_string(), i == 0);
            }
            let e = Rc::downgrade(&editor);
            m.set_on_tab_index_changed(Some(Rc::new(move || {
                let Some(e) = e.upgrade() else {
                    return;
                };
                let Some(menu) = e.menu.upgrade() else {
                    return;
                };
                let tab = menu.try_borrow().map_or(0, |m| m.get_tab_index());
                let player = e.tab_players.get(tab.max(0) as usize).copied().unwrap_or(0);
                e.player.set(player);
                e.load_list(false);
            })));

            // centerWindow
            m.set_fixed_size(Some(window_size()));
            let size = m.get_size();
            m.set_position(
                (renderer::get_screen_width() as f32 - size.x) / 2.0,
                (renderer::get_screen_height() as f32 - size.y) / 2.0,
                0.0,
            );
        }

        editor.fill(&mut menu.borrow_mut(), false);

        let mut gui = Self { base, menu, editor };
        gui.base.add_child(gui.menu.clone());
        gui.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        gui
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// The mapping being edited.
    #[cfg(test)]
    pub fn mapping(&self) -> KeyMappingFile {
        self.editor.mapping.borrow().clone()
    }

    /// Whether the mapping changed since it was read or saved.
    #[cfg(test)]
    pub fn is_dirty(&self) -> bool {
        self.editor.dirty.get()
    }
}

impl GuiComponent for GuiKeyMappingEditor {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if self.menu.borrow_mut().input(config, input) {
            window::request_help_prompts_update();
            return true;
        }

        if input.value != 0 && config.is_mapped_to(button_back(), input) {
            self.editor.close();
            return true;
        }

        if config.is_mapped_to("start", input) && input.value != 0 {
            self.editor.save();
            // close everything
            window::defer(gui_settings::delete_guis_above_view_controller);
            return true;
        }

        if let Some(mapping_name) = self.editor.selected() {
            let player = self.editor.player.get();
            let mapping_description = self
                .editor
                .mapping
                .borrow()
                .get_mapping_description(player, &mapping_name);

            if config.is_mapped_to(crate::core::input_config::button_y(), input) && input.value != 0
            {
                let this = Rc::downgrade(&self.editor);
                let name = mapping_name.clone();
                let update_val = Rc::new(move |new_val: &str| {
                    if let Some(this) = this.upgrade() {
                        let changed = this.mapping.borrow_mut().update_mapping_description(
                            this.player.get(),
                            &name,
                            new_val,
                        );
                        this.changed(changed);
                    }
                });
                window::push_gui(gui_component::make(GuiTextEditPopup::new(
                    tr("EDIT DESCRIPTION"),
                    &mapping_description,
                    update_val,
                    false,
                )));
                return true;
            }

            if config.is_mapped_to(crate::core::input_config::button_x(), input) && input.value != 0
            {
                let this = Rc::downgrade(&self.editor);
                window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                    tr("ARE YOU SURE YOU WANT TO DELETE THIS ITEM?"),
                    move || {
                        if let Some(this) = this.upgrade() {
                            let changed = this
                                .mapping
                                .borrow_mut()
                                .remove_mapping(this.player.get(), &mapping_name);
                            this.changed(changed);
                        }
                    },
                )));
                return true;
            }
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = vec![
            (button_back().to_owned(), n_("BACK").to_owned()),
            ("start".to_owned(), n_("SAVE").to_owned()),
        ];
        if self.editor.selected().is_some() {
            prompts.push(("x".to_owned(), n_("DELETE MAPPING").to_owned()));
            prompts.push(("y".to_owned(), n_("EDIT DESCRIPTION").to_owned()));
        }
        prompts
    }
}

#[cfg(test)]
mod tests;
