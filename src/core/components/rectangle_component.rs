//! The `rectangle` element of the `batocera` theme dialect (Batocera's
//! `RectangleComponent`): a filled rectangle with an optional border and
//! round corners.
//!
//! Not an ES file; re-implemented from Batocera's behavior. Batocera draws
//! the round corners with a distance-field shader (`border.glsl`) on every
//! draw; here the shape is a strip of horizontal spans (one per corner
//! row, with antialiased end pixels) built once when the size or style
//! changes, so a draw costs a few quads and no texture.
//!
//! Batocera quirk kept: `opacity` does not modulate the fill.

use std::rc::Rc;

use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::math::{Transform, Vec2};
use crate::core::renderer::{self, Vertex};
use crate::core::theme_data::{ThemeData, ThemeElement};

/// `RectangleComponent`.
pub struct RectangleComponent {
    base: GuiComponentBase,
    ext: Option<Box<ThemeExt>>,
    color: u32,
    border_color: u32,
    border_size: f32,
    round_corners: f32,
    /// Cached strips (fill, border), rebuilt on size or style changes.
    strips: Option<(Vec<Vertex>, Vec<Vertex>)>,
}

impl Default for RectangleComponent {
    fn default() -> Self {
        Self::new()
    }
}

/// Appends a span quad to a strip with degenerate joins (6 vertices).
fn push_span(strip: &mut Vec<Vertex>, x0: f32, x1: f32, y0: f32, y1: f32, color: u32) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let tl = Vertex::new(Vec2::new(x0, y0), Vec2::ZERO, color);
    let bl = Vertex::new(Vec2::new(x0, y1), Vec2::ZERO, color);
    let tr = Vertex::new(Vec2::new(x1, y0), Vec2::ZERO, color);
    let br = Vertex::new(Vec2::new(x1, y1), Vec2::ZERO, color);
    strip.extend_from_slice(&[tl, tl, bl, tr, br, br]);
}

fn with_alpha(color: u32, coverage: f32) -> u32 {
    let a = ((color & 0xFF) as f32 * coverage.clamp(0.0, 1.0)) as u32;
    (color & 0xFFFFFF00) | a
}

/// The horizontal extent `[inset, w - inset]` of a rounded rectangle of
/// radius `r` at row `y` (pixel row center `y + 0.5`), with the coverage
/// of the edge pixel.
fn inset_at(y: f32, h: f32, r: f32) -> (f32, f32) {
    let cy = y + 0.5;
    let d = if cy < r {
        r - cy
    } else if cy > h - r {
        cy - (h - r)
    } else {
        return (0.0, 1.0);
    };
    let dx = (r * r - d * d).max(0.0).sqrt();
    let inset = r - dx;
    let full = inset.ceil();
    (full, full - inset)
}

/// A rounded rectangle `w` x `h` at `(x, y)` as spans: the middle as one
/// quad, each corner row as a quad plus antialiased end pixels.
pub fn rounded_rect_strip(x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) -> Vec<Vertex> {
    let mut strip = Vec::new();
    push_rounded_rect(&mut strip, [x, y, w, h], r, color);
    strip
}

/// [`rounded_rect_strip`] added to `strip`.
pub fn push_rounded_rect(strip: &mut Vec<Vertex>, [x, y, w, h]: [f32; 4], radius: f32, color: u32) {
    let radius = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    if radius < 0.5 {
        push_span(strip, x, x + w, y, y + h, color);
        return;
    }
    let rows = radius.ceil();
    push_span(strip, x, x + w, y + rows, y + h - rows, color);
    let mut row = 0.0;
    while row < rows {
        for (ry, top) in [(row, true), (h - row - 1.0, false)] {
            let local = if top { row } else { h - row - 1.0 };
            let (inset, edge) = inset_at(local, h, radius);
            let y0 = y + ry;
            push_span(strip, x + inset, x + w - inset, y0, y0 + 1.0, color);
            if edge > 0.0 && inset >= 1.0 {
                let faded = with_alpha(color, edge);
                push_span(strip, x + inset - 1.0, x + inset, y0, y0 + 1.0, faded);
                push_span(
                    strip,
                    x + w - inset,
                    x + w - inset + 1.0,
                    y0,
                    y0 + 1.0,
                    faded,
                );
            }
        }
        row += 1.0;
    }
}

impl RectangleComponent {
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            ext: None,
            color: 0,
            border_color: 0,
            border_size: 1.0,
            round_corners: 0.0,
            strips: None,
        }
    }

    pub fn set_color(&mut self, color: u32) {
        self.color = color;
        self.strips = None;
    }

    pub fn set_border(&mut self, color: u32, size: f32) {
        self.border_color = color;
        self.border_size = size;
        self.strips = None;
    }

    pub fn set_round_corners(&mut self, r: f32) {
        self.round_corners = r;
        self.strips = None;
    }

    /// The radius in pixels (< 1: a fraction of the height).
    fn radius(&self, size: Vec2) -> f32 {
        if self.round_corners > 0.0 && self.round_corners < 1.0 {
            size.y * self.round_corners
        } else {
            self.round_corners
        }
    }

    fn build(&self) -> (Vec<Vertex>, Vec<Vertex>) {
        let size = self.base.size();
        let r = self.radius(size);
        let fill = if self.color & 0xFF != 0 {
            rounded_rect_strip(0.0, 0.0, size.x, size.y, r, self.color)
        } else {
            Vec::new()
        };
        let mut border = Vec::new();
        let b = self.border_size;
        if b > 0.0 && self.border_color & 0xFF != 0 {
            if r < 0.5 {
                let c = self.border_color;
                push_span(&mut border, 0.0, size.x, 0.0, b, c);
                push_span(&mut border, 0.0, size.x, size.y - b, size.y, c);
                push_span(&mut border, 0.0, b, b, size.y - b, c);
                push_span(&mut border, size.x - b, size.x, b, size.y - b, c);
            } else {
                // the ring between the outer and the inner rounded shapes,
                // row by row
                let inner_r = (r - b).max(0.0);
                for row in 0..size.y.ceil() as i32 {
                    let y = row as f32;
                    let (outer, edge) = inset_at(y, size.y, r);
                    let c = self.border_color;
                    let inner_y = y - b;
                    if inner_y < 0.0 || inner_y >= size.y - 2.0 * b {
                        push_span(&mut border, outer, size.x - outer, y, y + 1.0, c);
                    } else {
                        let (inner, _) = inset_at(inner_y, size.y - 2.0 * b, inner_r);
                        push_span(&mut border, outer, b + inner, y, y + 1.0, c);
                        push_span(
                            &mut border,
                            size.x - b - inner,
                            size.x - outer,
                            y,
                            y + 1.0,
                            c,
                        );
                    }
                    if edge > 0.0 && outer >= 1.0 {
                        let ce = with_alpha(c, edge);
                        push_span(&mut border, outer - 1.0, outer, y, y + 1.0, ce);
                        push_span(
                            &mut border,
                            size.x - outer,
                            size.x - outer + 1.0,
                            y,
                            y + 1.0,
                            ce,
                        );
                    }
                }
            }
        }
        (fill, border)
    }
}

impl GuiComponent for RectangleComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.strips = None;
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        theme_ext::update_storyboard(self, delta_time);
        if let Some(ext) = &self.ext {
            theme_ext::update_children(ext, delta_time);
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let size = self.base.size();
        let pre = self.ext.as_ref().map_or(*parent_trans, |e| {
            e.pre_transform(parent_trans, size, self.base.scale)
        });
        let trans = pre * self.get_transform();
        if self.strips.is_none() {
            self.strips = Some(self.build());
        }
        let (fill, border) = self.strips.as_ref().expect("built");
        renderer::set_matrix(&trans);
        if !fill.is_empty() {
            renderer::bind_texture(None);
            renderer::draw_triangle_strips(fill);
        }
        if let Some(ext) = &self.ext {
            theme_ext::render_children(ext, &trans, size);
        }
        if !border.is_empty() {
            renderer::set_matrix(&trans);
            renderer::bind_texture(None);
            renderer::draw_triangle_strips(border);
        }
    }

    fn on_show(&mut self) {
        theme_ext::on_show(self);
    }

    fn on_hide(&mut self) {
        theme_ext::on_hide(self);
    }

    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        let Some(elem) = theme.get_element(view, element, "rectangle") else {
            return;
        };
        let scale = self.base.parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        apply_theme_base(self, theme, view, element, properties);
        theme_ext::apply_shared(self, theme, elem, properties);
    }
}

impl Themed for RectangleComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }
    fn theme_type(&self) -> &'static str {
        "rectangle"
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        match name {
            "color" => Some(PropValue::Color(self.color)),
            "borderColor" => Some(PropValue::Color(self.border_color)),
            "borderSize" => Some(PropValue::Float(self.border_size)),
            "roundCorners" => Some(PropValue::Float(self.round_corners)),
            _ => theme_ext::get_shared_property(self, name),
        }
    }

    fn set_property(&mut self, name: &str, value: &PropValue) {
        match (name, value) {
            ("color", PropValue::Color(c)) => self.set_color(*c),
            ("borderColor", PropValue::Color(c)) => self.set_border(*c, self.border_size),
            ("borderSize", PropValue::Float(f)) => self.set_border(self.border_color, *f),
            ("roundCorners", PropValue::Float(f)) => self.set_round_corners(*f),
            _ => theme_ext::set_shared_property(self, name, value),
        }
    }

    fn apply_element(&mut self, _: &Rc<ThemeData>, elem: &ThemeElement, _: u32, _: Vec2) {
        if elem.has("color") {
            self.color = elem.get_uint("color");
        }
        if elem.has("borderColor") {
            self.border_color = elem.get_uint("borderColor");
        }
        if elem.has("borderSize") {
            self.border_size = elem.get_float("borderSize");
        }
        if elem.has("roundCorners") {
            self.round_corners = elem.get_float("roundCorners");
        }
        self.strips = None;
    }
}

fn make() -> ComponentRef {
    gui_component::make(RectangleComponent::new())
}

/// Registers `rectangle`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<RectangleComponent>("rectangle", make);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixels a strip covers, as a coverage map.
    fn coverage(strip: &[Vertex], w: usize, h: usize) -> Vec<u32> {
        let mut map = vec![0u32; w * h];
        for q in strip.as_chunks::<6>().0 {
            let (x0, y0) = (q[1].pos.x as usize, q[1].pos.y as usize);
            let (x1, y1) = (q[4].pos.x as usize, q[4].pos.y as usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    map[y * w + x] += q[1].col & 0xFF;
                }
            }
        }
        map
    }

    #[test]
    fn square_rect_is_one_quad() {
        let s = rounded_rect_strip(0.0, 0.0, 10.0, 4.0, 0.0, 0xFF0000FF);
        assert_eq!(s.len(), 6);
    }

    #[test]
    fn round_corners_cover_each_pixel_once() {
        let (w, h) = (20, 12);
        let s = rounded_rect_strip(0.0, 0.0, w as f32, h as f32, 5.0, 0xFFFFFFFF);
        let map = coverage(&s, w, h);
        assert!(map.iter().all(|c| *c <= 255), "no overlap");
        assert_eq!(map[0], 0, "corner cut");
        assert_eq!(map[w - 1], 0);
        assert_eq!(map[(h - 1) * w], 0);
        assert_eq!(map[6 * w], 255, "middle row full");
        assert_eq!(map[10], 255, "top edge middle");
        // an antialiased edge pixel exists
        assert!(map.iter().any(|c| *c > 0 && *c < 255));
    }

    #[test]
    fn border_ring_leaves_the_inside_empty() {
        let mut r = RectangleComponent::new();
        r.set_size(20.0, 12.0);
        r.set_border(0xFFFFFFFF, 2.0);
        let (fill, border) = r.build();
        assert!(fill.is_empty(), "no fill color");
        let map = coverage(&border, 20, 12);
        assert_eq!(map[5 * 20 + 10], 0);
        assert_eq!(map[10], 255);
        assert_eq!(map[5 * 20], 255);
        r.set_round_corners(4.0);
        let (_, border) = r.build();
        let map = coverage(&border, 20, 12);
        assert!(map.iter().all(|c| *c <= 255));
        assert_eq!(map[5 * 20 + 10], 0);
        assert_eq!(map[0], 0);
    }
}
