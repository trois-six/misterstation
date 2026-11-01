//! Port of `es-core/src/components/MenuComponent.{h,cpp}`.
//!
//! The standard menu window: a `:/frame.png` background, a title, a
//! [`ComponentList`] of rows and an optional row of buttons, laid out in a
//! 1x3 [`ComponentGrid`].

use std::cell::RefCell;
use std::rc::Rc;

use super::button_component::ButtonComponent;
use super::component_grid::ComponentGrid;
use super::component_list::{ComponentList, ComponentListRow};
use super::i_list::IListComponent;
use super::image_component::ImageComponent;
use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::math::{self, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, Font, font_size_large, font_size_medium,
};
use crate::core::utils::string_util;

const BUTTON_GRID_VERT_PADDING: i32 = 32;
const BUTTON_GRID_HORIZ_PADDING: i32 = 10;

/// `TITLE_VERT_PADDING`.
pub fn title_vert_padding() -> f32 {
    renderer::get_screen_height() as f32 * 0.0637
}

/// `Font::get(FONT_SIZE_MEDIUM)`.
fn font_medium() -> Rc<Font> {
    Font::get(font_size_medium() as i32, Font::get_default_path())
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
}

impl MenuComponent {
    /// `MenuComponent(window, title)` with ES's default title font
    /// (`Font::get(FONT_SIZE_LARGE)`).
    pub fn new(title: &str) -> Self {
        Self::new_ex(
            title,
            Font::get(font_size_large() as i32, Font::get_default_path()),
        )
    }

    /// `MenuComponent(window, title, titleFont)`.
    pub fn new_ex(title: &str, title_font: Rc<Font>) -> Self {
        let background = gui_component::make(NinePatchComponent::new(""));
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 3)));

        let mut base = GuiComponentBase::new();
        base.add_child(background.clone());
        base.add_child(grid.clone());

        background.borrow_mut().set_image_path(":/frame.png");

        // set up title
        let title_cmp = gui_component::make(TextComponent::new());
        {
            let mut t = title_cmp.borrow_mut();
            t.set_horizontal_alignment(Alignment::Center);
            t.set_color(0x555555FF);
        }

        // set up list which will never change (externally, anyway)
        let list = ComponentList::new();

        let mut menu = Self {
            base,
            background,
            grid,
            title: title_cmp,
            list,
            button_grid: None,
            buttons: Vec::new(),
        };

        menu.set_title(title, title_font);
        menu.grid
            .borrow_mut()
            .set_entry(menu.title.clone(), Vec2i::new(0, 0), false, true);

        menu.grid
            .borrow_mut()
            .set_entry(menu.list.clone(), Vec2i::new(0, 1), true, true);

        menu.update_grid();
        menu.update_size();

        menu.grid.borrow_mut().reset_cursor();
        menu
    }

    /// `setTitle`.
    pub fn set_title(&mut self, title: &str, font: Rc<Font>) {
        let mut t = self.title.borrow_mut();
        t.set_text(&string_util::to_upper(title));
        t.set_font(Some(font));
    }

    /// `TITLE_HEIGHT`.
    fn title_height(&self) -> f32 {
        self.title
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height())
            + title_vert_padding()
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

    /// `updateSize`.
    fn update_size(&mut self) {
        let max_height = renderer::get_screen_height() as f32 * 0.75;
        let mut height = self.title_height()
            + self.list.borrow().get_total_row_height()
            + self.get_button_grid_height()
            + 2.0;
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

        let width = (renderer::get_screen_height())
            .min((renderer::get_screen_width() as f32 * 0.90) as i32) as f32;
        self.set_size(width, height);
    }

    /// `addRow(row, setCursorHere = false)`.
    pub fn add_row(&mut self, row: &ComponentListRow, set_cursor_here: bool) {
        self.list.borrow_mut().add_row(row, set_cursor_here);
        self.update_size();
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
                0x777777FF,
                Alignment::Left,
            )),
            true,
            true,
        );
        row.add_element(comp, false, invert_when_selected);
        self.add_row(&row, set_cursor_here);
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

    /// `updateGrid`.
    fn update_grid(&mut self) {
        if let Some(button_grid) = &self.button_grid {
            let button_grid: ComponentRef = button_grid.clone();
            self.grid.borrow_mut().remove_entry(&button_grid);
        }

        self.button_grid = None;

        if !self.buttons.is_empty() {
            let button_grid = make_button_grid(&self.buttons);
            self.grid
                .borrow_mut()
                .set_entry(button_grid.clone(), Vec2i::new(0, 2), true, false);
            self.button_grid = Some(button_grid);
        }
    }

    /// `setCursorToList`.
    pub fn set_cursor_to_list(&mut self) {
        let list: ComponentRef = self.list.clone();
        self.grid.borrow_mut().set_cursor_to(&list);
    }

    /// `setCursorToButtons`.
    pub fn set_cursor_to_buttons(&mut self) {
        let button_grid: ComponentRef = self
            .button_grid
            .clone()
            .expect("setCursorToButtons without buttons");
        self.grid.borrow_mut().set_cursor_to(&button_grid);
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

    /// `mBackground`.
    pub fn background(&self) -> &Rc<RefCell<NinePatchComponent>> {
        &self.background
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
        let mut grid = self.grid.borrow_mut();
        grid.set_row_height_perc(0, title_height / size.y, true);
        grid.set_row_height_perc(2, button_grid_height / size.y, true);

        grid.set_size_v(size);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.grid.borrow_mut().get_help_prompts()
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
        b.set_image(":/arrow.svg", false);
        b.set_resize(0.0, math::round(font_medium().get_letter_height()));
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
}
