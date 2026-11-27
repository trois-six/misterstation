//! Port of `es-core/src/guis/GuiInputConfig.{h,cpp}`.
//!
//! The input configuration screen: one row per input of
//! `GUI_INPUT_CONFIG_LIST`; pressing (and releasing) an input of the
//! target device maps it to the current row, holding one for a second
//! skips a skippable row. OK saves the mapping through
//! `InputManager::writeDeviceConfig` (which also runs the `onfinish`
//! commands), calls the callback and closes the screen.
//!
//! # Shared state
//!
//! ES's row input handlers, the list's cursor callback and the OK button
//! are lambdas capturing `this`. They run while the GUI is being
//! dispatched to (borrowed), so the members they touch live in a shared
//! [`State`] they reach through a `Weak` (no reference cycle through the
//! list's rows). The handlers also run while the list (and the grid
//! holding it) are dispatching the input, so the calls ES makes on them
//! from there (`mList->stopScrolling()`, `rowDone()` moving the list's and
//! the grid's cursors, `mList->getCursorId()` in the cursor callback, and
//! the `pushGui` of the hotkey question) are queued with
//! [`window::defer`]: they run right after the current input, before
//! anything else happens.
//!
//! # MiSTer mode (not ES)
//!
//! With the `mister-system` feature, on a MiSTer with the system menus on,
//! OK also writes Main_MiSTer's mapping of the same joystick
//! (`input_manager::mister_map::save_job`, on the busy popup's background
//! thread, before the callback runs and the screen closes) and, once the
//! screen is closed, a message box says which button opens Main's OSD and
//! which inputs Main's mapping cannot hold. Elsewhere OK is ES's.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::core::components::busy_component::BusyComponent;
use crate::core::components::button_component::ButtonComponent;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_list::{ComponentList, ComponentListRow};
use crate::core::components::i_list::{CursorState, IListComponent};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::MenuFrameShader;
use crate::core::components::menu_component::make_button_grid;
use crate::core::components::menu_theme::{full_screen_menus, menu_text, menu_theme};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::input_config::{
    DEVICE_CEC, DEVICE_KEYBOARD, DEVICE_MOUSE, Input, InputConfig, InputType, button_back,
};
use crate::core::input_manager;
use crate::core::locale::{self, n_, tr, tr_ctx};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, Font, font_size_medium,
};
use crate::core::utils::string_util;
use crate::core::window;

/// `struct InputConfigStructure`.
struct InputConfigStructure {
    name: &'static str,
    skippable: bool,
    disp_name: &'static str,
    icon: &'static str,
}

const INPUT_COUNT: usize = 25;
#[rustfmt::skip]
static GUI_INPUT_CONFIG_LIST: [InputConfigStructure; INPUT_COUNT] = [
    InputConfigStructure { name: "Up",               skippable: false, disp_name: n_("D-PAD UP"),           icon: ":/help/dpad_up.svg" },
    InputConfigStructure { name: "Down",             skippable: false, disp_name: n_("D-PAD DOWN"),         icon: ":/help/dpad_down.svg" },
    InputConfigStructure { name: "Left",             skippable: false, disp_name: n_("D-PAD LEFT"),         icon: ":/help/dpad_left.svg" },
    InputConfigStructure { name: "Right",            skippable: false, disp_name: n_("D-PAD RIGHT"),        icon: ":/help/dpad_right.svg" },
    InputConfigStructure { name: "Start",            skippable: true,  disp_name: n_("START"),              icon: ":/help/button_start.svg" },
    InputConfigStructure { name: "Select",           skippable: true,  disp_name: n_("SELECT"),             icon: ":/help/button_select.svg" },
    InputConfigStructure { name: "A",                skippable: false, disp_name: n_("BUTTON A / EAST"),    icon: ":/help/buttons_east.svg" },
    InputConfigStructure { name: "B",                skippable: true,  disp_name: n_("BUTTON B / SOUTH"),   icon: ":/help/buttons_south.svg" },
    InputConfigStructure { name: "X",                skippable: true,  disp_name: n_("BUTTON X / NORTH"),   icon: ":/help/buttons_north.svg" },
    InputConfigStructure { name: "Y",                skippable: true,  disp_name: n_("BUTTON Y / WEST"),    icon: ":/help/buttons_west.svg" },
    InputConfigStructure { name: "LeftShoulder",     skippable: true,  disp_name: n_("LEFT SHOULDER"),      icon: ":/help/button_l.svg" },
    InputConfigStructure { name: "RightShoulder",    skippable: true,  disp_name: n_("RIGHT SHOULDER"),     icon: ":/help/button_r.svg" },
    InputConfigStructure { name: "LeftTrigger",      skippable: true,  disp_name: n_("LEFT TRIGGER"),       icon: ":/help/button_lt.svg" },
    InputConfigStructure { name: "RightTrigger",     skippable: true,  disp_name: n_("RIGHT TRIGGER"),      icon: ":/help/button_rt.svg" },
    InputConfigStructure { name: "LeftThumb",        skippable: true,  disp_name: n_("LEFT THUMB"),         icon: ":/help/analog_thumb.svg" },
    InputConfigStructure { name: "RightThumb",       skippable: true,  disp_name: n_("RIGHT THUMB"),        icon: ":/help/analog_thumb.svg" },
    InputConfigStructure { name: "LeftAnalogUp",     skippable: true,  disp_name: n_("LEFT ANALOG UP"),     icon: ":/help/analog_up.svg" },
    InputConfigStructure { name: "LeftAnalogDown",   skippable: true,  disp_name: n_("LEFT ANALOG DOWN"),   icon: ":/help/analog_down.svg" },
    InputConfigStructure { name: "LeftAnalogLeft",   skippable: true,  disp_name: n_("LEFT ANALOG LEFT"),   icon: ":/help/analog_left.svg" },
    InputConfigStructure { name: "LeftAnalogRight",  skippable: true,  disp_name: n_("LEFT ANALOG RIGHT"),  icon: ":/help/analog_right.svg" },
    InputConfigStructure { name: "RightAnalogUp",    skippable: true,  disp_name: n_("RIGHT ANALOG UP"),    icon: ":/help/analog_up.svg" },
    InputConfigStructure { name: "RightAnalogDown",  skippable: true,  disp_name: n_("RIGHT ANALOG DOWN"),  icon: ":/help/analog_down.svg" },
    InputConfigStructure { name: "RightAnalogLeft",  skippable: true,  disp_name: n_("RIGHT ANALOG LEFT"),  icon: ":/help/analog_left.svg" },
    InputConfigStructure { name: "RightAnalogRight", skippable: true,  disp_name: n_("RIGHT ANALOG RIGHT"), icon: ":/help/analog_right.svg" },
    InputConfigStructure { name: "HotKeyEnable",     skippable: true,  disp_name: n_("HOTKEY ENABLE"),      icon: ":/help/button_hotkey.svg" },
];

//MasterVolUp and MasterVolDown are also hooked up, but do not appear on this screen.
//If you want, you can manually add them to es_input.cfg.

const HOLD_TO_SKIP_MS: i32 = 1000;

/// Index of `A` in [`GUI_INPUT_CONFIG_LIST`].
const ROW_A: usize = 6;

/// Batocera's `initInputConfigStructure` (I9): which rows a joystick may
/// skip. A pad without hats may skip the d-pad (its directions are on
/// axes, or it has none), and a device with at most one button (or the
/// five buttons and nothing else of some arcade buttons) may skip `A`.
/// Keyboards and CEC keep ES's list.
///
/// On a Batocera installation (rows in [`entry`]'s order), `B` (south, the
/// confirm button there) comes first and may never be skipped, and the
/// rule above is `A`'s (east), as in Batocera's list (`b` SOUTH, then `a`
/// EAST).
fn skippable_rows(device_id: i32, buttons: i32, hats: i32, axes: i32) -> [bool; INPUT_COUNT] {
    let batocera = crate::core::installation::is_batocera();
    let mut rows: [bool; INPUT_COUNT] = std::array::from_fn(|i| entry_in(i, batocera).skippable);
    let row_a = if batocera {
        rows[ROW_A] = false;
        ROW_A + 1
    } else {
        ROW_A
    };
    if device_id >= 0 {
        rows[row_a] = buttons <= 1 || (buttons == 5 && axes == 0 && hats == 0);
        for row in &mut rows[..4] {
            *row = hats == 0;
        }
    }
    rows
}

/// The input of row `i`: [`GUI_INPUT_CONFIG_LIST`]'s, `A` and `B` swapped
/// on a Batocera installation (its confirm button, `B`, asked first among
/// the face buttons, as Batocera's list does).
fn entry(i: usize) -> &'static InputConfigStructure {
    entry_in(i, crate::core::installation::is_batocera())
}

/// [`entry`] for an installation.
fn entry_in(i: usize, batocera: bool) -> &'static InputConfigStructure {
    let i = match i {
        ROW_A if batocera => ROW_A + 1,
        i if batocera && i == ROW_A + 1 => ROW_A,
        i => i,
    };
    &GUI_INPUT_CONFIG_LIST[i]
}

/// The `okCallback` (`std::function<void()>`, `nullptr` is `None`).
pub type OkCallback = Rc<dyn Fn()>;

/// `class GuiInputConfig`.
pub struct GuiInputConfig {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,

    title: Rc<RefCell<TextComponent>>,
    subtitle1: Rc<RefCell<TextComponent>>,
    button_grid: Rc<RefCell<ComponentGrid>>,

    state: Rc<State>,
    /// MiSTerStation: the target's mappings before `reconfigure_all`
    /// cleared them, put back when the screen is left by the cancel button
    /// of the mouse.
    previous: std::collections::BTreeMap<String, Input>,

    /// ES quirk: never added as a child (never drawn); only sized.
    busy_anim: BusyComponent,
    /// Batocera: the menu theme's `menuShader` under the frame.
    menu_shader: MenuFrameShader,
}

/// The members of `GuiInputConfig` its lambdas use (see the module docs).
struct State {
    /// `this`, for `delete this`.
    id: ComponentId,

    grid: Rc<RefCell<ComponentGrid>>,
    subtitle2: Rc<RefCell<TextComponent>>,
    list: Rc<RefCell<ComponentList>>,
    mappings: Vec<Rc<RefCell<TextComponent>>>,

    target_config: Rc<InputConfig>,
    configuring_row: Cell<bool>, // next input captured by mList will be interpretted as a remap
    configuring_all: Cell<bool>, // move the cursor down after configuring a row and start configuring the next row until we reach the bottom

    holding_input: Cell<bool>,
    held_input: Cell<Input>,
    held_time: Cell<i32>,
    held_input_id: Cell<usize>,
    /// Batocera: the inputs of the target device received while an input is
    /// held (`mAllInputs`).
    all_inputs: RefCell<Vec<Input>>,
    /// Which rows may be skipped for this device ([`skippable_rows`]).
    skippable: [bool; INPUT_COUNT],
    /// ES bug fixed: ES leaves `mSkipAxis` uninitialized (undefined
    /// behavior); it starts false here.
    skip_axis: Cell<bool>,
}

impl GuiInputConfig {
    /// `GuiInputConfig(window, target, reconfigureAll, okCallback)`.
    pub fn new(
        target: Rc<InputConfig>,
        reconfigure_all: bool,
        ok_callback: Option<OkCallback>,
    ) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        // Batocera: the menu theme's frame, fonts and colors (ES's by
        // default)
        let theme = menu_theme();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 7)));

        log::info!(
            "Configuring device {} ({}).",
            target.get_device_id(),
            target.get_device_name()
        );

        let previous = target.snapshot();
        if reconfigure_all {
            target.clear();
        }

        let configuring_all = reconfigure_all;
        let configuring_row = configuring_all;
        let device_id = target.get_device_id();
        let skippable = skippable_rows(
            device_id,
            input_manager::get_button_count_by_device(device_id),
            input_manager::get_hat_count_by_device(device_id),
            input_manager::get_axis_count_by_device(device_id),
        );

        base.add_child(background.clone());
        base.add_child(grid.clone());

        // 0 is a spacer row
        grid.borrow_mut().set_entry(
            gui_component::make(BasicComponent::default()),
            Vec2i::new(0, 0),
            false,
            true,
        );

        let title = gui_component::make(TextComponent::with_text(
            tr("CONFIGURING"),
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(title.clone(), Vec2i::new(0, 1), false, true);

        let ss = if target.get_device_id() == DEVICE_KEYBOARD {
            tr("KEYBOARD").to_owned()
        } else if target.get_device_id() == DEVICE_CEC {
            tr("CEC").to_owned()
        } else {
            locale::fmt(tr("GAMEPAD {}"), &[&(target.get_device_id() + 1)])
        };
        let subtitle1 = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(&ss),
            theme.text_font(),
            theme.title_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(subtitle1.clone(), Vec2i::new(0, 2), false, true);

        let subtitle2 = gui_component::make(TextComponent::with_text(
            tr("HOLD ANY BUTTON TO SKIP"),
            theme.text_small_font(),
            if theme.themed {
                theme.text_small_color
            } else {
                0x999999FF
            },
            Alignment::Center,
        ));
        subtitle2
            .borrow_mut()
            .set_opacity(u8::from(skippable[0]) * 255);
        grid.borrow_mut()
            .set_entry(subtitle2.clone(), Vec2i::new(0, 3), false, true);

        // 4 is a spacer row

        let list = ComponentList::new();
        grid.borrow_mut()
            .set_entry(list.clone(), Vec2i::new(0, 5), true, true);

        let state = Rc::new_cyclic(|weak: &Weak<State>| {
            let mut mappings = Vec::with_capacity(INPUT_COUNT);
            for i in 0..INPUT_COUNT {
                let entry = entry(i);
                let mut row = ComponentListRow::new();

                // icon
                let icon = gui_component::make(ImageComponent::new());
                {
                    let mut icon = icon.borrow_mut();
                    // a linear texture in Batocera (its rendering only)
                    icon.set_is_linear(true);
                    icon.set_image(entry.icon, false);
                    icon.set_color_shift(theme.text_color);
                    icon.set_resize(0.0, theme.text_font().get_letter_height() * 1.25);
                }
                row.add_element(icon, false, true);

                // spacer between icon and text
                let spacer = gui_component::make(BasicComponent::default());
                spacer.borrow_mut().set_size(16.0, 0.0);
                row.add_element(spacer, false, true);

                let text = menu_text(tr_ctx("joystick", entry.disp_name), Alignment::Left);
                row.add_element(text, true, true);

                // Batocera: the menu theme's text font and small text color
                let mapping = gui_component::make(TextComponent::with_text(
                    tr("-NOT DEFINED-"),
                    if theme.themed {
                        theme.text_font()
                    } else {
                        Font::get(font_size_medium() as i32, FONT_PATH_LIGHT)
                    },
                    if theme.themed {
                        theme.text_small_color
                    } else {
                        0x999999FF
                    },
                    Alignment::Right,
                ));
                set_not_defined(&mapping); // overrides text and color set above
                row.add_element(mapping.clone(), true, true);
                mappings.push(mapping.clone());

                let weak = weak.clone();
                row.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
                    let Some(this) = weak.upgrade() else {
                        return false;
                    };
                    this.row_input(i, &mapping, config, input)
                }));

                list.borrow_mut().add_row(&row, false);
            }

            // only show "HOLD TO SKIP" if this input is skippable
            let cb_weak = weak.clone();
            list.borrow_mut().set_cursor_changed_callback(Some(Rc::new(
                move |_state: CursorState| {
                    // mList->getCursorId(): the list is calling us
                    let weak = cb_weak.clone();
                    window::defer(move || {
                        let Some(this) = weak.upgrade() else {
                            return;
                        };
                        let cursor = this.list.borrow().get_cursor_id() as usize;
                        let skippable = this.skippable[cursor];
                        this.subtitle2
                            .borrow_mut()
                            .set_opacity(u8::from(skippable) * 255);
                    });
                },
            )));

            State {
                id,
                grid: grid.clone(),
                subtitle2: subtitle2.clone(),
                list: list.clone(),
                mappings,
                target_config: target,
                configuring_row: Cell::new(configuring_row),
                configuring_all: Cell::new(configuring_all),
                holding_input: Cell::new(false),
                held_input: Cell::new(Input::default()),
                held_time: Cell::new(0),
                held_input_id: Cell::new(0),
                all_inputs: RefCell::new(Vec::new()),
                skippable,
                skip_axis: Cell::new(false),
            }
        });

        // make the first one say "PRESS ANYTHING" if we're re-configuring everything
        if state.configuring_all.get() {
            set_press(&state.mappings[0]);
        }

        // buttons
        let ok_function: Rc<dyn Fn()> = {
            let weak = Rc::downgrade(&state);
            Rc::new(move || {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                input_manager::write_device_config(&this.target_config); // save
                // MiSTer mode: Main_MiSTer's mapping of the same pad, written
                // behind the busy popup; the rest of OK follows
                #[cfg(any(feature = "mister-system", test))]
                if let Some(job) = input_manager::mister_map::save_job(&this.target_config) {
                    let (id, ok_callback) = (this.id, ok_callback.clone());
                    // this GUI (or the hotkey question) is being dispatched to
                    window::defer(move || save_main_mapping(job, id, ok_callback));
                    return;
                }
                if let Some(ok_callback) = &ok_callback {
                    ok_callback();
                }
                // delete this
                window::remove_gui(this.id);
            })
        };
        let weak = Rc::downgrade(&state);
        let buttons = vec![gui_component::make(ButtonComponent::new(
            tr("OK"),
            "ok",
            Some(Rc::new(move || {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                // check if the hotkey enable button is set. if not prompt the user to use select or nothing.
                if this
                    .target_config
                    .get_input_by_name("HotKeyEnable")
                    .is_none()
                {
                    let yes = {
                        let weak = weak.clone();
                        let ok_function = ok_function.clone();
                        move || {
                            let Some(this) = weak.upgrade() else {
                                return;
                            };
                            // ES quirk: an unmapped Select maps a default
                            // (invalid, unconfigured) Input, which is not saved
                            let input = this
                                .target_config
                                .get_input_by_name("Select")
                                .unwrap_or_default();
                            this.target_config.map_input("HotKeyEnable", input);
                            ok_function();
                        }
                    };
                    let no = {
                        let weak = weak.clone();
                        let ok_function = ok_function.clone();
                        move || {
                            let Some(this) = weak.upgrade() else {
                                return;
                            };
                            // for a disabled hotkey enable button, set to a key with id 0,
                            // so the input configuration script can be backwards compatible.
                            this.target_config.map_input(
                                "HotKeyEnable",
                                Input::new(DEVICE_KEYBOARD, InputType::Key, 0, 1, true),
                            );
                            ok_function();
                        }
                    };
                    let msg_box = GuiMsgBox::new_ex(
                        tr(
                            "YOU DIDN'T CHOOSE A HOTKEY ENABLE BUTTON. THIS IS REQUIRED FOR EXITING GAMES WITH A CONTROLLER. DO YOU WANT TO USE THE SELECT BUTTON DEFAULT ? PLEASE ANSWER YES TO USE SELECT OR NO TO NOT SET A HOTKEY ENABLE BUTTON.",
                        ),
                        tr("YES"),
                        Some(Rc::new(yes)),
                        tr("NO"),
                        Some(Rc::new(no)),
                        "",
                        None,
                    );
                    // pushGui: this GUI, the top one, is being dispatched to
                    window::defer(move || window::push_gui(gui_component::make(msg_box)));
                } else {
                    ok_function();
                }
            })),
        ))];
        let button_grid = make_button_grid(&buttons);
        grid.borrow_mut()
            .set_entry(button_grid.clone(), Vec2i::new(0, 6), true, false);

        let mut gui = Self {
            base,
            background,
            title,
            subtitle1,
            button_grid,
            state,
            previous,
            busy_anim: BusyComponent::new(),
            menu_shader: MenuFrameShader::from_menu_theme(),
        };
        if full_screen_menus() {
            // Batocera: full-screen menus (a `batocera` menu theme)
            gui.set_size(
                renderer::get_screen_width() as f32,
                renderer::get_screen_height() as f32,
            );
        } else {
            gui.set_size(
                renderer::get_screen_width() as f32 * 0.6,
                renderer::get_screen_height() as f32 * 0.75,
            );
        }
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
        gui
    }

    /// `mList`.
    #[cfg(test)]
    pub fn list(&self) -> &Rc<RefCell<ComponentList>> {
        &self.state.list
    }

    /// `mMappings`: the mapping text of each row.
    #[cfg(test)]
    pub fn mappings(&self) -> &[Rc<RefCell<TextComponent>>] {
        &self.state.mappings
    }

    /// `mSubtitle2`.
    #[cfg(test)]
    pub fn subtitle2(&self) -> &Rc<RefCell<TextComponent>> {
        &self.state.subtitle2
    }

    /// `mGrid`.
    #[cfg(test)]
    pub fn grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.state.grid
    }
}

/// `getFont()->getHeight()` of a text component.
fn font_height(text: &Rc<RefCell<TextComponent>>) -> f32 {
    text.borrow()
        .get_font()
        .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING))
}

impl GuiComponent for GuiInputConfig {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` under the frame
    /// (nothing more without one).
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        if self.menu_shader.is_active() {
            self.menu_shader
                .render(&mut self.background.borrow_mut(), &trans);
        }
        self.base.render_children(&trans);
    }

    /// MiSTerStation: the mouse's cancel button (its right button, a
    /// light gun's second button, off screen trigger or pump) leaves
    /// without saving, the mappings as they were: ES has no way out but OK,
    /// which a user left with only a gun cannot reach. Everything else is
    /// `GuiComponent::input`.
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.device == DEVICE_MOUSE
            && input.r#type == InputType::Button
            && input.value != 0
            && config.is_mapped_to(button_back(), input)
        {
            self.state
                .target_config
                .restore(std::mem::take(&mut self.previous));
            window::remove_gui(self.state.id);
            return true;
        }
        self.base.input_children(config, input)
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        // update grid
        let title_height = font_height(&self.title);
        let subtitle1_height = font_height(&self.subtitle1);
        let subtitle2_height = font_height(&self.state.subtitle2);
        let list_height = self.state.list.borrow().get_row_height(0) * 5.0 + 2.0;
        let button_grid_height = self.button_grid.borrow().get_size().y;
        let mut grid = self.state.grid.borrow_mut();
        grid.set_size_v(size);

        //mGrid.setRowHeightPerc(0, 0.025f);
        grid.set_row_height_perc(1, title_height * 0.75 / size.y, true);
        grid.set_row_height_perc(2, subtitle1_height / size.y, true);
        grid.set_row_height_perc(3, subtitle2_height / size.y, true);
        //mGrid.setRowHeightPerc(4, 0.03f);
        grid.set_row_height_perc(5, list_height / size.y, true);
        grid.set_row_height_perc(6, button_grid_height / size.y, true);
        drop(grid);

        self.busy_anim.set_size_v(size);
    }

    fn update(&mut self, delta_time: i32) {
        // ES bug fixed: ES doesn't call `GuiComponent::update`, so the
        // children are never updated and holding a direction doesn't
        // scroll the list as everywhere else (ES even stops that
        // scrolling when a row starts configuring)
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        let this = &self.state;
        if this.configuring_row.get()
            && this.holding_input.get()
            && this.skippable[this.held_input_id.get()]
        {
            let prev_sec = this.held_time.get() / 1000;
            this.held_time.set(this.held_time.get() + delta_time);
            let cur_sec = this.held_time.get() / 1000;

            if this.held_time.get() >= HOLD_TO_SKIP_MS {
                set_not_defined(&this.mappings[this.held_input_id.get()]);
                this.clear_assignment(this.held_input_id.get());
                this.holding_input.set(false);
                this.row_done();
            } else if prev_sec != cur_sec {
                // ES quirk: with a 1 s hold, a second boundary is only
                // crossed when the hold is over, so this never shows
                // crossed the second boundary, update text
                let mut text = this.mappings[this.held_input_id.get()].borrow_mut();
                let secs = HOLD_TO_SKIP_MS / 1000 - cur_sec;
                text.set_text(&locale::fmt(
                    locale::ngettext("HOLD FOR {}S TO SKIP", "HOLD FOR {}S TO SKIP", secs as u64),
                    &[&secs],
                ));
                // Batocera: the menu theme's text color (ES's by default)
                text.set_color(menu_theme().text_color);
            }
        }
    }
}

impl State {
    /// The body of the row input handler (`row.input_handler` lambda).
    fn row_input(
        self: &Rc<Self>,
        i: usize,
        mapping: &Rc<RefCell<TextComponent>>,
        config: &InputConfig,
        input: Input,
    ) -> bool {
        // ignore input not from our target device
        if !std::ptr::eq(config, Rc::as_ptr(&self.target_config)) {
            return false;
        }

        // if we're not configuring, start configuring when A is pressed
        if !self.configuring_row.get() {
            if config.is_mapped_to(crate::core::input_config::button_ok(), input)
                && input.value != 0
            {
                // the list is dispatching this input
                let list = self.list.clone();
                window::defer(move || list.borrow_mut().stop_scrolling(false));
                self.configuring_row.set(true);
                set_press(mapping);
                return true;
            }

            // we're not configuring and they didn't press A to start, so ignore this
            return false;
        }

        if self.holding_input.get() {
            self.all_inputs.borrow_mut().push(input);
        }

        // apply filtering for quirks related to trigger mapping
        if self.filter_trigger(input, config, i) {
            return false;
        }

        // we are configuring
        if input.value != 0 {
            // input down
            // if we're already holding something, ignore this, otherwise plan to map this input
            if self.holding_input.get() {
                return true;
            }

            self.holding_input.set(true);
            self.held_input.set(input);
            self.held_time.set(0);
            self.held_input_id.set(i);

            *self.all_inputs.borrow_mut() = vec![input];

            true
        } else {
            // input up
            // make sure we were holding something and we let go of what we were previously holding
            let held = self.held_input.get();
            if !self.holding_input.get()
                || held.device != input.device
                || held.id != input.id
                || held.r#type != input.r#type
            {
                return true;
            }

            self.holding_input.set(false);

            // Batocera: a trigger reporting a button and an axis is mapped
            // to its axis (two or more moves of one axis of the device
            // while the button was held)
            let mut held = held;
            if held.r#type == InputType::Button {
                let all = std::mem::take(&mut *self.all_inputs.borrow_mut());
                let alt_axis: Vec<Input> = all
                    .into_iter()
                    .filter(|x| x.device == held.device && x.r#type == InputType::Axis)
                    .collect();
                if alt_axis.len() >= 2 && alt_axis.iter().all(|x| x.id == alt_axis[0].id) {
                    held = alt_axis[0];
                }
            }
            self.all_inputs.borrow_mut().clear();

            if self.assign(held, i) {
                // if successful, move cursor/stop configuring - if not, we'll just try again
                // (rowDone moves the list's and the grid's cursors: they are
                // dispatching this input)
                let this = Rc::downgrade(self);
                window::defer(move || {
                    if let Some(this) = this.upgrade() {
                        this.row_done();
                    }
                });
            }

            true
        }
    }

    /// `rowDone`: move cursor to the next thing if we're configuring all,
    /// or come out of "configure mode" if we were only configuring one row
    fn row_done(&self) {
        if self.configuring_all.get() {
            let moved = self.list.borrow_mut().move_cursor(1);
            if !moved {
                // try to move to the next one
                // at bottom of list, done
                self.configuring_all.set(false);
                self.configuring_row.set(false);
                self.grid.borrow_mut().move_cursor(Vec2i::new(0, 1));
            } else {
                // on another one
                let cursor = self.list.borrow().get_cursor_id() as usize;
                set_press(&self.mappings[cursor]);
            }
        } else {
            // only configuring one row, so stop
            self.configuring_row.set(false);
        }
    }
}

/// MiSTer mode (not ES): writes Main_MiSTer's mapping of the saved
/// joystick (`input_manager::mister_map`) behind the busy popup (SD card
/// writes off the UI thread), then finishes OK: the callback, the screen
/// closed, and a message box saying which button opens Main's OSD and
/// which inputs Main's mapping cannot hold.
#[cfg(any(feature = "mister-system", test))]
fn save_main_mapping(
    job: input_manager::mister_map::SaveJob,
    id: ComponentId,
    ok_callback: Option<OkCallback>,
) {
    use crate::app::guis::gui_loading::GuiLoading;

    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| job.run(),
        Some(Box::new(move |result: std::io::Result<_>| {
            let text = match result {
                Ok(saved) => main_mapping_saved_text(&saved),
                Err(e) => {
                    log::error!("Could not save Main_MiSTer's mapping: {e}");
                    string_util::to_upper(&locale::fmt(
                        tr("Could not save the mapping for MiSTer cores: {}"),
                        &[&e],
                    ))
                }
            };
            if let Some(ok_callback) = &ok_callback {
                ok_callback();
            }
            // delete this
            window::remove_gui(id);
            // after what the callback queued
            window::defer(move || {
                window::push_gui(gui_component::make(GuiMsgBox::new(&text)));
            });
        })),
    )));
}

/// The text of the message box after Main's mapping was written.
#[cfg(any(feature = "mister-system", test))]
fn main_mapping_saved_text(saved: &input_manager::mister_map::Saved) -> String {
    use crate::app::mister::system::input_map::convert::SkipReason;

    let mut text = locale::fmt(
        tr("CONTROLLER MAPPING ALSO SAVED FOR MISTER CORES.\nOSD MENU: {}"),
        &[&saved.osd_label()],
    );
    let skipped = &saved.conversion.skipped;
    for (reason, what) in [
        (SkipReason::NoSlot, tr("NOT IN MISTER'S MAPPING")),
        (
            SkipReason::AlreadyMapped,
            tr("SAME INPUT AS ANOTHER BUTTON"),
        ),
        (SkipReason::NeverFires, tr("AXIS DIRECTION MISTER IGNORES")),
        (
            SkipReason::KeyboardCode,
            tr("SEEN AS A KEYBOARD KEY BY MISTER"),
        ),
        (SkipReason::Diagonal, tr("DIAGONAL")),
        (SkipReason::NotOnDevice, tr("NOT ON THIS DEVICE")),
        (SkipReason::NotJoystick, tr("NOT A JOYSTICK INPUT")),
    ] {
        let names: Vec<&str> = skipped
            .iter()
            // ES's "no hotkey" answer (a keyboard key 0) is not an omission
            .filter(|s| {
                s.reason == reason
                    && !(s.reason == SkipReason::NotJoystick && s.name == "hotkeyenable")
            })
            .map(|s| {
                GUI_INPUT_CONFIG_LIST
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(s.name))
                    .map_or(s.name, |e| tr_ctx("joystick", e.disp_name))
            })
            .collect();
        if !names.is_empty() {
            text += "\n";
            text += &locale::fmt(tr("IGNORED ({}): {}"), &[&what, &names.join(", ")]);
        }
    }
    text
}

/// `setPress`: set text to "PRESS ANYTHING" + not greyed out.
fn set_press(text: &Rc<RefCell<TextComponent>>) {
    let mut text = text.borrow_mut();
    text.set_text(tr("PRESS ANYTHING"));
    text.set_color(0x656565FF);
}

/// `setNotDefined`: set text to -NOT DEFINED- + greyed out.
fn set_not_defined(text: &Rc<RefCell<TextComponent>>) {
    let mut text = text.borrow_mut();
    text.set_text(tr("-NOT DEFINED-"));
    text.set_color(0x999999FF);
}

/// `setAssignedTo`: set text to "BUTTON 2"/"AXIS 2+", etc.
fn set_assigned_to(text: &Rc<RefCell<TextComponent>>, input: Input) {
    let mut text = text.borrow_mut();
    text.set_text(&string_util::to_upper(&input.string()));
    text.set_color(0x777777FF);
}

/// `error`: set text to "msg" + not greyed out.
///
/// ES quirk: `msg` is ignored, the text is always "ALREADY TAKEN".
fn error(text: &Rc<RefCell<TextComponent>>, _msg: &str) {
    let mut text = text.borrow_mut();
    text.set_text(tr("ALREADY TAKEN"));
    text.set_color(0x656565FF);
}

impl State {
    /// `assign`.
    fn assign(&self, mut input: Input, input_id: usize) -> bool {
        // input is from InputConfig* mTargetConfig

        // if this input is mapped to something other than "nothing" or the current row, error
        // (if it's the same as what it was before, allow it)
        let name = entry(input_id).name;
        if !self.target_config.get_mapped_to(input).is_empty()
            && !self.target_config.is_mapped_to(name, input)
            && name != "HotKeyEnable"
        {
            error(&self.mappings[input_id], "Already mapped!");
            return false;
        }

        set_assigned_to(&self.mappings[input_id], input);

        input.configured = true;
        self.target_config.map_input(name, input);

        log::info!("  Mapping [{}] -> {name}", input.string());

        true
    }

    /// `clearAssignment`.
    fn clear_assignment(&self, input_id: usize) {
        self.target_config.unmap_input(entry(input_id).name);
    }

    /// `filterTrigger`.
    #[cfg(target_os = "linux")]
    fn filter_trigger(&self, input: Input, config: &InputConfig, input_id: usize) -> bool {
        // on Linux, some gamepads return both an analog axis and a digital button for the trigger;
        // we want the analog axis only, so this function removes the button press event
        let name = config.get_device_name();
        let is_playstation =
            // match PlayStation joystick with 6 axes only
            name.contains("PLAYSTATION")
            || name.contains("Sony Interactive") // Official dualshock 4
            || name.contains("PS3 Ga")
            || name.contains("PS(R) Ga")
            // BigBen kid's PS3 gamepad 146b:0902, matched on SDL GUID because its name "Bigben Interactive Bigben Game Pad" may be too generic
            // ES bug fixed: ES compares whole GUIDs, which differ between
            // SDL versions by the name CRC of bytes 2-3 (this one never
            // matches with SDL 2.26 or later, the Anbernic one only with
            // them); the CRC is ignored on both sides.
            || input_manager::guid_eq_ignoring_crc(config.get_device_guid_string(), "030000006b1400000209000011010000");
        let is_anbernic = input_manager::guid_eq_ignoring_crc(
            config.get_device_guid_string(),
            "03004ab1020500000913000010010000",
        ); // Anbernic RG P01 has same issue

        if (is_playstation || is_anbernic)
            && input_manager::get_axis_count_by_device(config.get_device_id()) == 6
        {
            // digital triggers are unwanted
            if ((is_playstation && (input.id == 6 || input.id == 7))
                || (is_anbernic && (input.id == 8 || input.id == 9)))
                && input.r#type == InputType::Button
            {
                self.holding_input.set(false);
                return true;
            }
        }

        let generic_trigger = !is_anbernic && (input.id == 2 || input.id == 5);
        let anbernic_trigger = is_anbernic && (input.id == 4 || input.id == 5);
        // ignore negative pole for axes only when triggers are being configured
        if input.r#type == InputType::Axis && (generic_trigger || anbernic_trigger) {
            if entry(input_id).name.contains("Trigger") {
                if input.value == 1 {
                    self.skip_axis.set(true);
                } else if input.value == -1 {
                    return true;
                }
            } else if self.skip_axis.get() {
                self.skip_axis.set(false);
                return true;
            }
        }

        false
    }

    /// `filterTrigger`: only Linux filters.
    #[cfg(not(target_os = "linux"))]
    fn filter_trigger(&self, _input: Input, _config: &InputConfig, _input_id: usize) -> bool {
        false
    }
}

#[cfg(test)]
mod tests;
