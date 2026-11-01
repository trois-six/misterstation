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

use std::rc::Rc;

use crate::core::gui_component::{GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::math::{self, Transform, Vec2, Vec3};
use crate::core::renderer::{self, Vertex};
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{ThemeData, theme_flags};

/// `Renderer::convertColor`: the renderer takes ES colors, so the identity.
fn convert_color(color: u32) -> u32 {
    color
}

/// `6 * 9`: a degenerate-joined strip of 6 vertices per slice.
pub const VERTEX_COUNT: usize = 6 * 9;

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
        };
        if !c.path.is_empty() {
            c.build_vertices();
        }
        c
    }

    /// `updateColors`.
    fn update_colors(&mut self) {
        let edge_color = convert_color(self.edge_color);
        let center_color = convert_color(self.center_color);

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

        let img_size_x = [cs.x, size.x - cs.x * 2.0, cs.x];
        let img_size_y = [cs.y, size.y - cs.y * 2.0, cs.y];
        let img_pos_x = [0.0, img_size_x[0], img_size_x[0] + img_size_x[1]];
        let img_pos_y = [0.0, img_size_y[0], img_size_y[0] + img_size_y[1]];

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

            // round vertices
            for vert in &mut vertices[v + 1..v + 5] {
                vert.pos = vert.pos.round();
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

        let trans = *parent_trans * self.get_transform();

        if let (Some(texture), Some(vertices)) = (&self.texture, &self.vertices) {
            renderer::set_matrix(&trans);

            texture.bind();
            renderer::draw_triangle_strips(vertices);
        }

        self.base.render_children(&trans);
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
    }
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
}
