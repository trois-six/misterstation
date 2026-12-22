//! The fonts, colors and images of the card: the menu theme's, and the
//! theme's `controlcenter` view, in which Batocera reads the element
//! `card`: the `size` of a `container` (the largest part of the screen's
//! width and height it takes) and the `color` of a `menuBackground`.

use std::rc::Rc;

use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_theme::menu_theme;
use crate::core::gui_component::GuiComponent;
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::resources::font::Font;
use crate::core::theme_data::menu::get_default_theme;

/// The view of the theme.
pub const VIEW: &str = "controlcenter";
const ICON_FONT: &str = ":/fonts/fontawesome-webfont.ttf";
/// The value of a graph above its limit.
pub const WARNING: u32 = 0xE5A2_3AFF;

/// `color` with the opacity `alpha`.
pub const fn with_alpha(color: u32, alpha: u32) -> u32 {
    (color & 0xFFFF_FF00) | (alpha & 0xFF)
}

pub struct Fonts {
    pub title: Rc<Font>,
    pub text: Rc<Font>,
    pub footer: Rc<Font>,
    /// The second lines.
    pub sub: Rc<Font>,
    /// The title of the music.
    pub player: Rc<Font>,
    /// Batocera's icons (every font's fallback there; ours, without a
    /// `batocera` theme, lacks the player's), at the sizes of the text and
    /// of the title of the music.
    pub icons: Rc<Font>,
    pub player_icons: Rc<Font>,
}

#[derive(Clone, Copy)]
pub struct Colors {
    pub background: u32,
    pub text: u32,
    pub dim: u32,
    pub selector: u32,
    pub selector_end: u32,
    pub selector_horizontal: bool,
    pub selected: u32,
    /// Under the sliders, the buttons, the graphs.
    pub track: u32,
    pub title: u32,
    pub footer: u32,
    pub separator: u32,
    pub scrollbar: u32,
}

/// A small image drawn at the height asked and in the color asked.
pub struct Icon(ImageComponent);

impl Icon {
    fn new(path: &str, flip: bool) -> Self {
        let mut image = ImageComponent::new();
        image.set_image(path, false);
        image.set_flip_x(flip);
        Self(image)
    }

    /// The width it has at `height`.
    pub fn width(&mut self, height: f32) -> f32 {
        #[allow(clippy::float_cmp)] // (the height last set)
        if self.0.get_size().y != height {
            self.0.set_resize(0.0, height);
        }
        self.0.get_size().x
    }

    /// Draws it; its width.
    pub fn draw(&mut self, at: Vec2, height: f32, color: u32, trans: &Transform) -> f32 {
        let width = self.width(height);
        self.0.set_color_shift(color);
        self.0.set_position(at.x, at.y, 0.0);
        self.0.render(trans);
        width
    }
}

pub struct Icons {
    pub on: Icon,
    pub off: Icon,
    /// Opens a list.
    pub arrow: Icon,
    /// Around the value left and right change.
    pub previous: Icon,
    pub next: Icon,
    pub knob: Icon,
}

pub struct Look {
    pub fonts: Fonts,
    pub colors: Colors,
    pub icons: Icons,
    /// The width and height the theme gives; 0: Batocera's own.
    pub size: Vec2,
    /// The size of the text, the measure of everything.
    pub unit: f32,
    pub row: f32,
    pub pad: f32,
}

/// `font` at `factor` times its size, at least `least` pixels.
fn scaled(font: &Font, factor: f32, least: f32) -> Rc<Font> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let size = ((font.get_size() as f32 * factor) as i32).max(least as i32);
    Font::get(size, font.get_path())
}

impl Look {
    /// For an output `output_height` pixels high.
    #[must_use]
    pub fn new(output_height: f32) -> Self {
        let menu = menu_theme();
        let text = menu.text_font();
        let footer = menu.footer_font();
        let fonts = Fonts {
            title: menu.title_font(),
            // themes made for a TV are too small on a handheld
            sub: scaled(&text, 0.72, output_height * 0.024),
            player: scaled(&text, 1.5, 0.0),
            icons: Font::get(text.get_size(), ICON_FONT),
            player_icons: Font::get(scaled(&text, 1.5, 0.0).get_size(), ICON_FONT),
            footer: scaled(&footer, 1.0, output_height * 0.022),
            text,
        };
        let or = |color: u32, other: u32| {
            if color.trailing_zeros() >= 8 {
                other
            } else {
                color
            }
        };
        let track = with_alpha(menu.text_color, 0x20);
        let dim = with_alpha(menu.text_color, (menu.text_color & 0xFF) * 2 / 3);
        let mut look = Self {
            colors: Colors {
                // a translucent menu cannot be read over a game
                background: with_alpha(
                    menu.background_color,
                    (menu.background_color & 0xFF).max(0xF0),
                ),
                text: menu.text_color,
                dim,
                selector: menu.text_selector_color,
                selector_end: menu.text_selector_gradient_color,
                selector_horizontal: menu.text_selector_gradient_horizontal,
                selected: menu.text_selected_color,
                track,
                title: menu.title_color,
                footer: menu.footer_color,
                separator: if menu.themed {
                    or(menu.grid_separator_color, track)
                } else {
                    track
                },
                scrollbar: or(menu.scrollbar.color, dim),
            },
            icons: Icons {
                on: Icon::new(&menu.icons.on, false),
                off: Icon::new(&menu.icons.off, false),
                arrow: Icon::new(&menu.icon_arrow, false),
                previous: Icon::new(&menu.icons.option_arrow, true),
                next: Icon::new(&menu.icons.option_arrow, false),
                knob: Icon::new(&menu.icons.knob, false),
            },
            size: Vec2::ZERO,
            #[allow(clippy::cast_precision_loss)]
            unit: fonts.text.get_size() as f32,
            row: fonts.text.get_height(1.5),
            pad: 0.0,
            fonts,
        };
        look.pad = 0.45 * look.unit;
        look.apply_theme();
        look
    }

    fn apply_theme(&mut self) {
        let Some(theme) = get_default_theme() else {
            return;
        };
        if let Some(card) = theme.get_element(VIEW, "card", "container")
            && card.has("size")
        {
            self.size = card.get_vec2("size");
        }
        if let Some(card) = theme.get_element(VIEW, "card", "menuBackground")
            && card.has("color")
        {
            self.colors.background = card.get_uint("color");
        }
    }

    /// The bar behind what is selected.
    pub fn draw_selector(&self, x: f32, y: f32, w: f32, h: f32, trans: &Transform) {
        let colors = &self.colors;
        renderer::set_matrix(trans);
        renderer::draw_rect_ex(
            x,
            y,
            w,
            h,
            colors.selector,
            colors.selector_end,
            colors.selector_horizontal,
            renderer::Blend::SrcAlpha,
            renderer::Blend::OneMinusSrcAlpha,
        );
    }
}
