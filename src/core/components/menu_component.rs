//! Port of `es-core/src/components/MenuComponent.{h,cpp}`.
//!
//! The standard menu window: a `:/frame.png` background, a title, a
//! [`ComponentList`] of rows and an optional row of buttons, laid out in a
//! 1x3 [`ComponentGrid`].
//!
//! # Settings-menu framework (Batocera, features A4, P9 and P10)
//!
//! For the new menus, on top of ES's menu:
//!
//! * row builders: [`MenuComponent::add_with_description`] (a label with a
//!   description line, [`MultiLineMenuEntry`]), [`MenuComponent::add_entry`]
//!   (a plain entry, optionally with a submenu arrow), group headers,
//!   user data per row, removal and clearing of rows;
//! * a subtitle under the title ([`MenuComponent::set_subtitle`]);
//! * tabs between the title and the list ([`MenuComponent::new_tabbed`]):
//!   the grid then has 4 rows (title, tabs, list, buttons) and LEFT/RIGHT
//!   switch tabs while the list has the focus;
//! * a maximum height ([`MenuComponent::set_max_height`]).
//!
//! A menu built as ES builds it keeps ES's grid, sizes and look: the tabs,
//! the subtitle header and the description rows exist only in the menus
//! that use them.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::button_component::ButtonComponent;
use super::component_grid::ComponentGrid;
use super::component_grid::grid_flags::{BORDER_BOTTOM, UpdateType};
use super::component_list::{ComponentList, ComponentListRow};
use super::component_tab::ComponentTab;
use super::i_list::IListComponent;
use super::image_component::ImageComponent;
use super::menu_theme::menu_theme;
use super::multi_line_menu_entry::MultiLineMenuEntry;
use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig, InputType};
use crate::core::locale;
use crate::core::math::{self, Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::renderer::effects::MenuShaderLayer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING, Font};
use crate::core::theme_data;
use crate::core::utils::string_util;
use crate::core::window;

const BUTTON_GRID_VERT_PADDING: i32 = 32;
const BUTTON_GRID_HORIZ_PADDING: i32 = 10;

/// `TITLE_VERT_PADDING`.
pub fn title_vert_padding() -> f32 {
    renderer::get_screen_height() as f32 * 0.0637
}

/// `TITLE_WITHSUB_VERT_PADDING` (Batocera): the title's padding when a
/// subtitle follows.
pub fn title_with_sub_vert_padding() -> f32 {
    renderer::get_screen_height() as f32 * 0.05
}

/// `SUBTITLE_VERT_PADDING` (Batocera): the padding under a subtitle.
pub fn subtitle_vert_padding() -> f32 {
    renderer::get_screen_height() as f32 * 0.019
}

/// `Font::get(FONT_SIZE_MEDIUM)` (Batocera: the menu theme's `Text.font`,
/// the same font by default).
fn font_medium() -> Rc<Font> {
    menu_theme().text_font()
}

/// The title and the subtitle under it (Batocera's `mHeaderGrid`), in the
/// title's grid cell while the menu has a subtitle.
struct MenuHeader {
    base: GuiComponentBase,
    title: Rc<RefCell<TextComponent>>,
    subtitle: Rc<RefCell<TextComponent>>,
}

impl MenuHeader {
    /// The title's part: its letter height and padding.
    fn title_part_height(&self) -> f32 {
        self.title
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height())
            + title_with_sub_vert_padding()
    }
}

impl GuiComponent for MenuHeader {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let title_h = self.title_part_height();
        {
            let mut t = self.title.borrow_mut();
            t.set_position(0.0, 0.0, 0.0);
            t.set_size(size.x, title_h);
        }
        let mut s = self.subtitle.borrow_mut();
        s.set_position(0.0, title_h, 0.0);
        s.set_size(size.x, 0.0);
    }
}

/// `std::function<void()>` of `setOnTabIndexChanged`.
pub type TabIndexChangedCallback = Rc<dyn Fn()>;

/// The tabs of a tabbed menu (Batocera's `mTabs`, `mTabIndex`,
/// `mOnTabIndexChanged`).
struct MenuTabs {
    tabs: Rc<RefCell<ComponentTab>>,
    tab_index: Rc<Cell<i32>>,
    on_tab_index_changed: Rc<RefCell<Option<TabIndexChangedCallback>>>,
}

/// `class MenuComponent`.
pub struct MenuComponent {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    list: Rc<RefCell<ComponentList>>,
    button_grid: Option<Rc<RefCell<ComponentGrid>>>,
    buttons: Vec<Rc<RefCell<ButtonComponent>>>,

    /// The title and subtitle, while there is a subtitle (Batocera).
    header: Option<Rc<RefCell<MenuHeader>>>,
    /// The tabs of a tabbed menu (Batocera).
    tabs: Option<MenuTabs>,
    /// `mMaxHeight` (Batocera): 0 = 75 % of the screen.
    max_height: f32,
    /// The menu theme's `menuShader` (Batocera's
    /// `mBackground.setPostProcessShader`): what is drawn under the frame,
    /// blurred once. Inactive without one (every RetroPie theme).
    menu_shader: MenuFrameShader,
}

/// ES's frame image (the menu theme's default frame): opaque over the
/// frame's inside, where the `menuShader` layer is drawn.
const FRAME_PATH: &str = ":/frame.png";

/// Batocera's post-process shader of a menu or popup frame
/// (`NinePatchComponent::setPostProcessShader(Background.menuShader)`, on
/// `MenuComponent`, `GuiMsgBox`, the text-edit popups...): what is drawn
/// under the frame's inside, processed once by the menu theme's
/// `menuShader` and drawn under the frame ([`MenuShaderLayer`], computed
/// again only when the frame moves or changes size). Inactive without a
/// `menuShader` the software renderer renders: one `None` test per draw.
#[derive(Default)]
pub struct MenuFrameShader(Option<Box<MenuShaderLayer>>);

impl MenuFrameShader {
    /// The menu theme's `menuShader`, if any.
    pub fn from_menu_theme() -> Self {
        Self(
            theme_data::menu::get_menu_theme()
                .background
                .menu_shader
                .as_ref()
                .and_then(|s| MenuShaderLayer::from_shader(&s.path, &s.parameters))
                .map(Box::new),
        )
    }

    /// Whether there is a shader.
    pub fn is_active(&self) -> bool {
        self.0.is_some()
    }

    /// The layer (`None` without a shader).
    pub fn layer(&self) -> Option<&MenuShaderLayer> {
        self.0.as_deref()
    }

    /// Batocera's `NinePatchComponent::render` post-process part, before
    /// `frame` is drawn (`parent_trans`: the transform of the frame's
    /// parent). Skipped while the frame hides it entirely: ES's frame
    /// image, opaque over the frame's inside, with opaque colors and
    /// opacity (Batocera computes it there too; nothing of it shows).
    pub fn render(&mut self, frame: &mut NinePatchComponent, parent_trans: &Transform) {
        let Some(layer) = self.0.as_deref_mut() else {
            return;
        };
        if !frame.is_visible() {
            return;
        }
        let opacity = frame.get_opacity();
        let opaque = opacity == 255
            && frame.get_image_path() == FRAME_PATH
            && frame
                .vertices()
                .is_some_and(|v| v.iter().all(|v| v.col & 0xFF == 0xFF));
        if opaque {
            layer.reset();
            return;
        }
        let t = *parent_trans * frame.get_transform();
        let size = frame.get_size();
        let top_left = t * Vec3::ZERO;
        let bottom_right = t * Vec3::new(size.x, size.y, 0.0);
        layer.render(
            Vec2::new(top_left.x, top_left.y),
            Vec2::new(bottom_right.x - top_left.x, bottom_right.y - top_left.y),
            frame.get_corner_size(),
            opacity,
        );
    }
}

impl MenuComponent {
    /// `MenuComponent(window, title)` with the default title font
    /// (`Font::get(FONT_SIZE_LARGE)`, Batocera: the menu theme's).
    pub fn new(title: &str) -> Self {
        Self::new_ex(title, menu_theme().title_font())
    }

    /// `MenuComponent(window, title, titleFont)`. Batocera ignores
    /// `titleFont` and takes the menu theme's title font: so does a
    /// `batocera` menu theme here.
    pub fn new_ex(title: &str, title_font: Rc<Font>) -> Self {
        Self::build(title, title_font, false)
    }

    /// `MenuComponent(window, title, titleFont, subTitle, tabbedUI = true)`
    /// (Batocera): a menu with a row of tabs between its title and its
    /// list (see [`add_tab`](Self::add_tab)).
    pub fn new_tabbed(title: &str) -> Self {
        Self::build(title, menu_theme().title_font(), true)
    }

    fn build(title: &str, title_font: Rc<Font>, tabbed: bool) -> Self {
        let theme = menu_theme();
        let title_font = if theme.themed {
            theme.title_font()
        } else {
            title_font
        };
        let background = gui_component::make(NinePatchComponent::new(""));
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(
            1,
            if tabbed { 4 } else { 3 },
        )));

        let mut base = GuiComponentBase::new();
        base.add_child(background.clone());
        base.add_child(grid.clone());

        // Batocera: the menu theme's frame (ES's `:/frame.png` by default)
        theme.apply_frame(&mut background.borrow_mut());

        // Batocera: the menu theme's post-process shader of the frame
        let menu_shader = MenuFrameShader::from_menu_theme();

        // set up title
        let title_cmp = gui_component::make(TextComponent::new());
        {
            let mut t = title_cmp.borrow_mut();
            t.set_horizontal_alignment(Alignment::Center);
            t.set_color(theme.title_color);
            // Batocera: a title background in the title's selector color
            if theme.title_selector_color != 0x555555FF {
                t.set_background_color(theme.title_selector_color);
                t.set_render_background(true);
            }
        }

        // set up list which will never change (externally, anyway)
        let list = ComponentList::new();

        let tabs = tabbed.then(|| {
            // Tabs
            let tabs = gui_component::make(ComponentTab::new());
            let tab_index = Rc::new(Cell::new(0));
            let on_tab_index_changed: Rc<RefCell<Option<TabIndexChangedCallback>>> =
                Rc::new(RefCell::new(None));

            // The tabs call back while they handle the input, the menu
            // (and the GUI owning it) borrowed up the stack: the menu's
            // callback runs right after the event (`window::defer`), when
            // it can rebuild the menu.
            let weak: Weak<RefCell<ComponentTab>> = Rc::downgrade(&tabs);
            let index = tab_index.clone();
            let callback = on_tab_index_changed.clone();
            tabs.borrow_mut()
                .set_cursor_changed_callback(Some(Rc::new(move |_state| {
                    let weak = weak.clone();
                    let index = index.clone();
                    let callback = callback.clone();
                    window::defer(move || {
                        let Some(tabs) = weak.upgrade() else {
                            return;
                        };
                        let idx = tabs.borrow().get_cursor_id();
                        if index.get() != idx {
                            index.set(idx);
                            // OnTabChanged(idx)
                            let cb = callback.borrow().clone();
                            if let Some(cb) = cb {
                                cb();
                            }
                        }
                    });
                })));
            MenuTabs {
                tabs,
                tab_index,
                on_tab_index_changed,
            }
        });

        let mut menu = Self {
            base,
            background,
            grid,
            title: title_cmp,
            list,
            button_grid: None,
            buttons: Vec::new(),
            header: None,
            tabs,
            max_height: 0.0,
            menu_shader,
        };

        menu.set_title(title, title_font);
        menu.grid
            .borrow_mut()
            .set_entry(menu.title.clone(), Vec2i::new(0, 0), false, true);

        if let Some(tabs) = &menu.tabs {
            menu.grid.borrow_mut().set_entry_ex(
                tabs.tabs.clone(),
                Vec2i::new(0, 1),
                false,
                true,
                Vec2i::new(1, 1),
                BORDER_BOTTOM,
                UpdateType::Always,
            );
        }

        let list_row = menu.list_row();
        menu.grid
            .borrow_mut()
            .set_entry(menu.list.clone(), Vec2i::new(0, list_row), true, true);

        menu.update_grid();
        menu.update_size();

        menu.grid.borrow_mut().reset_cursor();
        menu
    }

    /// The grid row of the list: 1, or 2 below the tabs.
    fn list_row(&self) -> i32 {
        if self.tabs.is_some() { 2 } else { 1 }
    }

    /// The grid row of the buttons: 2, or 3 below the tabs.
    fn button_row(&self) -> i32 {
        self.list_row() + 1
    }

    /// `setTitle`.
    pub fn set_title(&mut self, title: &str, font: Rc<Font>) {
        let mut t = self.title.borrow_mut();
        t.set_text(&string_util::to_upper(title));
        t.set_font(Some(font));
    }

    /// `setSubTitle` (Batocera): a line (or more) of small text under the
    /// title, e.g. the folder a file browser shows; empty removes it.
    ///
    /// Lean: the subtitle is laid out at the menu's width (Batocera
    /// measures it at 88 % of the screen width, wider than the menu, and
    /// cuts what then does not fit).
    pub fn set_subtitle(&mut self, text: &str) {
        if text.is_empty() {
            if let Some(header) = self.header.take() {
                let header_ref: ComponentRef = header.clone();
                self.grid.borrow_mut().remove_entry(&header_ref);
                let title: ComponentRef = self.title.clone();
                header.borrow_mut().base.remove_child(&title);
                self.grid
                    .borrow_mut()
                    .set_entry(self.title.clone(), Vec2i::new(0, 0), false, true);
                self.update_size();
            }
            return;
        }

        if self.header.is_none() {
            let theme = menu_theme();
            let subtitle = gui_component::make(TextComponent::with_text(
                "",
                theme.text_small_font(),
                theme.text_small_color,
                Alignment::Center,
            ));
            {
                let mut s = subtitle.borrow_mut();
                s.set_vertical_alignment(Alignment::Top);
                s.set_line_spacing(1.1);
            }

            let title: ComponentRef = self.title.clone();
            self.grid.borrow_mut().remove_entry(&title);

            let mut header = MenuHeader {
                base: GuiComponentBase::new(),
                title: self.title.clone(),
                subtitle: subtitle.clone(),
            };
            header.base.add_child(self.title.clone());
            header.base.add_child(subtitle);
            let header = gui_component::make(header);
            self.grid
                .borrow_mut()
                .set_entry(header.clone(), Vec2i::new(0, 0), false, true);
            self.header = Some(header);
        }

        let width = self.menu_width();
        if let Some(header) = &self.header {
            let header = header.borrow();
            let mut s = header.subtitle.borrow_mut();
            s.set_text(text);
            s.set_size(width, 0.0);
        }

        self.update_size();
    }

    /// The subtitle's text, if there is one.
    pub fn subtitle(&self) -> Option<String> {
        self.header
            .as_ref()
            .map(|h| h.borrow().subtitle.borrow().text().to_owned())
    }

    /// `TITLE_HEIGHT`.
    fn title_height(&self) -> f32 {
        let letter_height = self
            .title
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        match &self.header {
            None => letter_height + title_vert_padding(),
            Some(header) => {
                letter_height
                    + title_with_sub_vert_padding()
                    + header.borrow().subtitle.borrow().get_size().y
                    + subtitle_vert_padding()
            }
        }
    }

    /// `getTitleHeight` (Batocera).
    pub fn get_title_height(&self) -> f32 {
        self.title_height()
    }

    /// The height of the tab row: two title letters, when there are tabs.
    fn tabs_height(&self) -> f32 {
        match &self.tabs {
            Some(t) if t.tabs.borrow().size() != 0 => {
                self.title
                    .borrow()
                    .get_font()
                    .map_or(0.0, |f| f.get_letter_height())
                    * 2.0
            }
            _ => 0.0,
        }
    }

    /// `getButtonGridHeight`.
    fn get_button_grid_height(&self) -> f32 {
        match &self.button_grid {
            Some(g) => g.borrow().get_size().y,
            None => {
                font_medium().get_height(DEFAULT_LINE_SPACING) + BUTTON_GRID_VERT_PADDING as f32
            }
        }
    }

    /// The menu width: `min(screen height, 90 % of the screen width)`.
    fn menu_width(&self) -> f32 {
        (renderer::get_screen_height()).min((renderer::get_screen_width() as f32 * 0.90) as i32)
            as f32
    }

    /// `updateSize`.
    pub fn update_size(&mut self) {
        let max_height = if self.max_height <= 0.0 {
            renderer::get_screen_height() as f32 * 0.75
        } else {
            self.max_height
        };
        let mut height = self.title_height()
            + self.list.borrow().get_total_row_height()
            + self.get_button_grid_height()
            + 2.0;
        // (Batocera) the tab row
        height += self.tabs_height();
        if height > max_height {
            height = self.title_height() + self.get_button_grid_height();
            let list = self.list.borrow();
            let mut i = 0;
            while i < list.size() {
                let row_height = list.get_row_height(i);
                if height + row_height < max_height {
                    height += row_height;
                } else {
                    break;
                }
                i += 1;
            }
        }

        let width = self.menu_width();
        self.set_size(width, height);
    }

    /// `setMaxHeight` (Batocera).
    pub fn set_max_height(&mut self, max_height: f32) {
        if self.max_height == max_height {
            return;
        }

        self.max_height = max_height;
        self.update_size();
    }

    /// `addRow(row, setCursorHere = false)`.
    pub fn add_row(&mut self, row: &ComponentListRow, set_cursor_here: bool) {
        self.list.borrow_mut().add_row(row, set_cursor_here);
        self.update_size();
    }

    /// `addRow(row, setCursorHere, doUpdateSize, userData)` (Batocera).
    ///
    /// Lean: without `do_update_size`, the row is not laid out either
    /// (Batocera lays out each row, summing the heights of the rows above
    /// it: quadratic in a long file list); the size the caller sets next
    /// lays out the whole list once.
    pub fn add_row_ex(
        &mut self,
        row: &ComponentListRow,
        set_cursor_here: bool,
        do_update_size: bool,
        user_data: &str,
    ) {
        self.list
            .borrow_mut()
            .add_row_ex(row, set_cursor_here, do_update_size, user_data);
        if do_update_size {
            self.update_size();
        }
    }

    /// `addWithLabel(label, comp, setCursorHere = false,
    /// invert_when_selected = true)`.
    pub fn add_with_label(
        &mut self,
        label: &str,
        comp: ComponentRef,
        set_cursor_here: bool,
        invert_when_selected: bool,
    ) {
        let mut row = ComponentListRow::new();
        row.add_element(
            gui_component::make(TextComponent::with_text(
                &string_util::to_upper(label),
                font_medium(),
                menu_theme().text_color,
                Alignment::start(),
            )),
            true,
            true,
        );
        row.add_element(comp, false, invert_when_selected);
        self.add_row(&row, set_cursor_here);
    }

    /// `addWithLabel(label, comp, func, iconName, setCursorHere)`
    /// (Batocera): the component is optional, and A on the row runs
    /// `func`.
    pub fn add_with_label_func(
        &mut self,
        label: &str,
        comp: Option<ComponentRef>,
        func: Option<Rc<dyn Fn()>>,
        set_cursor_here: bool,
    ) {
        self.add_with_description(label, "", comp, func, set_cursor_here, false, "", true);
    }

    /// `addWithDescription(label, description, comp, func, iconName,
    /// setCursorHere, multiLine, userData, doUpdateSize)` (Batocera): the
    /// uppercase label, with `description` under it when not empty
    /// ([`MultiLineMenuEntry`]), then `comp`; A on the row runs `func`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_with_description(
        &mut self,
        label: &str,
        description: &str,
        comp: Option<ComponentRef>,
        func: Option<Rc<dyn Fn()>>,
        set_cursor_here: bool,
        multi_line: bool,
        user_data: &str,
        do_update_size: bool,
    ) {
        let theme = menu_theme();

        let mut row = ComponentListRow::new();

        if !description.is_empty() {
            // Lean: Batocera updates every row of the list each frame
            // (`UPDATE_ALWAYS`) for the scrolling description, which only
            // scrolls on the selected row, the one ES updates.
            row.add_element(
                gui_component::make(MultiLineMenuEntry::new(
                    &string_util::to_upper(label),
                    description,
                    multi_line,
                )),
                true,
                true,
            );
            // the entry is not the rightmost element: it learns that its
            // row is selected like every element does in Batocera
            row.focus_all_elements = true;
        } else {
            row.add_element(
                gui_component::make(TextComponent::with_text(
                    &string_util::to_upper(label),
                    theme.text_font(),
                    theme.text_color,
                    Alignment::start(),
                )),
                true,
                true,
            );
        }

        if let Some(comp) = comp {
            row.add_element(comp, false, true);
        }

        if let Some(func) = func {
            row.make_accept_input_handler(move || func());
        }

        self.add_row_ex(&row, set_cursor_here, do_update_size, user_data);
    }

    /// `addEntry(name, add_arrow, func, iconName, setCursorHere,
    /// onButtonRelease, userData, doUpdateSize)` (Batocera): an entry
    /// (not uppercased), with a submenu arrow when `add_arrow`; A (or its
    /// release) runs `func`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_entry(
        &mut self,
        name: &str,
        add_arrow: bool,
        func: Option<Rc<dyn Fn()>>,
        set_cursor_here: bool,
        on_button_release: bool,
        user_data: &str,
        do_update_size: bool,
    ) {
        let theme = menu_theme();

        // populate the list
        let mut row = ComponentListRow::new();

        row.add_element(
            gui_component::make(TextComponent::with_text(
                name,
                theme.text_font(),
                theme.text_color,
                Alignment::start(),
            )),
            true,
            true,
        );

        if add_arrow {
            row.add_element(make_arrow(), false, true);
        }

        if let Some(func) = func {
            row.make_accept_input_handler_ex(move || func(), on_button_release);
        }

        self.add_row_ex(&row, set_cursor_here, do_update_size, user_data);
    }

    /// `addGroup(label, forceVisible = false, doUpdateSize = true)`
    /// (Batocera).
    pub fn add_group(&mut self, label: &str, force_visible: bool, do_update_size: bool) {
        self.list.borrow_mut().add_group(label, force_visible);
        if do_update_size {
            self.update_size();
        }
    }

    /// `removeLastRowIfGroup(doUpdateSize = true)` (Batocera).
    pub fn remove_last_row_if_group(&mut self, do_update_size: bool) {
        self.list.borrow_mut().remove_last_row_if_group();
        if do_update_size {
            self.update_size();
        }
    }

    /// `removeEntry(userData, doUpdateSize = true)` (Batocera).
    pub fn remove_entry(&mut self, user_data: &str, do_update_size: bool) {
        self.list.borrow_mut().remove_row(user_data);
        if do_update_size {
            self.update_size();
        }
    }

    /// `clear` (Batocera): removes every row (the size is kept until the
    /// next `updateSize`).
    pub fn clear(&mut self) {
        self.list.borrow_mut().clear_rows();
    }

    /// `size` (Batocera): the number of rows.
    pub fn size(&self) -> i32 {
        self.list.borrow().size()
    }

    /// `getCursorIndex` (Batocera).
    pub fn get_cursor_index(&self) -> i32 {
        self.list.borrow().get_cursor_id()
    }

    /// `getSelected` (Batocera): the user data of the selected row.
    pub fn get_selected(&self) -> String {
        self.list.borrow().get_selected_user_data()
    }

    /// `addButton`.
    pub fn add_button(&mut self, name: &str, help_text: &str, callback: impl Fn() + 'static) {
        self.buttons.push(gui_component::make(ButtonComponent::new(
            &string_util::to_upper(name),
            help_text,
            Some(Rc::new(callback)),
        )));
        self.update_grid();
        self.update_size();
    }

    /// `clearButtons` (Batocera).
    pub fn clear_buttons(&mut self) {
        self.buttons.clear();
        self.update_grid();
        self.update_size();
    }

    /// `updateGrid`.
    fn update_grid(&mut self) {
        if let Some(button_grid) = &self.button_grid {
            let button_grid: ComponentRef = button_grid.clone();
            self.grid.borrow_mut().remove_entry(&button_grid);
        }

        self.button_grid = None;

        if !self.buttons.is_empty() {
            let button_grid = make_button_grid(&self.buttons);
            let row = self.button_row();
            self.grid
                .borrow_mut()
                .set_entry(button_grid.clone(), Vec2i::new(0, row), true, false);
            self.button_grid = Some(button_grid);
        }
    }

    /// `setCursorToList`.
    pub fn set_cursor_to_list(&mut self) {
        let list: ComponentRef = self.list.clone();
        self.grid.borrow_mut().set_cursor_to(&list);
    }

    /// `setCursorToButtons` (Batocera: nothing without buttons).
    pub fn set_cursor_to_buttons(&mut self) {
        let Some(button_grid) = self.button_grid.clone() else {
            return;
        };
        let button_grid: ComponentRef = button_grid;
        self.grid.borrow_mut().set_cursor_to(&button_grid);
    }

    /// `isCursorToButtons` (Batocera).
    pub fn is_cursor_to_buttons(&self) -> bool {
        let Some(button_grid) = &self.button_grid else {
            return false;
        };
        let button_grid: ComponentRef = button_grid.clone();
        self.grid
            .borrow()
            .get_selected_component()
            .is_some_and(|c| Rc::ptr_eq(&c, &button_grid))
    }

    /// `addTab(label, value = "", setCursorHere = false)` (Batocera): only
    /// in a tabbed menu.
    pub fn add_tab(&mut self, label: &str, value: &str, set_cursor_here: bool) {
        let Some(tabs) = &self.tabs else {
            return;
        };
        let was_empty = tabs.tabs.borrow().size() == 0;
        tabs.tabs
            .borrow_mut()
            .add_tab(label, value, set_cursor_here);
        if was_empty {
            // the tab row appears
            self.update_size();
        }
    }

    /// `setOnTabIndexChanged` (Batocera): `callback` runs after the event
    /// that changed the tab.
    pub fn set_on_tab_index_changed(&mut self, callback: Option<TabIndexChangedCallback>) {
        if let Some(tabs) = &self.tabs {
            *tabs.on_tab_index_changed.borrow_mut() = callback;
        }
    }

    /// `getTabIndex` (Batocera).
    pub fn get_tab_index(&self) -> i32 {
        self.tabs.as_ref().map_or(0, |t| t.tab_index.get())
    }

    /// `mTabs`.
    pub fn tabs(&self) -> Option<&Rc<RefCell<ComponentTab>>> {
        self.tabs.as_ref().map(|t| &t.tabs)
    }

    /// `mList`.
    pub fn list(&self) -> &Rc<RefCell<ComponentList>> {
        &self.list
    }

    /// `mButtonGrid`.
    pub fn get_button_grid(&self) -> Option<&Rc<RefCell<ComponentGrid>>> {
        self.button_grid.as_ref()
    }

    /// `mButtons`.
    pub fn buttons(&self) -> &[Rc<RefCell<ButtonComponent>>] {
        &self.buttons
    }

    /// `mTitle`.
    pub fn title(&self) -> &Rc<RefCell<TextComponent>> {
        &self.title
    }

    /// `mGrid`.
    pub fn grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.grid
    }

    /// `mBackground`: the menu theme's frame (ES's `:/frame.png` by
    /// default, over which the `menuShader` layer is skipped while its
    /// colors are opaque).
    pub fn background(&self) -> &Rc<RefCell<NinePatchComponent>> {
        &self.background
    }

    /// The `menuShader` layer drawn under the frame (`None` without one).
    pub fn menu_shader(&self) -> Option<&MenuShaderLayer> {
        self.menu_shader.layer()
    }
}

impl GuiComponent for MenuComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        // update grid row/col sizes
        let title_height = self.title_height();
        let button_grid_height = self.get_button_grid_height();
        let tabs_height = self.tabs_height();
        let button_row = self.button_row();
        let mut grid = self.grid.borrow_mut();
        grid.set_row_height_perc(0, title_height / size.y, true);
        if self.tabs.is_some() {
            // (Batocera) a hairline row while there are no tabs
            let h = if tabs_height > 0.0 {
                tabs_height
            } else {
                0.00001
            };
            grid.set_row_height_perc(1, h / size.y, true);
        }
        grid.set_row_height_perc(button_row, button_grid_height / size.y, true);

        grid.set_size_v(size);
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` drawn under
    /// the frame (nothing more without one).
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

    /// `input` (Batocera): LEFT/RIGHT switch tabs, unless the buttons have
    /// the focus. ES's menus have no tabs: `GuiComponent::input`.
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if let Some(tabs) = &self.tabs {
            let has_tabs = tabs.tabs.borrow().size() != 0;
            if has_tabs
                && !self.is_cursor_to_buttons()
                && (config.is_mapped_like("left", input) || config.is_mapped_like("right", input))
            {
                let ret = tabs.tabs.borrow_mut().input(config, input);

                if input.r#type != InputType::Hat || input.value != 0 {
                    return ret;
                }

                // continue processing if the HAT value was reset to 0
            }
        }

        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.grid.borrow_mut().get_help_prompts()
    }
}

/// Batocera's `MenuComponent::onShow` (T1), run when a GUI is pushed while
/// the screen reader is on (Batocera's `pushGui` calls `onShow`, ES's
/// does not): the selected row of each menu in `gui` is said.
pub fn say_shown_menus(gui: &ComponentRef) {
    let Ok(g) = gui.try_borrow() else {
        return;
    };
    if let Some(menu) = g.as_any().downcast_ref::<MenuComponent>() {
        if let Ok(mut list) = menu.list().try_borrow_mut() {
            list.say_selected_line();
        }
        return;
    }
    for child in &g.base().children {
        say_shown_menus(child);
    }
}

/// `makeButtonGrid`.
pub fn make_button_grid(buttons: &[Rc<RefCell<ButtonComponent>>]) -> Rc<RefCell<ComponentGrid>> {
    let mut button_grid = ComponentGrid::new(Vec2i::new(buttons.len() as i32, 2));

    let mut button_grid_width = BUTTON_GRID_HORIZ_PADDING as f32 * buttons.len() as f32; // initialize to padding
    for (i, b) in buttons.iter().enumerate() {
        button_grid.set_entry(b.clone(), Vec2i::new(i as i32, 0), true, false);
        button_grid_width += b.borrow().get_size().x;
    }
    for (i, b) in buttons.iter().enumerate() {
        let w = b.borrow().get_size().x;
        button_grid.set_col_width_perc(
            i as i32,
            (w + BUTTON_GRID_HORIZ_PADDING as f32) / button_grid_width,
            true,
        );
    }

    let height = buttons[0].borrow().get_size().y + BUTTON_GRID_VERT_PADDING as f32 + 2.0;
    button_grid.set_size(button_grid_width, height);
    let h = button_grid.get_size().y;
    button_grid.set_row_height_perc(1, 2.0 / h, true); // spacer row to deal with dropshadow to make buttons look centered

    gui_component::make(button_grid)
}

/// `makeArrow`.
pub fn make_arrow() -> Rc<RefCell<ImageComponent>> {
    let bracket = gui_component::make(ImageComponent::new());
    {
        let mut b = bracket.borrow_mut();
        // Batocera: the menu theme's arrow, tinted with the text color
        let theme = menu_theme();
        b.set_image(&theme.icon_arrow, false);
        if theme.themed {
            b.set_color_shift(theme.text_color);
        }
        b.set_resize(0.0, math::round(theme.text_font().get_letter_height()));
        // Batocera (T3): the arrow points left in RTL
        if locale::is_rtl() {
            b.set_flip_x(true);
        }
    }
    bracket
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::core::components::test_util;
    use crate::core::gui_component::BasicComponent;

    fn row(h: f32) -> ComponentListRow {
        let c = gui_component::make(BasicComponent::default());
        c.borrow_mut().set_size(10.0, h);
        let mut r = ComponentListRow::new();
        r.add_element(c, false, true);
        r
    }

    #[test]
    fn size_follows_rows_and_caps_at_three_quarters_of_the_screen() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut m = MenuComponent::new("settings");
        assert_eq!(m.title().borrow().text(), "SETTINGS");
        let title_h = m.title_height();
        let button_h = font_medium().get_height(1.5) + 32.0;
        // width: min(720, 1280 * 0.9)
        assert_eq!(m.get_size(), Vec2::new(720.0, title_h + button_h + 2.0));

        m.add_row(&row(50.0), false);
        assert_eq!(m.get_size().y, title_h + 50.0 + button_h + 2.0);

        for _ in 0..20 {
            m.add_row(&row(50.0), false);
        }
        // whole rows that fit strictly below 540, no +2
        let mut expected = title_h + button_h;
        while expected + 50.0 < 540.0 {
            expected += 50.0;
        }
        assert_eq!(m.get_size().y, expected);

        // grid rows: title, list, buttons
        let grid = m.grid().borrow();
        assert!((grid.get_row_height(0) - title_h).abs() < 1e-3);
        assert!((grid.get_row_height(2) - button_h).abs() < 1e-3);
        let list = m.list().borrow();
        assert_eq!(list.get_size().x, 720.0);
        assert!((list.get_position().y - title_h).abs() < 1e-3);
        // the background is fitted with -32 padding: 32px corners outside
        assert_eq!(
            m.background().borrow().get_size(),
            Vec2::new(720.0, expected)
        );
    }

    #[test]
    fn buttons_grid_and_cursor() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let pressed = Rc::new(Cell::new(0));
        let mut m = MenuComponent::new("menu");
        m.add_with_label(
            "volume",
            gui_component::make(BasicComponent::default()),
            false,
            true,
        );
        let p = pressed.clone();
        m.add_button("ok", "accept", move || p.set(p.get() + 1));
        m.add_button("cancel", "", || {});
        assert_eq!(m.buttons()[0].borrow().get_text(), "OK");

        let bg = m.get_button_grid().unwrap().clone();
        let b0 = m.buttons()[0].borrow().get_size();
        let b1 = m.buttons()[1].borrow().get_size();
        let w = 20.0 + b0.x + b1.x;
        assert!((bg.borrow().get_size().x - w).abs() < 1e-3);
        assert_eq!(bg.borrow().get_size().y, b0.y + 34.0);
        assert!((bg.borrow().get_col_width(0) - (b0.x + 10.0)).abs() < 1e-3);
        assert_eq!(bg.borrow().get_row_height(1), 2.0);
        // the button grid's height drives the menu's bottom row
        assert!((m.grid().borrow().get_row_height(2) - (b0.y + 34.0)).abs() < 1e-3);

        // the list has the focus; then the buttons
        assert!(m.list().borrow().is_focused());
        assert_eq!(
            m.get_help_prompts(),
            vec![("up/down".to_owned(), "choose".to_owned())]
        );
        m.set_cursor_to_buttons();
        assert!(!m.list().borrow().is_focused());
        assert_eq!(
            m.get_help_prompts(),
            vec![
                ("a".to_owned(), "accept".to_owned()),
                ("up/down/left/right".to_owned(), "choose".to_owned())
            ]
        );
        m.set_cursor_to_list();
        assert!(m.list().borrow().is_focused());

        // the label row: uppercase label resized to the free width
        let list = m.list().borrow();
        let label = list.base().get_child(0).clone();
        let label = label.borrow();
        let label = label.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(label.text(), "VOLUME");
    }

    #[test]
    fn arrow_is_a_medium_letter_high() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let a = make_arrow();
        assert_eq!(
            a.borrow().get_size().y,
            math::round(font_medium().get_letter_height())
        );
    }

    fn keyboard() -> InputConfig {
        use crate::core::backend::keycodes::{
            SDLK_DOWN, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_UP,
        };
        use crate::core::input_config::DEVICE_KEYBOARD;
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("left", SDLK_LEFT),
            ("right", SDLK_RIGHT),
            ("up", SDLK_UP),
            ("down", SDLK_DOWN),
            ("a", SDLK_RETURN),
        ] {
            c.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        c
    }

    fn press(m: &mut MenuComponent, cfg: &InputConfig, id: i32) -> bool {
        use crate::core::input_config::DEVICE_KEYBOARD;
        let ret = m.input(
            cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
        );
        m.input(
            cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, 0, true),
        );
        ret
    }

    #[test]
    fn description_rows_entries_and_user_data() {
        use crate::core::components::component_list::ComponentListElement;
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut m = MenuComponent::new("settings");
        let pressed = Rc::new(Cell::new(0));
        let p = pressed.clone();
        m.add_with_description(
            "audio",
            "the volume of the music",
            Some(gui_component::make(BasicComponent::default())),
            Some(Rc::new(move || p.set(p.get() + 1))),
            false,
            false,
            "audio-row",
            true,
        );
        m.add_entry("Submenu", true, None, false, false, "sub", true);
        m.add_with_label_func("plain", None, None, true);

        let list = m.list().clone();
        let l = list.borrow();
        assert_eq!(l.size(), 3);
        let row: Vec<ComponentListElement> = l.ilist().entries[0].data.elements.clone();
        {
            let entry = row[0].component.borrow();
            let entry = entry.as_any().downcast_ref::<MultiLineMenuEntry>().unwrap();
            assert_eq!(entry.get_text(), "AUDIO");
            assert_eq!(entry.get_description(), "the volume of the music");
        }
        assert!(l.ilist().entries[0].data.focus_all_elements);
        assert!(l.ilist().entries[0].data.input_handler.is_some());
        // the entry's label is not uppercased; the arrow follows it
        let row = &l.ilist().entries[1].data;
        let text = row.elements[0].component.borrow();
        assert_eq!(
            text.as_any()
                .downcast_ref::<TextComponent>()
                .unwrap()
                .text(),
            "Submenu"
        );
        assert!(
            row.elements[1]
                .component
                .borrow()
                .as_any()
                .is::<ImageComponent>()
        );
        // a label without component: a single resizable text
        assert_eq!(l.ilist().entries[2].data.elements.len(), 1);
        drop(text);
        drop(l);

        // set_cursor_here on the last row; user data of the selected row
        assert_eq!(m.get_cursor_index(), 2);
        assert_eq!(m.get_selected(), "");
        list.borrow_mut().set_cursor_to_row(0, false);
        assert_eq!(m.get_selected(), "audio-row");
        assert_eq!(m.size(), 3);

        // the menu grows with its rows
        let h = m.get_size().y;
        m.remove_entry("sub", true);
        assert!(m.get_size().y < h);
        m.clear();
        assert_eq!(m.size(), 0);
    }

    #[test]
    fn max_height() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut m = MenuComponent::new("menu");
        for _ in 0..20 {
            m.add_row(&row(50.0), false);
        }
        let title_h = m.title_height();
        let button_h = font_medium().get_height(1.5) + 32.0;
        m.set_max_height(300.0);
        let mut expected = title_h + button_h;
        while expected + 50.0 < 300.0 {
            expected += 50.0;
        }
        assert_eq!(m.get_size().y, expected);
    }

    #[test]
    fn a_subtitle_goes_under_the_title() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut m = MenuComponent::new("file browser");
        let es_title_h = m.title_height();
        let es_size = m.get_size();

        m.set_subtitle("/media/fat/games");
        assert_eq!(m.subtitle().as_deref(), Some("/media/fat/games"));
        let letter = m.title().borrow().get_font().unwrap().get_letter_height();
        let small = menu_theme().text_small_font();
        let sub_h = small.size_text("/media/fat/games", 1.1).y;
        let expected = letter + 720.0 * 0.05 + sub_h + 720.0 * 0.019;
        assert!((m.title_height() - expected).abs() < 1e-3);
        assert!((m.grid().borrow().get_row_height(0) - expected).abs() < 1e-3);
        // the title keeps its text, now in the header
        assert_eq!(m.title().borrow().text(), "FILE BROWSER");
        assert!((m.title().borrow().get_size().y - (letter + 720.0 * 0.05)).abs() < 1e-3);

        // removed: ES's title again
        m.set_subtitle("");
        assert_eq!(m.subtitle(), None);
        assert_eq!(m.title_height(), es_title_h);
        assert_eq!(m.get_size(), es_size);
    }

    #[test]
    fn tabs_switch_with_left_right_after_the_event() {
        use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_LEFT, SDLK_RIGHT};
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let mut m = MenuComponent::new_tabbed("scraper");
        assert_eq!(m.grid().borrow().grid_size(), Vec2i::new(1, 4));
        let no_tabs_h = m.get_size().y;
        // no tab yet: a hairline row
        assert!(m.grid().borrow().get_row_height(1) < 0.01);

        m.add_tab("SCRAPE", "", false);
        m.add_tab("OPTIONS", "", false);
        m.add_tab("ACCOUNTS", "", false);
        let letter = m.title().borrow().get_font().unwrap().get_letter_height();
        assert!((m.get_size().y - (no_tabs_h + letter * 2.0)).abs() < 1e-3);
        assert!((m.grid().borrow().get_row_height(1) - letter * 2.0).abs() < 1e-3);
        m.add_row(&row(40.0), false);
        m.add_row(&row(40.0), false);

        let changes = Rc::new(Cell::new(0));
        let c = changes.clone();
        m.set_on_tab_index_changed(Some(Rc::new(move || c.set(c.get() + 1))));
        assert_eq!(m.get_tab_index(), 0);

        assert!(press(&mut m, &cfg, SDLK_RIGHT));
        // the callback waits for the end of the event
        assert_eq!(changes.get(), 0);
        window::flush_deferred();
        assert_eq!((changes.get(), m.get_tab_index()), (1, 1));
        press(&mut m, &cfg, SDLK_RIGHT);
        press(&mut m, &cfg, SDLK_RIGHT);
        window::flush_deferred();
        assert_eq!((changes.get(), m.get_tab_index()), (2, 2));
        press(&mut m, &cfg, SDLK_LEFT);
        window::flush_deferred();
        assert_eq!(m.get_tab_index(), 1);
        assert_eq!(m.tabs().unwrap().borrow().get_selected(), "OPTIONS");

        // up/down still move in the list
        press(&mut m, &cfg, SDLK_DOWN);
        assert_eq!(m.get_cursor_index(), 1);

        // with the focus on the buttons, left/right are theirs
        m.add_button("back", "go back", || {});
        m.set_cursor_to_buttons();
        assert!(m.is_cursor_to_buttons());
        press(&mut m, &cfg, SDLK_LEFT);
        window::flush_deferred();
        assert_eq!(m.get_tab_index(), 1);
    }

    #[test]
    fn screen_reader_says_rows_values_and_buttons() {
        use super::super::option_list_component::OptionListComponent;
        use super::super::slider_component::SliderComponent;
        use super::super::switch_component::SwitchComponent;
        use crate::core::backend::keycodes::SDLK_DOWN;
        use crate::core::text_to_speech::test_support as tts;
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let build = || {
            let mut m = MenuComponent::new("ui settings");
            let switch = gui_component::make(SwitchComponent::new(true));
            m.add_with_label("SHOW CLOCK", switch, false, true);
            let slider = gui_component::make(SliderComponent::new(0.0, 100.0, 5.0, "%"));
            slider.borrow_mut().set_value(50.0);
            m.add_with_label("VOLUME", slider, false, true);
            let list = OptionListComponent::<String>::new("THEME", true);
            list.borrow_mut().add("CARBON", "carbon".into(), true);
            list.borrow_mut().add("SIMPLE", "simple".into(), false);
            list.borrow_mut().add("PIXEL", "pixel".into(), true);
            m.add_with_label("THEMES", list, false, true);
            m.add_with_description(
                "SCRAPE",
                "From ScreenScraper",
                None,
                None,
                false,
                false,
                "",
                true,
            );
            m.add_button("back", "go back", || {});
            gui_component::make(m)
        };

        // off: nothing
        tts::finish();
        let m = build();
        window::push_gui(m.clone());
        press(&mut m.borrow_mut(), &cfg, SDLK_DOWN);
        window::flush_deferred();
        assert!(tts::take_spoken().is_empty());
        window::remove_gui(m.borrow().id());

        tts::start(None);
        let m = build();
        tts::take_spoken();
        // shown: the selected row, label then value
        window::push_gui(m.clone());
        assert_eq!(tts::take_texts(), ["SHOW CLOCK", "ENABLED"]);
        let spoken = |expected: &[(&str, bool)]| {
            let expected: Vec<(String, bool)> = expected
                .iter()
                .map(|(t, e)| ((*t).to_owned(), *e))
                .collect();
            assert_eq!(tts::take_spoken(), expected);
        };
        press(&mut m.borrow_mut(), &cfg, SDLK_DOWN);
        spoken(&[("VOLUME", false), ("50%", true)]);
        press(&mut m.borrow_mut(), &cfg, SDLK_DOWN);
        // a multi-select list: its selected names, appended
        spoken(&[("THEMES", false), ("CARBON, PIXEL", true)]);
        press(&mut m.borrow_mut(), &cfg, SDLK_DOWN);
        // a row with a description: its label
        spoken(&[("SCRAPE", false)]);
        press(&mut m.borrow_mut(), &cfg, SDLK_DOWN);
        // the buttons: the focused one, appended
        spoken(&[("BACK", true)]);
        window::remove_gui(m.borrow().id());
        window::flush_deferred();
        tts::finish();
    }

    #[test]
    fn es_menus_have_no_tabs() {
        use crate::core::backend::keycodes::SDLK_RIGHT;
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let mut m = MenuComponent::new("main menu");
        assert_eq!(m.grid().borrow().grid_size(), Vec2i::new(1, 3));
        assert!(m.tabs().is_none());
        m.add_tab("IGNORED", "", false);
        m.add_row(&row(40.0), false);
        assert!(!press(&mut m, &cfg, SDLK_RIGHT));
        assert_eq!(m.get_tab_index(), 0);
    }

    #[test]
    fn menu_shader_blurs_under_a_translucent_frame_once() {
        let _lock = crate::core::test_lock::lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        // RetroPie themes: no layer, ES's draw
        theme_data::menu::set_default_theme(None);
        let m = MenuComponent::new("settings");
        assert!(m.menu_shader().is_none());

        let theme = test_util::theme_batocera(
            r#"<view name="menu"><menuBackground name="menubg">
                 <menuShader><path>:/shaders/blur.glsl</path><blur>4</blur></menuShader>
               </menuBackground></view>"#,
        );
        theme_data::menu::set_default_theme(Some(theme));
        let mut m = MenuComponent::new("settings");
        m.add_row(&row(50.0), false);
        m.set_position(280.0, 100.0, 0.0);
        let under = |m: &mut MenuComponent| {
            crate::core::renderer::draw_rect(0.0, 0.0, 1280.0, 720.0, 0x336699FF, 0x336699FF);
            m.render(&Transform::IDENTITY);
            rec.frame()
        };
        // ES's frame hides it: nothing computed, nothing drawn
        let frame = under(&mut m);
        assert!(m.menu_shader().unwrap().mem_usage() == 0);
        let frame_cmds = frame.len();

        // a translucent frame: the blurred area is drawn first, under the
        // frame's inside (less half the 16 px corners), once
        m.background().borrow_mut().set_center_color(0x242424D0);
        let frame = under(&mut m);
        assert_eq!(frame.len(), frame_cmds + 1);
        let layer = &frame[1];
        let texture = layer.texture.clone().expect("blurred area");
        let size = m.get_size();
        assert_eq!(
            (texture.width(), texture.height()),
            ((size.x - 16.0) as u32, (size.y - 16.0) as u32)
        );
        assert_eq!(layer.verts[0].pos, Vec2::new(288.0, 108.0));
        assert_eq!(layer.verts[0].col, 0xFFFFFFFF);
        // what was under it: the flat background, unchanged by the blur
        let pixels = texture.pixels();
        let crate::core::renderer::Pixels::Rgba(px) = &*pixels else {
            panic!("rgba")
        };
        assert!(px.iter().all(|&p| p == 0xFF33_6699));
        drop(pixels);
        let again = under(&mut m);
        assert!(Rc::ptr_eq(&texture, again[1].texture.as_ref().unwrap()));
        // freed with an opaque frame
        m.background().borrow_mut().set_center_color(0xFFFFFFFF);
        under(&mut m);
        assert_eq!(m.menu_shader().unwrap().mem_usage(), 0);
        theme_data::menu::set_default_theme(None);
    }

    /// A `batocera` theme's `menu` view styles the frame, the title, the
    /// rows and the arrow; the `menuShader` shows under its translucent
    /// frame. A RetroPie theme keeps ES's look.
    #[test]
    fn batocera_menu_view_styles_the_menu() {
        let _lock = crate::core::test_lock::lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        theme_data::menu::set_default_theme(None);
        crate::core::components::menu_theme::set_menu_theme(None);
        let es = MenuComponent::new("settings");
        {
            let bg = es.background().borrow();
            assert_eq!(bg.get_image_path(), ":/frame.png");
            assert_eq!(bg.get_center_color(), 0xFFFFFFFF);
            assert_eq!(bg.get_corner_size(), Vec2::new(16.0, 16.0));
        }
        assert_eq!(es.title().borrow().get_color(), 0x555555FF);
        assert_eq!(make_arrow().borrow().get_color_shift(), 0xFFFFFFFF);

        let theme = test_util::theme_batocera(
            r#"<view name="menu">
                 <menuBackground name="menubg"><color>242424D0</color><cornerSize>32 32</cornerSize>
                   <menuShader><path>:/shaders/blur.glsl</path><blur>4</blur></menuShader>
                 </menuBackground>
                 <menuText name="menutitle"><color>FAFAFA</color><selectorColor>101010</selectorColor></menuText>
                 <menuText name="menutext"><color>969696</color></menuText>
               </view>"#,
        );
        theme_data::menu::set_default_theme(Some(theme));
        let mut m = MenuComponent::new("settings");
        {
            let bg = m.background().borrow();
            assert_eq!(bg.get_edge_color(), 0x242424D0);
            assert_eq!(bg.get_center_color(), 0x242424D0);
            assert_eq!(bg.get_corner_size(), Vec2::new(32.0, 32.0));
        }
        assert_eq!(m.title().borrow().get_color(), 0xFAFAFAFF);
        let arrow = make_arrow();
        assert_eq!(arrow.borrow().get_color_shift(), 0x969696FF);
        m.add_with_label("volume", arrow, false, true);
        {
            let list = m.list().borrow();
            let label = list.base().get_child(0).clone();
            let label = label.borrow();
            let label = label.as_any().downcast_ref::<TextComponent>().unwrap();
            assert_eq!(label.get_color(), 0x969696FF);
        }

        // the translucent frame shows the blurred area at the first draw
        m.set_position(280.0, 100.0, 0.0);
        crate::core::renderer::draw_rect(0.0, 0.0, 1280.0, 720.0, 0x336699FF, 0x336699FF);
        m.render(&Transform::IDENTITY);
        rec.frame();
        assert!(m.menu_shader().unwrap().mem_usage() > 0);
        theme_data::menu::set_default_theme(None);
    }
}
