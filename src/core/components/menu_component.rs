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
use super::component_grid::grid_flags::{BORDER_BOTTOM, BORDER_NONE, BORDER_TOP, UpdateType};
use super::component_list::{ComponentList, ComponentListRow};
use super::component_tab::ComponentTab;
use super::i_list::IListComponent;
use super::image_component::ImageComponent;
use super::menu_theme::{apply_color_opacity, full_screen_menus, menu_theme};
use super::multi_line_menu_entry::MultiLineMenuEntry;
use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use super::web_image_component::WebImageComponent;
use crate::core::components::menu_theme::{font_medium, menu_text};
use crate::core::gui_component::{
    self, ANIMATE_TO_DURATION, AnimateTo, ComponentRef, GuiComponent, GuiComponentBase,
    step_animate_to,
};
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

/// `BUTTON_GRID_VERT_PADDING`: ES's 32 px; Batocera (a `batocera` menu
/// theme): 2.96 % of the screen height (32 px at 1080 lines).
fn button_grid_vert_padding(themed: bool) -> f32 {
    if themed {
        renderer::get_screen_height() as f32 * 0.0296296
    } else {
        BUTTON_GRID_VERT_PADDING as f32
    }
}

/// `BUTTON_GRID_HORIZ_PADDING`: ES's 10 px; Batocera (a `batocera` menu
/// theme): 0.52 % of the screen width (10 px at 1920 columns).
fn button_grid_horiz_padding(themed: bool) -> f32 {
    if themed {
        renderer::get_screen_width() as f32 * 0.0052083333
    } else {
        BUTTON_GRID_HORIZ_PADDING as f32
    }
}

/// Where a menu of `size` goes: ES's place (centered across, 15 % of the
/// screen height from the top), or the screen's center with Batocera's
/// full-screen menus ([`full_screen_menus`]: `FullScreenMenu`, or a
/// `batocera` menu theme on a small screen), as Batocera's `GuiSettings`,
/// `GuiMenu`, option popups... place their menus.
pub fn menu_position(size: Vec2) -> Vec3 {
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    if full_screen_menus() {
        Vec3::new((sw - size.x) / 2.0, (sh - size.y) / 2.0, 0.0)
    } else {
        Vec3::new((sw - size.x) / 2.0, sh * 0.15, 0.0)
    }
}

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

/// An image shown in a menu's header ([`MenuComponent::set_title_image`],
/// Batocera's `setTitleImage`): an [`ImageComponent`] or a
/// [`WebImageComponent`].
#[derive(Clone)]
pub struct MenuTitleImage {
    component: ComponentRef,
    /// `setMaxSize`.
    set_max_size: Rc<dyn Fn(f32, f32)>,
}

impl MenuTitleImage {
    /// An image.
    pub fn image(image: Rc<RefCell<ImageComponent>>) -> Self {
        let weak = Rc::downgrade(&image);
        Self {
            component: image,
            set_max_size: Rc::new(move |w, h| {
                if let Some(image) = weak.upgrade() {
                    image.borrow_mut().set_max_size(w, h);
                }
            }),
        }
    }

    /// An image downloaded from the network.
    pub fn web(image: Rc<RefCell<WebImageComponent>>) -> Self {
        let weak = Rc::downgrade(&image);
        Self {
            component: image,
            set_max_size: Rc::new(move |w, h| {
                if let Some(image) = weak.upgrade() {
                    image.borrow_mut().image_mut().set_max_size(w, h);
                }
            }),
        }
    }
}

/// The title and what goes with it (Batocera's `mHeaderGrid`): the
/// subtitle under it, the title image beside it or in its place. In the
/// title's grid cell while the menu has a subtitle or a title image.
struct MenuHeader {
    base: GuiComponentBase,
    title: Rc<RefCell<TextComponent>>,
    subtitle: Option<Rc<RefCell<TextComponent>>>,
    /// The title image and whether it replaces the title.
    image: Option<(MenuTitleImage, bool)>,
    /// `TITLE_HEIGHT` and the menu's width (`min(screen height, 90 % of
    /// the screen width)`, Batocera's `width`), which place the image.
    title_height: f32,
    menu_width: f32,
}

impl MenuHeader {
    /// The title's part: its letter height and padding.
    fn title_part_height(&self) -> f32 {
        let letter_height = self
            .title
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        letter_height
            + if self.subtitle.is_some() {
                title_with_sub_vert_padding()
            } else {
                title_vert_padding()
            }
    }

    /// The part of the header beside the image (`1 - iw`, Batocera's
    /// first column), the whole width without one or when it replaces
    /// the title.
    fn text_width(&self, width: f32) -> f32 {
        match &self.image {
            Some((_, false)) if self.menu_width > 0.0 => {
                width * (1.0 - self.title_height / self.menu_width)
            }
            _ => width,
        }
    }

    /// Centers the image in its cell (its size changes once a downloaded
    /// image is loaded): the header (Batocera's replaced title), or the
    /// column at the right of the title (`iw` of the width, both rows).
    fn place_image(&self) {
        let Some((image, replace)) = &self.image else {
            return;
        };
        let size = self.base.size();
        let (cell_x, cell_w) = if *replace {
            (0.0, size.x)
        } else {
            let x = self.text_width(size.x);
            (x, size.x - x)
        };
        let mut c = image.component.borrow_mut();
        let s = c.get_size();
        let pos = Vec3::new(
            (cell_x + (cell_w - s.x) / 2.0).round(),
            ((size.y - s.y) / 2.0).round(),
            0.0,
        );
        if c.get_position() != pos {
            c.set_position(pos.x, pos.y, 0.0);
        }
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
        // Batocera: beside an image, the title and subtitle are aligned to
        // the left with 1.2 % of the screen width of padding
        let (pad, align) = match &self.image {
            Some((_, false)) => (renderer::get_screen_width() as f32 * 0.012, Alignment::Left),
            _ => (0.0, Alignment::Center),
        };
        let text_w = self.text_width(size.x) - 2.0 * pad;
        {
            let mut t = self.title.borrow_mut();
            t.set_position(pad, 0.0, 0.0);
            t.set_size(text_w, title_h);
            if t.get_horizontal_alignment() != align {
                t.set_horizontal_alignment(align);
            }
        }
        if let Some(s) = &self.subtitle {
            let mut s = s.borrow_mut();
            s.set_position(pad, title_h, 0.0);
            s.set_size(text_w, 0.0);
            if s.get_horizontal_alignment() != align {
                s.set_horizontal_alignment(align);
            }
        }
        if let Some((image, replace)) = &self.image {
            // Batocera: a padding of 15 % of the title's height around it
            let th = self.title_height;
            let pad = th * 0.15;
            let max_w = if *replace {
                size.x * 0.85
            } else {
                1.3 * (th / self.menu_width.max(1.0)) * size.x
            };
            (image.set_max_size)((max_w - 2.0 * pad).max(1.0), (th - 2.0 * pad).max(1.0));
        }
        self.place_image();
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        self.place_image();
        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);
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
    /// A size kept by `updateSize` (Batocera's windows built here on a
    /// menu: the theme installer); `None`: sized from the rows.
    fixed_size: Option<Vec2>,
    /// The menu theme's `menuShader` (Batocera's
    /// `mBackground.setPostProcessShader`): what is drawn under the frame,
    /// blurred once. Inactive without one (every RetroPie theme).
    menu_shader: MenuFrameShader,
    /// Batocera's `animateTo` on the menu, while it runs.
    opening: Option<AnimateTo>,
    /// While a parent opens with an animation: the parent's transform at
    /// rest (where the `menuShader` layer is computed).
    parent_rest: Option<Transform>,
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
    #[cfg(test)]
    pub fn layer(&self) -> Option<&MenuShaderLayer> {
        self.0.as_deref()
    }

    /// Frees the processed area: computed again at the next draw (a popup
    /// shown again over another screen).
    pub fn reset(&mut self) {
        if let Some(layer) = self.0.as_deref_mut() {
            layer.reset();
        }
    }

    /// Batocera's `NinePatchComponent::render` post-process part, before
    /// `frame` is drawn (`parent_trans`: the transform of the frame's
    /// parent). Skipped while the frame hides it entirely: ES's frame
    /// image, opaque over the frame's inside, with opaque colors and
    /// opacity (Batocera computes it there too; nothing of it shows).
    pub fn render(&mut self, frame: &mut NinePatchComponent, parent_trans: &Transform) {
        if self.0.is_some() {
            let opacity = frame.get_opacity();
            self.render_scaled(frame, parent_trans, parent_trans, opacity);
        }
    }

    /// [`render`](Self::render) for a popup that zooms in or out (its
    /// scale following its opacity: the info popups, the volume box):
    /// the layer is computed for the frame under `rest_trans` (the popup
    /// at full scale, at its place) and drawn stretched over the frame
    /// under `parent_trans`. It is computed again only when the popup's
    /// place changes, never during the zoom (Batocera's popups process
    /// their area again on every frame). `opacity`: the popup's, which
    /// modulates the layer (Batocera's `0xFFFFFF00 | getOpacity()`).
    pub fn render_scaled(
        &mut self,
        frame: &mut NinePatchComponent,
        rest_trans: &Transform,
        parent_trans: &Transform,
        opacity: u8,
    ) {
        let Some(layer) = self.0.as_deref_mut() else {
            return;
        };
        if !frame.is_visible() || opacity == 0 {
            return;
        }
        let opaque = opacity == 255
            && frame.get_image_path() == FRAME_PATH
            && frame
                .vertices()
                .is_some_and(|v| v.iter().all(|v| v.col & 0xFF == 0xFF));
        if opaque {
            layer.reset();
            return;
        }
        let frame_trans = frame.get_transform();
        let size = frame.get_size();
        let rect = |t: Transform| {
            let top_left = t * Vec3::ZERO;
            let bottom_right = t * Vec3::new(size.x, size.y, 0.0);
            (
                Vec2::new(top_left.x, top_left.y),
                Vec2::new(bottom_right.x - top_left.x, bottom_right.y - top_left.y),
            )
        };
        let (pos, rest_size) = rect(*rest_trans * frame_trans);
        let (draw_pos, draw_size) = if rest_trans == parent_trans {
            (pos, rest_size)
        } else {
            rect(*parent_trans * frame_trans)
        };
        layer.render_onto(
            pos,
            rest_size,
            frame.get_corner_size(),
            opacity,
            draw_pos,
            draw_size,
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
            fixed_size: None,
            menu_shader,
            opening: None,
            parent_rest: None,
        };

        menu.set_title(title, title_font);
        menu.set_title_entry(menu.title.clone());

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
            let Some(header) = self.header.clone() else {
                return;
            };
            let Some(subtitle) = header.borrow_mut().subtitle.take() else {
                return;
            };
            let subtitle: ComponentRef = subtitle;
            header.borrow_mut().base.remove_child(&subtitle);
            self.drop_header_if_unused();
            self.update_size();
            return;
        }

        let header = self.header();
        if header.borrow().subtitle.is_none() {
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
            let mut h = header.borrow_mut();
            // hidden under an image replacing the title (Batocera)
            if matches!(h.image, Some((_, true))) {
                subtitle.borrow_mut().set_visible(false);
            }
            h.base.add_child(subtitle.clone());
            h.subtitle = Some(subtitle);
        }

        let width = self.menu_width();
        if let Some(s) = &header.borrow().subtitle {
            let mut s = s.borrow_mut();
            s.set_text(text);
            s.set_size(width, 0.0);
        }

        self.update_size();
    }

    /// The header (Batocera's `mHeaderGrid`), made when the menu gets a
    /// subtitle or a title image: it takes the title's grid cell.
    fn header(&mut self) -> Rc<RefCell<MenuHeader>> {
        if let Some(header) = &self.header {
            return header.clone();
        }
        let title: ComponentRef = self.title.clone();
        self.grid.borrow_mut().remove_entry(&title);

        let mut header = MenuHeader {
            base: GuiComponentBase::new(),
            title: self.title.clone(),
            subtitle: None,
            image: None,
            title_height: 0.0,
            menu_width: self.menu_width(),
        };
        header.base.add_child(self.title.clone());
        let header = gui_component::make(header);
        self.set_title_entry(header.clone());
        self.header = Some(header.clone());
        header
    }

    /// Puts the title back in its grid cell once the header has neither a
    /// subtitle nor an image.
    fn drop_header_if_unused(&mut self) {
        let unused = self.header.as_ref().is_some_and(|h| {
            let h = h.borrow();
            h.subtitle.is_none() && h.image.is_none()
        });
        if !unused {
            return;
        }
        let Some(header) = self.header.take() else {
            return;
        };
        let header_ref: ComponentRef = header.clone();
        self.grid.borrow_mut().remove_entry(&header_ref);
        let title: ComponentRef = self.title.clone();
        header.borrow_mut().base.remove_child(&title);
        {
            let mut t = self.title.borrow_mut();
            t.set_visible(true);
            t.set_horizontal_alignment(Alignment::Center);
        }
        self.set_title_entry(self.title.clone());
    }

    /// The title (or the header) in the grid's first row; Batocera's menus
    /// (a `batocera` menu theme) draw a line under it, unless tabs follow.
    fn set_title_entry(&self, comp: ComponentRef) {
        let border = if menu_theme().themed && self.tabs.is_none() {
            BORDER_BOTTOM
        } else {
            BORDER_NONE
        };
        self.grid.borrow_mut().set_entry_ex(
            comp,
            Vec2i::new(0, 0),
            false,
            true,
            Vec2i::new(1, 1),
            border,
            UpdateType::Always,
        );
    }

    /// `setTitleImage(titleImage, replaceTitle)` (Batocera): an image in
    /// the header, at the right of the title (a column as wide as the
    /// title's height, the title and subtitle then aligned to the left),
    /// or in place of the title and subtitle; `None` removes it.
    pub fn set_title_image(&mut self, image: Option<MenuTitleImage>, replace_title: bool) {
        let Some(image) = image else {
            let Some(header) = self.header.clone() else {
                return;
            };
            let Some((old, _)) = header.borrow_mut().image.take() else {
                return;
            };
            {
                let mut h = header.borrow_mut();
                h.base.remove_child(&old.component);
                h.title.borrow_mut().set_visible(true);
                if let Some(s) = &h.subtitle {
                    s.borrow_mut().set_visible(true);
                }
            }
            self.drop_header_if_unused();
            self.update_size();
            return;
        };

        let header = self.header();
        {
            let mut h = header.borrow_mut();
            if let Some((old, _)) = h.image.take() {
                h.base.remove_child(&old.component);
            }
            h.base.add_child(image.component.clone());
            h.title.borrow_mut().set_visible(!replace_title);
            if let Some(s) = &h.subtitle {
                s.borrow_mut().set_visible(!replace_title);
            }
            h.image = Some((image, replace_title));
        }
        self.update_size();
    }

    /// The subtitle's text, if there is one.
    #[cfg(test)]
    pub fn subtitle(&self) -> Option<String> {
        self.header.as_ref().and_then(|h| {
            h.borrow()
                .subtitle
                .as_ref()
                .map(|s| s.borrow().text().to_owned())
        })
    }

    /// `TITLE_HEIGHT`.
    fn title_height(&self) -> f32 {
        let letter_height = self
            .title
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        let subtitle = self.header.as_ref().and_then(|h| {
            h.borrow()
                .subtitle
                .as_ref()
                .map(|s| s.borrow().get_size().y)
        });
        match subtitle {
            None => letter_height + title_vert_padding(),
            Some(subtitle_height) => {
                letter_height
                    + title_with_sub_vert_padding()
                    + subtitle_height
                    + subtitle_vert_padding()
            }
        }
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
                font_medium().get_height(DEFAULT_LINE_SPACING)
                    + button_grid_vert_padding(menu_theme().themed)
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
        // Batocera (a `batocera` menu theme): full-screen menus on small
        // screens
        if full_screen_menus() {
            self.set_size(
                renderer::get_screen_width() as f32,
                renderer::get_screen_height() as f32,
            );
            return;
        }

        if let Some(size) = self.fixed_size {
            self.set_size(size.x, size.y);
            return;
        }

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

    /// Gives the menu a size its rows don't change (a Batocera window
    /// built on a menu: the theme installer); `None`: sized from the rows
    /// again. Full-screen menus still fill the screen.
    pub fn set_fixed_size(&mut self, size: Option<Vec2>) {
        self.fixed_size = size;
        self.update_size();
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
            menu_text(&string_util::to_upper(label), Alignment::start()),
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
            // Batocera (a `batocera` menu theme): a line above the buttons
            let border = if menu_theme().themed {
                BORDER_TOP
            } else {
                BORDER_NONE
            };
            self.grid.borrow_mut().set_entry_ex(
                button_grid.clone(),
                Vec2i::new(0, row),
                true,
                false,
                Vec2i::new(1, 1),
                border,
                UpdateType::Always,
            );
            self.button_grid = Some(button_grid);
        }
    }

    /// `setCursorToList`.
    #[cfg(test)]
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
    #[cfg(test)]
    pub fn tabs(&self) -> Option<&Rc<RefCell<ComponentTab>>> {
        self.tabs.as_ref().map(|t| &t.tabs)
    }

    /// `mList`.
    pub fn list(&self) -> &Rc<RefCell<ComponentList>> {
        &self.list
    }

    /// `mButtonGrid`.
    #[cfg(test)]
    pub fn get_button_grid(&self) -> Option<&Rc<RefCell<ComponentGrid>>> {
        self.button_grid.as_ref()
    }

    /// `mButtons`.
    #[cfg(test)]
    pub fn buttons(&self) -> &[Rc<RefCell<ButtonComponent>>] {
        &self.buttons
    }

    /// `mTitle`.
    pub fn title(&self) -> &Rc<RefCell<TextComponent>> {
        &self.title
    }

    /// `mGrid`.
    #[cfg(test)]
    pub fn grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.grid
    }

    /// `mBackground`: the menu theme's frame (ES's `:/frame.png` by
    /// default, over which the `menuShader` layer is skipped while its
    /// colors are opaque).
    #[cfg(test)]
    pub fn background(&self) -> &Rc<RefCell<NinePatchComponent>> {
        &self.background
    }

    /// The `menuShader` layer drawn under the frame (`None` without one).
    #[cfg(test)]
    pub fn menu_shader(&self) -> Option<&MenuShaderLayer> {
        self.menu_shader.layer()
    }

    /// Batocera's `mMenu.animateTo(from, to, flags)`: the menu opens with
    /// a move from `from` to `to`, a zoom and a fade (per `flags`, see
    /// [`AnimateTo`]); at once at `to` when animations are off.
    pub fn animate_to(&mut self, from: Vec2, to: Vec2, flags: u32) {
        self.opening = AnimateTo::start(self, from, to, flags, ANIMATE_TO_DURATION);
    }

    /// Whether the menu's opening animation runs.
    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Set by a parent opening with an animation (Batocera's main menu):
    /// its transform at rest, `None` once it is at rest. The `menuShader`
    /// layer is computed there once and drawn stretched meanwhile.
    pub fn set_parent_rest_transform(&mut self, rest: Option<Transform>) {
        self.parent_rest = rest;
    }

    /// The menu's transform at rest under `parent_trans` while it or its
    /// parent opens with an animation.
    fn rest_transform(&mut self, parent_trans: &Transform) -> Option<Transform> {
        if let Some(opening) = &self.opening {
            let to = opening.to();
            let mut t = *parent_trans;
            t.translate(Vec3::new(to.x, to.y, 0.0));
            return Some(t);
        }
        let parent_rest = self.parent_rest?;
        Some(parent_rest * self.get_transform())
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
        if let Some(header) = &self.header {
            // what places the title image
            let mut h = header.borrow_mut();
            h.title_height = title_height;
            h.menu_width = self.menu_width();
        }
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
            match self.rest_transform(parent_trans) {
                // opening: computed at rest, drawn where the menu is
                Some(rest) => {
                    let mut frame = self.background.borrow_mut();
                    let opacity = frame.get_opacity();
                    self.menu_shader
                        .render_scaled(&mut frame, &rest, &trans, opacity);
                }
                None => self
                    .menu_shader
                    .render(&mut self.background.borrow_mut(), &trans),
            }
        }
        self.base.render_children(&trans);
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        if self.opening.is_some() {
            step_animate_to(self, |m| &mut m.opening);
        }
        self.base.update_children(delta_time);
    }

    /// `GuiComponent::setOpacity`; the frame fades with it (Batocera's
    /// `NinePatchComponent::onOpacityChanged`: its colors' alpha scaled).
    /// Only Batocera's animations change a menu's opacity.
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.base.set_children_opacity(opacity);
        let theme = menu_theme();
        let (edge, center) = (
            apply_color_opacity(theme.background_color, opacity),
            apply_color_opacity(theme.frame.center_color, opacity),
        );
        let mut frame = self.background.borrow_mut();
        if frame.get_edge_color() != edge {
            frame.set_edge_color(edge);
        }
        if frame.get_center_color() != center {
            frame.set_center_color(center);
        }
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
        self.base.input_children(config, input)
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

    // Batocera (a `batocera` menu theme): paddings relative to the screen
    let themed = menu_theme().themed;
    let horiz_padding = button_grid_horiz_padding(themed);
    let mut button_grid_width = horiz_padding * buttons.len() as f32; // initialize to padding
    for (i, b) in buttons.iter().enumerate() {
        button_grid.set_entry(b.clone(), Vec2i::new(i as i32, 0), true, false);
        button_grid_width += b.borrow().get_size().x;
    }
    for (i, b) in buttons.iter().enumerate() {
        let w = b.borrow().get_size().x;
        button_grid.set_col_width_perc(i as i32, (w + horiz_padding) / button_grid_width, true);
    }

    let height = buttons[0].borrow().get_size().y + button_grid_vert_padding(themed) + 2.0;
    button_grid.set_size(button_grid_width, height);
    let h = button_grid.get_size().y;
    button_grid.set_row_height_perc(1, 2.0 / h, true); // spacer row to deal with dropshadow to make buttons look centered

    gui_component::make(button_grid)
}

/// Batocera's `makeVerticalButtonGrid` (upstream 96f54613): the buttons
/// stacked in one column, all as wide as the widest, for a row that does
/// not fit on screen.
pub fn make_vertical_button_grid(
    buttons: &[Rc<RefCell<ButtonComponent>>],
) -> Rc<RefCell<ComponentGrid>> {
    let themed = menu_theme().themed;
    let vert_padding = button_grid_vert_padding(themed);
    let button_width = buttons
        .iter()
        .map(|b| b.borrow().get_size().x)
        .fold(0.0, f32::max);
    let row_height = buttons[0].borrow().get_size().y + vert_padding / 2.0;

    let mut rows = 0;
    let mut height = vert_padding / 2.0;
    for b in buttons {
        let h = b.borrow().get_size().y;
        b.borrow_mut().set_size(button_width, h);
        rows += 1;
        height += row_height;
    }
    let mut button_grid = ComponentGrid::new(Vec2i::new(1, rows));
    for (i, b) in (0..).zip(buttons) {
        button_grid.set_entry(b.clone(), Vec2i::new(0, i), true, false);
    }
    button_grid.set_size(button_width + button_grid_horiz_padding(themed), height);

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

/// The row of ES's menus' `addEntry(name, color, add_arrow, func)` (and
/// Batocera's `addSubMenu`): `name` in the menu theme's text font and
/// color, the arrow when `add_arrow`, A runs `func`.
pub fn entry_row(name: &str, add_arrow: bool, func: impl Fn() + 'static) -> ComponentListRow {
    let mut row = ComponentListRow::new();
    row.add_element(menu_text(name, Alignment::start()), true, true);
    if add_arrow {
        row.add_element(make_arrow(), false, true);
    }
    row.make_accept_input_handler(func);
    row
}

/// Adds an [`entry_row`] to `menu`.
pub fn add_entry_row(
    menu: &Rc<RefCell<MenuComponent>>,
    name: &str,
    add_arrow: bool,
    func: impl Fn() + 'static,
) {
    let row = entry_row(name, add_arrow, func);
    menu.borrow_mut().add_row(&row, false);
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

    #[test]
    fn entry_rows_have_the_label_the_arrow_and_run_on_a() {
        use crate::core::backend::keycodes::SDLK_RETURN;
        use crate::core::input_config::DEVICE_KEYBOARD;
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let ran = Rc::new(Cell::new(0));
        for arrow in [true, false] {
            let r = ran.clone();
            let row = entry_row("ENTRY", arrow, move || r.set(r.get() + 1));
            assert_eq!(row.elements.len(), if arrow { 2 } else { 1 });
            {
                let text = row.elements[0].component.borrow();
                let text = text.as_any().downcast_ref::<TextComponent>().unwrap();
                assert_eq!(text.text(), "ENTRY");
                assert_eq!(text.get_color(), menu_theme().text_color);
            }
            if arrow {
                assert!(
                    row.elements[1]
                        .component
                        .borrow()
                        .as_any()
                        .is::<ImageComponent>()
                );
            }
            let handler = row.input_handler.clone().unwrap();
            let a = Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_RETURN, 1, true);
            assert!(handler(&keyboard(), a));
        }
        assert_eq!(ran.get(), 2);
        // added to a menu: one more row
        let menu = gui_component::make(MenuComponent::new("TITLE"));
        add_entry_row(&menu, "ENTRY", true, || {});
        assert_eq!(menu.borrow().list().borrow().size(), 1);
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

    /// A popup zooming in or out (the info popups, the volume box): the
    /// layer is computed for the frame at full scale and drawn stretched
    /// with it, computed again only when the popup moves.
    #[test]
    fn scaled_popup_layer_is_computed_once_per_place() {
        let _lock = crate::core::test_lock::lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        test_util::use_blur_menu_theme(true);
        let mut shader = MenuFrameShader::from_menu_theme();
        assert!(shader.is_active());
        let mut frame = NinePatchComponent::new(":/frame.png");
        menu_theme().apply_frame(&mut frame);
        frame.fit_to(Vec2::new(200.0, 100.0), Vec3::ZERO, Vec2::new(-32.0, -32.0));

        let mut rest = Transform::IDENTITY;
        rest.translate(Vec3::new(100.0, 50.0, 0.0));
        let mut draw = |shader: &mut MenuFrameShader, rest: &Transform, trans: &Transform| {
            crate::core::renderer::draw_rect(0.0, 0.0, 1280.0, 720.0, 0x336699FF, 0x336699FF);
            shader.render_scaled(&mut frame, rest, trans, 128);
            rec.frame()
        };
        // at full scale: the frame's inside (200x100, corners of 16 px:
        // 8 px in)
        let full = draw(&mut shader, &rest, &rest);
        let layer = full[1].texture.clone().expect("the blurred area");
        assert_eq!((layer.width(), layer.height()), (184, 84));
        assert_eq!(full[1].verts[0].pos, Vec2::new(108.0, 58.0));
        assert_eq!(full[1].verts[0].col, 0xFFFFFF80);
        // zoomed to half: the same texture, drawn over the zoomed frame
        let mut half = rest;
        half.scale(0.5);
        let zoomed = draw(&mut shader, &rest, &half);
        assert!(Rc::ptr_eq(&layer, zoomed[1].texture.as_ref().unwrap()));
        assert_eq!(zoomed[1].verts[0].pos, Vec2::new(104.0, 54.0));
        assert_eq!(zoomed[1].verts[3].pos, Vec2::new(196.0, 96.0));
        // the popup moved: computed again
        rest.translate(Vec3::new(0.0, 30.0, 0.0));
        let moved = draw(&mut shader, &rest, &rest);
        assert!(!Rc::ptr_eq(&layer, moved[1].texture.as_ref().unwrap()));
        test_util::use_blur_menu_theme(false);
    }

    /// Batocera's `animateTo` on a menu: zoomed from nothing and faded in
    /// (its frame too); its `menuShader` layer computed once, at rest, and
    /// drawn stretched over the zooming frame.
    #[test]
    fn opening_menu_zooms_fades_and_blurs_its_place_once() {
        use crate::core::gui_component::animate_flags::{OPACITY, SCALE};
        let _lock = crate::core::test_lock::lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        test_util::use_blur_menu_theme(true);
        let mut m = MenuComponent::new("settings");
        m.add_with_label("volume", make_arrow(), false, true);
        let to = Vec2::new(280.0, 100.0);
        m.animate_to(to, to, OPACITY | SCALE);
        assert!(m.is_opening());
        assert_eq!((m.get_scale(), m.get_opacity()), (0.0, 0));
        // the frame fades with the menu
        assert_eq!(m.background().borrow().get_edge_color(), 0x24242400);

        let frame_layer = |m: &mut MenuComponent| {
            let cmds = test_util::draw_over_flat(&rec, m);
            test_util::menu_shader_layers(&cmds)
                .first()
                .and_then(|c| c.texture.clone())
        };
        m.update(60);
        let layer = frame_layer(&mut m).expect("the blurred area");
        m.update(60);
        assert!(Rc::ptr_eq(&layer, &frame_layer(&mut m).unwrap()));
        let half = m.background().borrow().get_edge_color() & 0xFF;
        assert!(half > 0 && half < 0xD0, "{half:x}");
        m.update(400);
        assert!(!m.is_opening());
        assert_eq!((m.get_scale(), m.get_opacity()), (1.0, 255));
        assert_eq!(m.get_position(), Vec3::new(280.0, 100.0, 0.0));
        assert_eq!(m.background().borrow().get_edge_color(), 0x242424D0);
        // at rest: the same layer (the place did not change)
        assert!(Rc::ptr_eq(&layer, &frame_layer(&mut m).unwrap()));
        test_util::use_blur_menu_theme(false);
    }

    /// Batocera's layout with a `batocera` menu theme: paddings relative
    /// to the screen, lines under the title and above the buttons, the
    /// menus filling a small screen, centered. RetroPie themes keep ES's.
    #[test]
    fn batocera_menu_layout() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let make = || {
            let mut m = MenuComponent::new("settings");
            m.add_row(&row(50.0), false);
            m.add_button("ok", "accept", || {});
            m.add_button("back", "back", || {});
            m
        };

        // ES: 10 / 32 px paddings, no grid lines, ES's place
        test_util::use_blur_menu_theme(false);
        let es = make();
        let b = es.buttons()[0].borrow().get_size();
        let grid = es.get_button_grid().unwrap().clone();
        assert!((grid.borrow().get_col_width(0) - (b.x + 10.0)).abs() < 1e-3);
        assert_eq!(grid.borrow().get_size().y, b.y + 34.0);
        assert!(es.grid().borrow().lines().is_empty());
        assert_eq!(
            menu_position(es.get_size()),
            Vec3::new((1280.0 - 720.0) / 2.0, 720.0 * 0.15, 0.0)
        );

        // Batocera: 0.52 % of the width, 2.96 % of the height; the button
        // text padded by max(12, 1.4 % of the width)
        test_util::use_blur_menu_theme(true);
        let m = make();
        let b = m.buttons()[0].borrow().get_size();
        let font = menu_theme().text_font();
        let ok = font.size_text("OK", DEFAULT_LINE_SPACING);
        let delete = font.size_text("DELETE", DEFAULT_LINE_SPACING);
        assert!((b.x - (ok.x + 17.92).max(delete.x + 17.92)).abs() < 1e-3);
        let grid = m.get_button_grid().unwrap().clone();
        assert!((grid.borrow().get_col_width(0) - (b.x + 1280.0 * 0.0052083333)).abs() < 1e-2);
        assert!((grid.borrow().get_size().y - (b.y + 720.0 * 0.0296296 + 2.0)).abs() < 1e-3);
        // two lines: under the title, above the buttons
        assert_eq!(m.grid().borrow().lines().len(), 4);
        assert_eq!(m.get_size().x, 720.0);

        // full-screen menus, centered
        crate::core::settings::set_string("FullScreenMenu", "true");
        let full = make();
        assert_eq!(full.get_size(), Vec2::new(1280.0, 720.0));
        assert_eq!(menu_position(full.get_size()), Vec3::ZERO);
        // a small output fills them only with a `batocera` theme
        crate::core::settings::set_string("FullScreenMenu", "");
        use crate::core::theme_data::environment::{self as env, ThemeEnvironment};
        env::set_environment(ThemeEnvironment {
            small_screen: true,
            ..ThemeEnvironment::default()
        });
        assert_eq!(make().get_size(), Vec2::new(1280.0, 720.0));
        test_util::use_blur_menu_theme(false);
        assert_eq!(make().get_size().x, 720.0);
        env::set_environment(ThemeEnvironment::default());
    }

    /// `setTitleImage`: at the right of the title (the title then aligned
    /// to the left, padded), or in place of the title and subtitle.
    #[test]
    fn title_image_beside_or_in_place_of_the_title() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        test_util::use_blur_menu_theme(false);
        let mut m = MenuComponent::new("achievements");
        m.add_row(&row(50.0), false);
        let title_h = m.title_height();
        let image = gui_component::make(ImageComponent::new());
        image.borrow_mut().set_image(":/frame.png", false);
        m.set_title_image(Some(MenuTitleImage::image(image.clone())), false);
        // the header holds it; the title keeps its height
        assert!((m.title_height() - title_h).abs() < 1e-3);
        let width = m.get_size().x;
        let pad = 1280.0 * 0.012;
        let column = width * (1.0 - title_h / 720.0);
        {
            let t = m.title().borrow();
            assert_eq!(t.get_horizontal_alignment(), Alignment::Left);
            assert_eq!(t.get_position().x, pad);
            assert!((t.get_size().x - (column - 2.0 * pad)).abs() < 1e-3);
        }
        // fitted in the title's height less 15 % on each side, centered in
        // its column
        let size = image.borrow().get_size();
        assert!(size.y > 0.0 && size.y <= title_h * 0.7 + 1e-3, "{size:?}");
        m.render(&Transform::IDENTITY);
        let pos = image.borrow().get_position();
        assert!((pos.x + size.x / 2.0 - (column + (width - column) / 2.0)).abs() <= 1.0);
        assert!((pos.y + size.y / 2.0 - title_h / 2.0).abs() <= 1.0);

        // in place of the title
        m.set_subtitle("fake");
        m.set_title_image(Some(MenuTitleImage::image(image.clone())), true);
        assert!(!m.title().borrow().is_visible());
        m.render(&Transform::IDENTITY);
        let size = image.borrow().get_size();
        let pos = image.borrow().get_position();
        assert!((pos.x + size.x / 2.0 - width / 2.0).abs() <= 1.0);

        // removed: the title is back, centered, alone in its cell
        m.set_title_image(None, false);
        m.set_subtitle("");
        assert!(m.title().borrow().is_visible());
        assert_eq!(
            m.title().borrow().get_horizontal_alignment(),
            Alignment::Center
        );
        assert!((m.title_height() - title_h).abs() < 1e-3);
    }
}
