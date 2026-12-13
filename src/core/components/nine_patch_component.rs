//! Port of `es-core/src/components/NinePatchComponent.{h,cpp}`.
//!
//! Display an image in a way so that edges don't get too distorted no matter
//! the final size. Useful for UI elements like backgrounds, buttons, etc.
//! This is accomplished by splitting an image into 9 pieces:
//! ```text
//!  ___________
//! |_1_|_2_|_3_|
//! |_4_|_5_|_6_|
//! |_7_|_8_|_9_|
//! ```
//! Corners (1, 3, 7, 9) will not be stretched at all.
//! Borders (2, 4, 6, 8) will be stretched along one axis (2 and 8
//! horizontally, 4 and 6 vertically).
//! The center (5) will be stretched.
//!
//! The 54 vertices live inline in the component (ES reallocates them on
//! every rebuild); they are rebuilt only when ES rebuilds them.
//!
//! Batocera's `animateColor` / `animateColorTime` (`batocera` themes):
//! the colors pulse to `animateColor` and back every `2 x time` ms. The
//! vertices are recolored by `update` at most 30 times per second
//! ([`ANIMATE_COLOR_PERIOD_MS`]; Batocera recolors them on every frame),
//! and the main loop is asked for the next step (`power_saver::wake_in`),
//! so a pulsing nine-patch costs its own area redrawn 30 times per second
//! and nothing when not animated.

use std::rc::Rc;

use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{self, Transform, Vec2, Vec3, Vec4};
use crate::core::power_saver;
use crate::core::renderer::{self, Vertex};
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::storyboard::mix_colors;
use crate::core::theme_data::{ThemeData, ThemeElement, theme_flags};

/// `Renderer::convertColor`: the renderer takes ES colors, so the identity.
fn convert_color(color: u32) -> u32 {
    color
}

/// `6 * 9`: a degenerate-joined strip of 6 vertices per slice.
pub const VERTEX_COUNT: usize = 6 * 9;

/// The shortest time between two recolorings of a pulsing nine-patch:
/// every second refresh at 60 Hz (30 Hz), with room for the main loop's
/// jitter (see `storyboard_animator::INFINITE_PERIOD_MS`).
pub const ANIMATE_COLOR_PERIOD_MS: i32 = super::storyboard_animator::INFINITE_PERIOD_MS;

/// Batocera's color pulse (`mAnimateColor`, `mAnimateTiming`, `mTimer`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct AnimateColor {
    color: u32,
    /// `animateColorTime` in ms (0: no pulse).
    timing: f32,
    timer: f32,
    /// Time since the vertices were last recolored.
    pending: i32,
}

impl Default for AnimateColor {
    fn default() -> Self {
        Self {
            color: 0xFFFFFFFF,
            timing: 0.0,
            timer: 0.0,
            pending: 0,
        }
    }
}

impl AnimateColor {
    /// The share of `color` in the pulse now (1 at its start and end).
    fn percent(&self) -> f32 {
        (self.timing - self.timer).abs() / self.timing
    }
}

/// `class NinePatchComponent`.
pub struct NinePatchComponent {
    base: GuiComponentBase,

    /// `mVertices` (`NULL` when the texture is missing).
    vertices: Option<[Vertex; VERTEX_COUNT]>,

    path: String,
    corner_size: Vec2,
    edge_color: u32,
    center_color: u32,
    texture: Option<Rc<TextureResource>>,

    /// Batocera's color pulse (`None` unless a `batocera` theme sets it).
    animate: Option<AnimateColor>,

    /// Batocera's shared state (`None` for RetroPie themes).
    ext: Option<Box<ThemeExt>>,
}

impl NinePatchComponent {
    /// `NinePatchComponent(window, path)` with white edge and center
    /// colors.
    pub fn new(path: &str) -> Self {
        Self::new_ex(path, 0xFFFFFFFF, 0xFFFFFFFF)
    }

    /// `NinePatchComponent(window, path, edgeColor, centerColor)`.
    pub fn new_ex(path: &str, edge_color: u32, center_color: u32) -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            vertices: None,
            path: path.to_owned(),
            corner_size: Vec2::new(16.0, 16.0),
            edge_color,
            center_color,
            texture: None,
            animate: None,
            ext: None,
        };
        if !c.path.is_empty() {
            c.build_vertices();
        }
        c
    }

    /// `updateColors`.
    fn update_colors(&mut self) {
        let (mut edge, mut center) = (self.edge_color, self.center_color);
        if let Some(a) = self.animate.filter(|a| a.timing > 0.0) {
            // Batocera bug fixed: Batocera's `updateColors` mixes the
            // center from the already mixed edge color; its `render` (what
            // shows) mixes each color with `animateColor`
            let percent = a.percent();
            edge = mix_colors(edge, a.color, percent);
            center = mix_colors(center, a.color, percent);
        }
        let edge_color = convert_color(edge);
        let center_color = convert_color(center);

        // ES dereferences a NULL mVertices here when the texture is
        // missing; nothing to color then.
        let Some(vertices) = &mut self.vertices else {
            return;
        };

        for v in vertices.iter_mut() {
            v.col = edge_color;
        }

        // ES bug fixed: ES's `for(int i = 6*4; i < 6; ++i)` never runs, so
        // the center slice kept the edge color (and the gridtile
        // `backgroundCenterColor` of THEMES.md did nothing). The loop over
        // the 6 vertices of the center slice (the 5th) is the intended one.
        for v in &mut vertices[6 * 4..6 * 4 + 6] {
            v.col = center_color;
        }
    }

    /// `buildVertices`.
    fn build_vertices(&mut self) {
        self.vertices = None;
        let batocera = renderer::batocera_rendering();

        // Batocera: a nine-patch without a path (a theme's, sized before
        // its path is applied) has no texture, so nothing is built and
        // nothing logged (`mTexture == nullptr || !isLoaded()`)
        if batocera && self.path.is_empty() {
            self.texture = None;
            return;
        }

        let texture = TextureResource::get(&self.path, false, false, true, true);
        self.texture = Some(texture.clone());

        if texture.get_size() == crate::core::math::Vec2i::new(0, 0) {
            log::warn!("NinePatchComponent missing texture!");
            return;
        }

        let mut vertices = [Vertex::default(); VERTEX_COUNT];

        let tex_size = Vec2::new(texture.get_size().x as f32, texture.get_size().y as f32);
        let size = self.base.size();
        let cs = self.corner_size;
        // Batocera: the patches are drawn inside the padding (a negative
        // padding draws them outside the component: carbon's selection
        // frame around a tile)
        let pad = self.ext.as_ref().map_or(Vec4::default(), |e| e.padding);

        let img_size_x = [cs.x, size.x - cs.x * 2.0 - pad.x - pad.z, cs.x];
        let img_size_y = [cs.y, size.y - cs.y * 2.0 - pad.y - pad.w, cs.y];
        // Batocera bug fixed: Batocera offsets the middle column by the top
        // padding and the top row by the left padding; each axis takes its
        // own (the same for the symmetric paddings themes use)
        let img_pos_x = [
            pad.x,
            pad.x + img_size_x[0],
            pad.x + img_size_x[0] + img_size_x[1],
        ];
        let img_pos_y = [
            pad.y,
            pad.y + img_size_y[0],
            pad.y + img_size_y[0] + img_size_y[1],
        ];

        //the "1 +" in posY and "-" in sizeY is to deal with texture coordinates having a bottom left corner origin vs. verticies having a top left origin
        let tex_size_x = [
            cs.x / tex_size.x,
            (tex_size.x - cs.x * 2.0) / tex_size.x,
            cs.x / tex_size.x,
        ];
        let tex_size_y = [
            -cs.y / tex_size.y,
            -(tex_size.y - cs.y * 2.0) / tex_size.y,
            -cs.y / tex_size.y,
        ];
        let tex_pos_x = [0.0, tex_size_x[0], tex_size_x[0] + tex_size_x[1]];
        let tex_pos_y = [
            1.0,
            1.0 + tex_size_y[0],
            1.0 + tex_size_y[0] + tex_size_y[1],
        ];

        let mut v = 0;
        for slice in 0..9 {
            let slice_x = slice % 3;
            let slice_y = slice / 3;
            let img_pos = Vec2::new(img_pos_x[slice_x], img_pos_y[slice_y]);
            let img_size = Vec2::new(img_size_x[slice_x], img_size_y[slice_y]);
            let tex_pos = Vec2::new(tex_pos_x[slice_x], tex_pos_y[slice_y]);
            let tex_size = Vec2::new(tex_size_x[slice_x], tex_size_y[slice_y]);

            vertices[v + 1] = Vertex::new(
                Vec2::new(img_pos.x, img_pos.y),
                Vec2::new(tex_pos.x, tex_pos.y),
                0,
            );
            vertices[v + 2] = Vertex::new(
                Vec2::new(img_pos.x, img_pos.y + img_size.y),
                Vec2::new(tex_pos.x, tex_pos.y + tex_size.y),
                0,
            );
            vertices[v + 3] = Vertex::new(
                Vec2::new(img_pos.x + img_size.x, img_pos.y),
                Vec2::new(tex_pos.x + tex_size.x, tex_pos.y),
                0,
            );
            vertices[v + 4] = Vertex::new(
                Vec2::new(img_pos.x + img_size.x, img_pos.y + img_size.y),
                Vec2::new(tex_pos.x + tex_size.x, tex_pos.y + tex_size.y),
                0,
            );

            // round vertices (not with Batocera's rendering: Batocera
            // commented the rounding out)
            if !batocera {
                for vert in &mut vertices[v + 1..v + 5] {
                    vert.pos = vert.pos.round();
                }
            }

            // make duplicates of first and last vertex so this can be rendered as a triangle strip
            vertices[v] = vertices[v + 1];
            vertices[v + 5] = vertices[v + 4];

            v += 6;
        }

        self.vertices = Some(vertices);
        self.update_colors();
    }

    /// `fitTo`.
    pub fn fit_to(&mut self, mut size: Vec2, mut position: Vec3, padding: Vec2) {
        size += padding;
        position.x -= padding.x / 2.0;
        position.y -= padding.y / 2.0;

        let cs = self.corner_size;
        self.set_size_v(size + cs * 2.0);
        let origin = self.base.origin;
        self.set_position(
            position.x + math::lerp(-cs.x, cs.x, origin.x),
            position.y + math::lerp(-cs.y, cs.y, origin.y),
            0.0,
        );
    }

    /// `setImagePath`.
    pub fn set_image_path(&mut self, path: &str) {
        self.path = path.to_owned();
        self.build_vertices();
    }

    /// `setEdgeColor`: apply a color shift to the "edge" parts of the
    /// ninepatch.
    pub fn set_edge_color(&mut self, edge_color: u32) {
        self.edge_color = edge_color;
        self.update_colors();
    }

    /// `setCenterColor`: apply a color shift to the "center" part of the
    /// ninepatch.
    pub fn set_center_color(&mut self, center_color: u32) {
        self.center_color = center_color;
        self.update_colors();
    }

    /// The image path (`mPath`).
    pub fn get_image_path(&self) -> &str {
        &self.path
    }

    /// `mEdgeColor`.
    pub fn get_edge_color(&self) -> u32 {
        self.edge_color
    }

    /// `mCenterColor`.
    pub fn get_center_color(&self) -> u32 {
        self.center_color
    }

    /// `getCornerSize`.
    pub fn get_corner_size(&self) -> Vec2 {
        self.corner_size
    }

    /// `setCornerSize(int, int)`.
    pub fn set_corner_size(&mut self, size_x: i32, size_y: i32) {
        self.corner_size = Vec2::new(size_x as f32, size_y as f32);
        self.build_vertices();
    }

    /// `setCornerSize(const Vector2f&)`: truncated to integers like ES.
    pub fn set_corner_size_v(&mut self, size: Vec2) {
        self.set_corner_size(size.x as i32, size.y as i32);
    }

    /// The vertices as last built (`None` when the texture is missing).
    pub fn vertices(&self) -> Option<&[Vertex; VERTEX_COUNT]> {
        self.vertices.as_ref()
    }

    /// `setAnimateColor`: the color the nine-patch pulses to.
    pub fn set_animate_color(&mut self, color: u32) {
        self.animate.get_or_insert_with(Default::default).color = color;
        self.update_colors();
    }

    /// `setAnimateTiming`: half the period of the pulse, in ms (0 stops
    /// it).
    pub fn set_animate_timing(&mut self, timing: f32) {
        let a = self.animate.get_or_insert_with(Default::default);
        a.timing = timing;
        a.timer = 0.0;
        a.pending = 0;
        self.update_colors();
    }

    /// `update`'s pulse: advances the timer and recolors the vertices at
    /// most every [`ANIMATE_COLOR_PERIOD_MS`].
    fn update_pulse(&mut self, delta_time: i32) {
        let Some(a) = &mut self.animate else {
            return;
        };
        if a.timing <= 0.0 {
            return;
        }
        a.timer += delta_time as f32;
        if a.timer >= 2.0 * a.timing {
            a.timer = 0.0;
        }
        a.pending += delta_time;
        if a.pending >= ANIMATE_COLOR_PERIOD_MS {
            a.pending = 0;
            self.update_colors();
        }
        let left = ANIMATE_COLOR_PERIOD_MS - self.animate.map_or(0, |a| a.pending);
        power_saver::wake_in(left);
    }
}

impl GuiComponent for NinePatchComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let pre = match &self.ext {
            None => *parent_trans,
            Some(ext) => ext.pre_transform(parent_trans, self.base.size(), self.base.scale),
        };
        let trans = pre * self.get_transform();
        let clipped = self.ext.as_ref().is_some_and(|e| e.begin_clip());

        if let (Some(texture), Some(vertices)) = (&self.texture, &self.vertices) {
            renderer::set_matrix(&trans);

            texture.bind();
            // Batocera loads nine-patch textures `linear`
            renderer::set_texture_linear(true);
            renderer::draw_triangle_strips(vertices);
        }

        self.base.render_children(&trans);
        if let Some(ext) = &self.ext {
            theme_ext::render_children(ext, &trans, self.base.size());
            if clipped {
                renderer::pop_clip_rect();
            }
        }
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.animate.is_some() {
            self.update_pulse(delta_time);
        }
        if self.ext.is_some() {
            theme_ext::update_storyboard(self, delta_time);
            if let Some(ext) = &self.ext {
                theme_ext::update_children(ext, delta_time);
            }
        }
    }

    fn on_show(&mut self) {
        self.base.show_children();
        if self.ext.is_some() {
            theme_ext::on_show(self);
        }
    }

    fn on_hide(&mut self) {
        self.base.hide_children();
        if self.ext.is_some() {
            theme_ext::on_hide(self);
        }
    }

    fn on_size_changed(&mut self) {
        self.build_vertices();
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);

        use theme_flags::*;

        let Some(elem) = theme.get_element(view, element, "ninepatch") else {
            return;
        };

        if properties & PATH != 0 && elem.has("path") {
            self.set_image_path(elem.get_string("path"));
        }

        if theme.is_batocera() {
            let scale = self.base.parent_size_or_screen();
            self.apply_batocera_element(elem, properties, scale);
            theme_ext::apply_shared(self, theme, elem, properties);
        }
    }
}

impl NinePatchComponent {
    /// Batocera's nine-patch properties (`batocera` dialect): `color`
    /// (edges and center), `centerColor`, `edgeColor`, `cornerSize`,
    /// `animateColor`, `animateColorTime`.
    fn apply_batocera_element(&mut self, elem: &ThemeElement, properties: u32, _scale: Vec2) {
        use theme_flags::*;
        if properties & COLOR != 0 {
            if elem.has("color") {
                self.edge_color = elem.get_uint("color");
                self.center_color = self.edge_color;
            }
            if elem.has("centerColor") {
                self.center_color = elem.get_uint("centerColor");
            }
            if elem.has("edgeColor") {
                self.edge_color = elem.get_uint("edgeColor");
            }
            self.update_colors();
        }
        if elem.has("cornerSize") {
            self.set_corner_size_v(elem.get_vec2("cornerSize"));
        }
        if elem.has("animateColor") {
            self.set_animate_color(elem.get_uint("animateColor"));
        }
        if elem.has("animateColorTime") {
            self.set_animate_timing(elem.get_float("animateColorTime"));
        }
    }
}

impl Themed for NinePatchComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }
    fn theme_type(&self) -> &'static str {
        "ninepatch"
    }

    /// `NinePatchComponent::onPaddingChanged`: the patches move with the
    /// padding (carbon's selection frame grows with its storyboard).
    fn on_padding_changed(&mut self) {
        self.build_vertices();
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        match name {
            "path" => Some(PropValue::Str(self.path.clone())),
            "color" | "edgeColor" => Some(PropValue::Color(self.edge_color)),
            "centerColor" => Some(PropValue::Color(self.center_color)),
            "cornerSize" => Some(PropValue::Pair(self.corner_size)),
            "animateColor" => Some(PropValue::Color(
                self.animate.map_or(0xFFFFFFFF, |a| a.color),
            )),
            _ => theme_ext::get_shared_property(self, name),
        }
    }

    fn set_property(&mut self, name: &str, value: &PropValue) {
        match (name, value) {
            ("path", PropValue::Str(s)) => self.set_image_path(s),
            ("color", PropValue::Color(c)) => {
                self.edge_color = *c;
                self.center_color = *c;
                self.update_colors();
            }
            ("edgeColor", PropValue::Color(c)) => self.set_edge_color(*c),
            ("centerColor", PropValue::Color(c)) => self.set_center_color(*c),
            ("cornerSize", PropValue::Pair(v)) => self.set_corner_size_v(*v),
            ("animateColor", PropValue::Color(c)) => self.set_animate_color(*c),
            _ => theme_ext::set_shared_property(self, name, value),
        }
    }

    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        if properties & theme_flags::PATH != 0 && elem.has("path") {
            self.set_image_path(elem.get_string("path"));
        }
        if theme.is_batocera() {
            self.apply_batocera_element(elem, properties, scale);
        }
    }
}

fn make_extra() -> ComponentRef {
    gui_component::make(NinePatchComponent::new(""))
}

/// Registers `ninepatch` (Batocera creates nine-patch extras).
pub fn register_theme_extra() {
    theme_ext::register_kind::<NinePatchComponent>("ninepatch", make_extra);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_color_applies_to_the_center_slice() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let mut n = NinePatchComponent::new_ex(":/frame.png", 0x112233FF, 0x445566FF);
        n.set_size(100.0, 100.0);
        let cols = |n: &NinePatchComponent| n.vertices().unwrap().map(|v| v.col);
        let edge = convert_color(0x112233FF);
        let center = convert_color(0x445566FF);
        // ES bug fixed: the 5th slice (vertices 24..30) is the center
        for (i, col) in cols(&n).into_iter().enumerate() {
            let expected = if (24..30).contains(&i) { center } else { edge };
            assert_eq!(col, expected, "vertex {i}");
        }
        n.set_center_color(0x778899FF);
        assert_eq!(cols(&n)[24], convert_color(0x778899FF));
        assert_eq!(cols(&n)[23], edge);
        n.set_edge_color(0xAABBCCFF);
        assert_eq!(cols(&n)[0], convert_color(0xAABBCCFF));
        assert_eq!(cols(&n)[29], convert_color(0x778899FF));
    }

    #[test]
    fn animate_color_pulses_at_most_30_times_per_second() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        let theme = crate::core::components::test_util::theme_batocera(
            r#"<view name="detailed">
                 <ninepatch name="n" extra="true"><path>:/frame.png</path>
                   <color>000000FF</color><centerColor>00000000</centerColor>
                   <animateColor>FF0000FF</animateColor><animateColorTime>750</animateColorTime>
                 </ninepatch>
               </view>"#,
        );
        let mut n = NinePatchComponent::new("");
        n.apply_theme(&theme, "detailed", "n", theme_flags::ALL);
        n.set_size(100.0, 100.0);
        let col = |n: &NinePatchComponent| n.vertices().unwrap()[0].col;
        let center = |n: &NinePatchComponent| n.vertices().unwrap()[24].col;
        // the pulse starts at `animateColor`
        assert_eq!(col(&n), 0xFF0000FF);
        assert_eq!(center(&n), 0xFF0000FF);
        // under 30 ms: not recolored yet
        n.update(20);
        assert_eq!(col(&n), 0xFF0000FF);
        // halfway to the base colors (375 ms)
        n.update(355);
        assert_eq!(col(&n), mix_colors(0x000000FF, 0xFF0000FF, 0.5));
        assert_eq!(center(&n), mix_colors(0x00000000, 0xFF0000FF, 0.5));
        // the base colors at 750 ms, back to `animateColor` at 1500
        n.update(375);
        assert_eq!(col(&n), 0x000000FF);
        n.update(750);
        assert_eq!(col(&n), 0xFF0000FF);
        assert_eq!(
            n.get_property("animateColor"),
            Some(PropValue::Color(0xFF0000FF))
        );
        // a time of 0 stops it
        n.set_animate_timing(0.0);
        assert_eq!(col(&n), 0x000000FF);

        // a RetroPie nine-patch has no pulse
        let plain = NinePatchComponent::new(":/frame.png");
        assert!(plain.animate.is_none());
    }

    /// Carbon's selection frame: a theme's nine-patch is drawn inside its
    /// padding (outside the component when negative) and follows a
    /// padding set later (its `activate` storyboard); without a path yet
    /// it builds nothing and logs nothing.
    #[test]
    fn batocera_padding_moves_the_patches() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        renderer::set_batocera_rendering(true);
        let theme = crate::core::components::test_util::theme_batocera(
            r#"<view name="detailed">
                 <ninepatch name="n" extra="true"><path>:/frame.png</path>
                   <cornerSize>20 20</cornerSize><padding>-2 -2</padding>
                 </ninepatch>
               </view>"#,
        );
        let mut n = NinePatchComponent::new("");
        n.set_size(100.0, 100.0);
        assert!(n.vertices().is_none());
        assert!(n.texture.is_none());
        n.apply_theme(&theme, "detailed", "n", theme_flags::ALL);
        n.set_size(100.0, 100.0);
        let corners = |n: &NinePatchComponent| {
            let v = n.vertices().unwrap();
            (v[1].pos, v[6 * 8 + 4].pos)
        };
        assert_eq!(
            corners(&n),
            (Vec2::new(-2.0, -2.0), Vec2::new(102.0, 102.0))
        );
        n.set_property(
            "padding",
            &PropValue::Rect(Vec4::new(-15.0, -15.0, -15.0, -15.0)),
        );
        assert_eq!(
            corners(&n),
            (Vec2::new(-15.0, -15.0), Vec2::new(115.0, 115.0))
        );
        renderer::set_batocera_rendering(false);
    }
}
