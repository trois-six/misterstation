//! Port of `es-app/src/components/RatingComponent.{h,cpp}`.
//!
//! Used to visually display/edit some sort of "score" - e.g. 5/10, 3/5, etc.
//! `set_size(x, y)` works a little differently than you might expect:
//!   * (0, y != 0) - x will be automatically calculated (5*y).
//!   * (x != 0, 0) - y will be automatically calculated (x/5).
//!   * (x != 0, y != 0) - you better be sure x = y*5
//!
//! The eight vertices (filled quad, unfilled quad) live inline and are
//! rebuilt only when ES rebuilds them (value, size, color or opacity).

use std::rc::Rc;

use crate::core::gui_component::{GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2};
use crate::core::renderer::{self, Vertex};
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{ThemeData, theme_flags};

/// `NUM_RATING_STARS`.
pub const NUM_RATING_STARS: i32 = 5;

/// `Renderer::convertColor`: the renderer takes ES colors, so the identity.
fn convert_color(color: u32) -> u32 {
    color
}

/// `TextureResource::get(path, true)`: tiled, not forced, dynamic, blocking.
fn get_tiled_texture(path: &str) -> Rc<TextureResource> {
    TextureResource::get(path, true, false, true, true)
}

/// `std::stof`: C `strtof` on the leading part of the string. Returns
/// `None` when no conversion can be performed (ES throws
/// `std::invalid_argument` there).
fn stof(value: &str) -> Option<f32> {
    let parsed = crate::core::utils::c_num::strtof(value);
    (parsed.consumed != 0).then_some(parsed.value)
}

/// `std::ostream << float` (default precision 6, `%g`).
fn ostream_float(value: f32) -> String {
    crate::core::utils::c_num::ostream_float(value)
}

/// `class RatingComponent`.
pub struct RatingComponent {
    base: GuiComponentBase,

    value: f32,

    vertices: [Vertex; 8],

    color_shift: u32,

    filled_texture: Rc<TextureResource>,
    unfilled_texture: Rc<TextureResource>,

    /// Batocera's `mUnfilledColor` (a `batocera` theme's `unfilledColor`,
    /// else its `color`); `None`: the unfilled stars take the color shift
    /// like the filled ones (ES).
    unfilled_color: Option<u32>,
    /// Batocera's `horizontalAlignment` `right`: the stars end at the
    /// component's right edge.
    align_right: bool,
}

impl Default for RatingComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl RatingComponent {
    /// `RatingComponent(window)`.
    pub fn new() -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            value: 0.5,
            vertices: [Vertex::default(); 8],
            color_shift: 0xFFFFFFFF,
            filled_texture: get_tiled_texture(":/star_filled.svg"),
            unfilled_texture: get_tiled_texture(":/star_unfilled.svg"),
            unfilled_color: None,
            align_right: false,
        };
        c.base
            .set_size_raw(Vec2::new(64.0 * NUM_RATING_STARS as f32, 64.0));
        c.update_vertices();
        c.update_colors();
        c
    }

    /// `setColorShift`: multiply all pixels in the image by this color when
    /// rendering.
    pub fn set_color_shift(&mut self, color: u32) {
        self.color_shift = color;
        self.update_colors();
    }

    /// `updateVertices`.
    fn update_vertices(&mut self) {
        let num_stars = NUM_RATING_STARS as f32;
        let h = self.get_size().y; // is the same as a single star's width
        let w = self.get_size().y * self.value * num_stars;
        let fw = self.get_size().y * num_stars;
        let value = self.value;
        // Batocera's ALIGN_RIGHT: the stars start `fw` before the right edge
        let x = if self.align_right {
            self.get_size().x - fw
        } else {
            0.0
        };

        self.vertices[0] = Vertex::new(Vec2::new(x, 0.0), Vec2::new(0.0, 1.0), 0);
        self.vertices[1] = Vertex::new(Vec2::new(x, h), Vec2::new(0.0, 0.0), 0);
        self.vertices[2] = Vertex::new(Vec2::new(x + w, 0.0), Vec2::new(value * num_stars, 1.0), 0);
        self.vertices[3] = Vertex::new(Vec2::new(x + w, h), Vec2::new(value * num_stars, 0.0), 0);

        self.vertices[4] = Vertex::new(Vec2::new(x, 0.0), Vec2::new(0.0, 1.0), 0);
        self.vertices[5] = Vertex::new(Vec2::new(x, h), Vec2::new(0.0, 0.0), 0);
        self.vertices[6] = Vertex::new(Vec2::new(x + fw, 0.0), Vec2::new(num_stars, 1.0), 0);
        self.vertices[7] = Vertex::new(Vec2::new(x + fw, h), Vec2::new(num_stars, 0.0), 0);

        self.update_colors();

        // round vertices
        for v in &mut self.vertices {
            v.pos = v.pos.round();
        }
    }

    /// `updateColors`.
    fn update_colors(&mut self) {
        let opacity = (f64::from(self.base.opacity) / 255.0) as f32;
        let with_opacity = |c: u32| {
            convert_color((c & 0xFFFFFF00) | u32::from(((c & 0xFF) as f32 * opacity) as u8))
        };
        let color = with_opacity(self.color_shift);
        let unfilled = self.unfilled_color.map_or(color, with_opacity);

        for v in &mut self.vertices[..4] {
            v.col = color;
        }
        for v in &mut self.vertices[4..] {
            v.col = unfilled;
        }
    }

    /// The eight vertices (filled quad, then unfilled quad), as last built.
    #[cfg(test)]
    pub fn vertices(&self) -> &[Vertex; 8] {
        &self.vertices
    }
}

impl GuiComponent for RatingComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// `setValue`: should be a normalized float (in the range [0..1]) - if
    /// it's not, it will be clamped.
    fn set_value(&mut self, value: &str) {
        if value.is_empty() {
            self.value = 0.0;
        } else {
            // ES's `stof` throws (and ES terminates) on a string without a
            // number; the value becomes 0 here instead.
            self.value = stof(value).unwrap_or_else(|| {
                log::error!("RatingComponent: invalid value \"{value}\"");
                0.0
            });
            self.value = self.value.clamp(0.0, 1.0);
        }

        self.update_vertices();
    }

    /// `getValue`.
    fn get_value(&self) -> String {
        // do not use std::to_string here as it will use the current locale
        // and that sometimes encodes decimals as commas
        ostream_float(self.value)
    }

    /// ES quirk: unlike `GuiComponent::setOpacity`, the opacity is not
    /// propagated to the children.
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        self.update_colors();
    }

    fn on_size_changed(&mut self) {
        let mut size = self.base.size();
        if size.y == 0.0 {
            size.y = size.x / NUM_RATING_STARS as f32;
        } else if size.x == 0.0 {
            size.x = size.y * NUM_RATING_STARS as f32;
        }
        self.base.set_size_raw(size);

        if size.y > 0.0 {
            let height_px = math::round(size.y) as usize;
            self.filled_texture.rasterize_at(height_px, height_px);
            self.unfilled_texture.rasterize_at(height_px, height_px);
        }

        self.update_vertices();
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);

        self.unfilled_texture.bind();
        // Batocera loads the stars `linear`
        renderer::set_texture_linear(true);
        renderer::draw_triangle_strips(&self.vertices[4..8]);

        self.filled_texture.bind();
        renderer::set_texture_linear(true);
        renderer::draw_triangle_strips(&self.vertices[0..4]);

        self.base.render_children(&trans);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_ok(), input) && input.value != 0 {
            self.value += 1.0 / NUM_RATING_STARS as f32;
            if self.value > 1.0 {
                self.value = 0.0;
            }

            self.update_vertices();
        }

        // GuiComponent::input
        self.base.input_children(config, input)
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);

        use theme_flags::*;

        let Some(elem) = theme.get_element(view, element, "rating") else {
            return;
        };

        let mut img_changed = false;
        if properties & PATH != 0 && elem.has("filledPath") {
            self.filled_texture = get_tiled_texture(elem.get_string("filledPath"));
            img_changed = true;
        }
        if properties & PATH != 0 && elem.has("unfilledPath") {
            self.unfilled_texture = get_tiled_texture(elem.get_string("unfilledPath"));
            img_changed = true;
        }

        if properties & COLOR != 0 && elem.has("color") {
            self.set_color_shift(elem.get_uint("color"));
        }

        if theme.is_batocera() {
            // Batocera: the unfilled stars' own color (carbon's grey
            // unfilled stars drawn with the filled star's image), the
            // stars' alignment and a fixed value
            if properties & COLOR != 0 {
                self.unfilled_color = Some(if elem.has("unfilledColor") {
                    elem.get_uint("unfilledColor")
                } else {
                    self.color_shift
                });
                self.update_colors();
            }
            if properties & ALIGNMENT != 0 && elem.has("horizontalAlignment") {
                self.align_right = elem.get_string("horizontalAlignment") == "right";
                self.update_vertices();
            }
            if elem.has("value") {
                self.value = elem.get_float("value").clamp(0.0, 1.0);
                self.update_vertices();
            }
        }

        if img_changed {
            self.on_size_changed();
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            crate::core::input_config::button_ok().to_owned(),
            "add star".to_owned(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::keycodes::{SDLK_a, SDLK_b};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        c.map_input(
            "a",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_a, 1, true),
        );
        c
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    #[test]
    fn defaults_to_half_and_five_stars_of_64px() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let r = RatingComponent::new();
        assert_eq!(r.get_size(), Vec2::new(320.0, 64.0));
        assert_eq!(r.get_value(), "0.5");
        let v = r.vertices();
        assert_eq!(v[2].pos, Vec2::new(160.0, 0.0));
        assert_eq!(v[3].pos, Vec2::new(160.0, 64.0));
        assert_eq!(v[2].tex, Vec2::new(2.5, 1.0));
        assert_eq!(v[6].pos, Vec2::new(320.0, 0.0));
        assert_eq!(v[7].tex, Vec2::new(5.0, 0.0));
        assert!(v.iter().all(|v| v.col == 0xFFFFFFFF));
    }

    #[test]
    fn values_map_to_filled_width_and_clamp() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut r = RatingComponent::new();
        r.set_value("0.7");
        assert_eq!(r.get_value(), "0.7");
        // 64 * 0.7 * 5 = 224 (rounded)
        assert_eq!(r.vertices()[2].pos.x, 224.0);
        assert_eq!(r.vertices()[2].tex.x, 0.7f32 * 5.0);
        r.set_value("1.5");
        assert_eq!(r.get_value(), "1");
        assert_eq!(r.vertices()[3].pos.x, 320.0);
        r.set_value("-3");
        assert_eq!(r.get_value(), "0");
        assert_eq!(r.vertices()[2].pos.x, 0.0);
        r.set_value("");
        assert_eq!(r.get_value(), "0");
        // leading number only, like stof
        r.set_value("0.25stars");
        assert_eq!(r.get_value(), "0.25");
        assert_eq!(r.vertices()[2].pos.x, 80.0);
        r.set_value("garbage");
        assert_eq!(r.get_value(), "0");
        r.set_value("0.123456789");
        assert_eq!(r.get_value(), "0.123457");
    }

    #[test]
    fn size_derives_the_missing_axis() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut r = RatingComponent::new();
        r.set_size(0.0, 32.0);
        assert_eq!(r.get_size(), Vec2::new(160.0, 32.0));
        r.set_size(100.0, 0.0);
        assert_eq!(r.get_size(), Vec2::new(100.0, 20.0));
        // the stars are as wide as the height
        assert_eq!(r.vertices()[6].pos.x, 100.0);
        r.set_value("0.33");
        // 20 * 0.33 * 5 = 33 (rounded half up)
        assert_eq!(r.vertices()[2].pos.x, 33.0);
    }

    #[test]
    fn color_shift_and_opacity_scale_alpha() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut r = RatingComponent::new();
        r.set_color_shift(0xFF000080);
        assert!(r.vertices().iter().all(|v| v.col == 0xFF000080));
        r.set_opacity(128);
        // 0x80 * (128 / 255) = 64.25
        assert!(r.vertices().iter().all(|v| v.col == 0xFF000040));
        r.set_value("1");
        assert!(r.vertices().iter().all(|v| v.col == 0xFF000040));
    }

    #[test]
    fn a_adds_a_star_and_wraps_to_zero() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let mut r = RatingComponent::new();
        assert!(!r.input(&cfg, key(SDLK_a, 1)));
        assert_eq!(r.get_value(), "0.7");
        r.input(&cfg, key(SDLK_a, 0));
        assert_eq!(r.get_value(), "0.7");
        r.input(&cfg, key(SDLK_b, 1));
        assert_eq!(r.get_value(), "0.7");
        r.input(&cfg, key(SDLK_a, 1));
        assert_eq!(r.get_value(), "0.9");
        r.input(&cfg, key(SDLK_a, 1));
        assert_eq!(r.get_value(), "0");
        assert_eq!(
            r.get_help_prompts(),
            vec![("a".to_owned(), "add star".to_owned())]
        );
    }

    #[test]
    fn theme_sets_color_and_textures() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let theme = test_util::theme(
            r#"<view name="detailed">
                <rating name="md_rating">
                    <pos>0.5 0.5</pos>
                    <size>0 0.1</size>
                    <color>11223344</color>
                    <filledPath>:/star_unfilled.svg</filledPath>
                </rating>
            </view>"#,
        );
        let mut r = RatingComponent::new();
        r.apply_theme(&theme, "detailed", "md_rating", theme_flags::ALL);
        assert_eq!(r.get_position().x, 640.0);
        assert_eq!(r.get_size(), Vec2::new(360.0, 72.0));
        assert!(r.vertices().iter().all(|v| v.col == 0x11223344));
        // the textures are rasterized at the height
        assert_eq!(
            r.filled_texture.get_source_image_size(),
            Vec2::new(72.0, 72.0)
        );
        assert_eq!(
            r.unfilled_texture.get_source_image_size(),
            Vec2::new(72.0, 72.0)
        );
    }

    #[test]
    fn renders_unfilled_then_filled() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let mut r = RatingComponent::new();
        r.set_position(10.0, 20.0, 0.0);
        r.set_value("0.4");
        r.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0].verts[3].pos, Vec2::new(330.0, 84.0));
        assert_eq!(cmds[1].verts[3].pos, Vec2::new(10.0 + 128.0, 84.0));
        r.set_visible(false);
        r.render(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());
    }

    /// Carbon's game bar: Batocera's `unfilledColor` tints the unfilled
    /// stars (grey, drawn with the filled star's image) and
    /// `horizontalAlignment` `right` ends the stars at the right edge.
    #[test]
    fn batocera_unfilled_color_and_right_alignment() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <rating name="md_rating">
                   <pos>0 0</pos><size>0.25 0.05</size>
                   <color>FFFF00</color>
                   <unfilledColor>808080</unfilledColor>
                   <unfilledPath>:/star_filled.svg</unfilledPath>
                   <horizontalAlignment>right</horizontalAlignment>
                 </rating>
               </view>"#,
        );
        let mut r = RatingComponent::new();
        r.apply_theme(&theme, "detailed", "md_rating", theme_flags::ALL);
        r.set_value("0.6");
        let v = r.vertices();
        assert!(v[..4].iter().all(|v| v.col == 0xFFFF00FF));
        assert!(v[4..].iter().all(|v| v.col == 0x808080FF));
        // 320 wide, 36 high: five 36 px stars end at 320
        let size = r.get_size();
        assert_eq!(size, Vec2::new(320.0, 36.0));
        assert_eq!(v[4].pos.x, 320.0 - 180.0);
        assert_eq!(v[6].pos.x, 320.0);
        assert_eq!(v[2].pos.x, 140.0 + 108.0);

        // without `unfilledColor`, the unfilled stars take `color`
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <rating name="md_rating"><color>FF0000FF</color></rating>
               </view>"#,
        );
        let mut r = RatingComponent::new();
        r.apply_theme(&theme, "detailed", "md_rating", theme_flags::ALL);
        assert!(r.vertices().iter().all(|v| v.col == 0xFF0000FF));
    }
}
