//! Port of `es-core/src/components/BusyComponent.{h,cpp}`.

use std::cell::RefCell;
use std::rc::Rc;

use super::animated_image_component::{AnimatedImageComponent, AnimationDef, AnimationFrame};
use super::component_grid::ComponentGrid;
use super::menu_component::MenuFrameShader;
use super::menu_theme::menu_theme;
use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec2i};
use crate::core::renderer;
use crate::core::resources::font::Alignment;

// animation definition
static BUSY_ANIMATION_FRAMES: [AnimationFrame; 4] = [
    AnimationFrame {
        path: ":/busy_0.svg",
        time: 300,
    },
    AnimationFrame {
        path: ":/busy_1.svg",
        time: 300,
    },
    AnimationFrame {
        path: ":/busy_2.svg",
        time: 300,
    },
    AnimationFrame {
        path: ":/busy_3.svg",
        time: 300,
    },
];
const BUSY_ANIMATION_DEF: AnimationDef = AnimationDef {
    frames: &BUSY_ANIMATION_FRAMES,
    r#loop: true,
};

/// `class BusyComponent`.
pub struct BusyComponent {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    animation: Rc<RefCell<AnimatedImageComponent>>,
    text: Rc<RefCell<TextComponent>>,
    /// Batocera: the menu theme's `menuShader` under the frame (computed
    /// once per frame position: Batocera recomputes it on every frame).
    menu_shader: MenuFrameShader,
}

impl Default for BusyComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl BusyComponent {
    /// `BusyComponent(window)`.
    ///
    /// Batocera: the menu theme's frame, text font and color (ES's by
    /// default), and its `menuShader` under the frame.
    pub fn new() -> Self {
        let theme = menu_theme();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(5, 3)));

        let animation = gui_component::make(AnimatedImageComponent::new());
        animation.borrow_mut().load(&BUSY_ANIMATION_DEF);
        let text = gui_component::make(TextComponent::with_text(
            tr("WORKING..."),
            theme.text_font(),
            theme.text_color,
            Alignment::Left,
        ));

        // col 0 = animation, col 1 = spacer, col 2 = text
        {
            let mut g = grid.borrow_mut();
            g.set_entry(animation.clone(), Vec2i::new(1, 1), false, true);
            g.set_entry(text.clone(), Vec2i::new(3, 1), false, true);
        }

        let mut base = GuiComponentBase::new();
        base.add_child(background.clone());
        base.add_child(grid.clone());

        Self {
            base,
            background,
            grid,
            animation,
            text,
            menu_shader: MenuFrameShader::from_menu_theme(),
        }
    }

    /// `reset`: reset to frame 0.
    pub fn reset(&mut self) {
        //mAnimation->reset();
    }

    /// `setText` (Batocera), from the UI thread: the label, the layout
    /// fitted to it.
    pub fn set_text(&mut self, text: &str) {
        self.text.borrow_mut().set_text(text);
        self.on_size_changed();
    }

    /// The label.
    pub fn text(&self) -> String {
        self.text.borrow().text().to_owned()
    }

    /// `mBackground`.
    pub fn background(&self) -> &Rc<RefCell<NinePatchComponent>> {
        &self.background
    }
}

impl GuiComponent for BusyComponent {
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

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.grid.borrow_mut().set_size_v(size);

        if size.x == 0.0 || size.y == 0.0 {
            return;
        }

        let middle_spacer_width = 0.01 * renderer::get_screen_width() as f32;
        let text_height = self
            .text
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        self.text.borrow_mut().set_size(0.0, text_height);
        let text_width = self.text.borrow().get_size().x + 4.0;

        let mut grid = self.grid.borrow_mut();
        grid.set_col_width_perc(1, text_height / size.x, true); // animation is square
        grid.set_col_width_perc(2, middle_spacer_width / size.x, true);
        grid.set_col_width_perc(3, text_width / size.x, true);

        grid.set_row_height_perc(1, text_height / size.y, true);

        let fit = Vec2::new(
            grid.get_col_width(1) + grid.get_col_width(2) + grid.get_col_width(3),
            text_height + 2.0,
        );
        drop(grid);
        let animation_position = self.animation.borrow().get_position();
        self.background
            .borrow_mut()
            .fit_to(fit, animation_position, Vec2::new(0.0, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::resources::font::{FONT_PATH_REGULAR, Font, font_size_medium};

    #[test]
    fn layout_centers_animation_and_text() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let mut b = BusyComponent::new();
        assert_eq!(b.animation.borrow().frame_count(), 4);
        b.set_size(500.0, 300.0);

        let font = Font::get(font_size_medium() as i32, FONT_PATH_REGULAR);
        let h = font.get_letter_height();
        let text_w = font.size_text("WORKING...", 1.5).x + 4.0;
        let spacer = 0.01 * renderer::get_screen_width() as f32;

        let grid = b.grid.borrow();
        assert!((grid.get_col_width(1) - h).abs() < 1e-3);
        assert!((grid.get_col_width(3) - text_w).abs() < 1e-3);
        // the two outer columns share the free width
        let outer = (500.0 - h - spacer - text_w) / 2.0;
        assert!((grid.get_col_width(0) - outer).abs() < 1e-3);
        assert!((grid.get_row_height(1) - h).abs() < 1e-3);

        let anim = b.animation.borrow();
        assert!((anim.get_position().x - outer).abs() < 1e-3);
        assert!((anim.get_size().x - h).abs() < 1e-3);

        // the frame surrounds animation + spacer + text, 16px corners
        let bg = b.background.borrow();
        let w = h + spacer + text_w;
        assert!((bg.get_size().x - (w + 32.0)).abs() < 1e-3);
        assert!((bg.get_size().y - (h + 2.0 + 32.0)).abs() < 1e-3);
        assert!((bg.get_position().x - (outer - 16.0)).abs() < 1e-3);
        drop((grid, anim, bg));

        b.reset();
        b.update(300);
        assert_eq!(b.animation.borrow().current_frame(), 1);
    }
}
