//! The video `<shader>`s of the `batocera` theme dialect that are drawn
//! as geometry (re-implemented from what Batocera's GLSL files draw, see
//! `docs/porting/batocera-theme-rendering.md`, "Video pictures").
//!
//! Batocera runs `shadow.glsl`, `scanlines.glsl` and `border.glsl` on
//! every pixel of the video quad at every frame. On an opaque picture
//! each one draws simple shapes, so here they are a few rectangles drawn
//! with the picture, on every renderer, with nothing done per picture on
//! the decoder thread:
//!
//! * `shadow`: the picture shrunk to the top-left of its quad by the
//!   offset, and a black shadow at half alpha, offset down and right,
//!   seen as an L of two rectangles;
//! * `scanlines`: every other screen row (GL's row parity, rows counted
//!   from the bottom) darkened by a black rectangle at half alpha; a
//!   rotated picture gets one textured quad sampling a 1x2 texture (black
//!   at half alpha, transparent) with its rows mapped on the screen's;
//! * `border`: the picture inset, an outer shadow, a border and an inner
//!   shadow drawn as bands of rectangles (square corners).
//!
//! A RetroPie theme never has one: [`PictureShader::None`] costs one match
//! per drawn picture.

use std::cell::OnceCell;

use crate::core::math::Vec2;
use crate::core::renderer::effects::{bundled_shader_name, uniform_color, uniform_float};
use crate::core::renderer::{self, Blend, TextureRef, TextureType, Vertex};

/// `border.glsl`'s uniforms, sizes in pixels of the quad (Batocera's
/// `getComputedValue`: below 1 a fraction of the quad's height).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderShader {
    /// `borderSize`.
    pub size: f32,
    /// `borderColor` (`0xRRGGBBAA`; 0: transparent, the uniform's default).
    pub color: u32,
    /// `innerShadowSize`.
    pub inner_size: f32,
    /// `innerShadowColor`.
    pub inner_color: u32,
    /// `outerShadowSize`.
    pub outer_size: f32,
    /// `outerShadowColor`.
    pub outer_color: u32,
}

/// The video `<shader>`s drawn as geometry around or over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PictureShader {
    /// None (every RetroPie theme), or a shader applied to the pictures
    /// themselves (`grayscale`, `negative`, `pixelate`) or not rendered.
    #[default]
    None,
    /// `shadow.glsl`: `shadowOffset` (default 6, in the quad's units).
    Shadow { offset: f32 },
    /// `scanlines.glsl` (its `saturation` goes to the picture effects).
    Scanlines,
    /// `border.glsl`.
    Border(BorderShader),
}

impl PictureShader {
    /// The geometry of a `<shader>` file with its parameters, and the
    /// `saturation` it gives the picture (`scanlines` and `border` have
    /// that uniform: the theme's value, else the element's).
    pub fn from_shader(path: &str, params: &[(String, String)]) -> (Self, Option<f32>) {
        let saturation = uniform_float(params, "saturation");
        match bundled_shader_name(path) {
            Some("shadow") => {
                // `if (offset == 0.0) offset = 6.0;`
                let offset = uniform_float(params, "shadowOffset")
                    .filter(|o| *o != 0.0)
                    .unwrap_or(6.0);
                (Self::Shadow { offset }, None)
            }
            Some("scanlines") => (Self::Scanlines, saturation),
            Some("border") => {
                let f = |name| uniform_float(params, name).unwrap_or(0.0);
                let c = |name| uniform_color(params, name).unwrap_or(0);
                (
                    Self::Border(BorderShader {
                        size: f("borderSize"),
                        color: c("borderColor"),
                        inner_size: f("innerShadowSize"),
                        inner_color: c("innerShadowColor"),
                        outer_size: f("outerShadowSize"),
                        outer_color: c("outerShadowColor"),
                    }),
                    saturation,
                )
            }
            _ => (Self::None, None),
        }
    }

    /// Whether the picture is drawn in a part of its quad (`shadow`,
    /// `border`): the decoder then converts it to that part's size.
    pub fn insets_picture(&self) -> bool {
        matches!(self, Self::Shadow { .. } | Self::Border(_))
    }
}

/// `getComputedValue(value, 0)`: 0 stays 0, below 1 a fraction of the
/// quad's height, else pixels.
fn computed(value: f32, height: f32) -> f32 {
    if value == 0.0 {
        0.0
    } else if value < 1.0 {
        height.abs() * value
    } else {
        value
    }
}

impl BorderShader {
    /// The bands' widths from the quad's edge inward: the outer shadow,
    /// the border, the inner shadow.
    fn bands(&self, size: Vec2) -> (f32, f32, f32) {
        (
            computed(self.outer_size, size.y),
            computed(self.size, size.y),
            computed(self.inner_size, size.y),
        )
    }
}

/// Where the picture is drawn in a quad of `size` (`(top-left,
/// bottom-right)` in the quad's units) and the texture coordinates
/// (within `[0, 1]`, before any `minSize` crop) of those two corners.
///
/// * `shadow` (`v_padtex = (x / (1 - o / w), y * (1 + o / h))`, the
///   video's rows going down): the picture fills `w - o` by
///   `h * h / (h + o)` from the top-left corner;
/// * `border`: the part inside the bands (the picture under the bands
///   is hidden by them), sampled through Batocera's `v_padtex`
///   (`x / (1 - 2 d) - d`, `y * (1 + 2 d) - d`, `d` = half the border
///   plus the outer shadow over the quad's side).
pub fn picture_rect(shader: &PictureShader, size: Vec2) -> ((Vec2, Vec2), (Vec2, Vec2)) {
    let whole = ((Vec2::ZERO, size), (Vec2::ZERO, Vec2::new(1.0, 1.0)));
    match *shader {
        PictureShader::Shadow { offset } => {
            let Some((w, h)) = shadow_picture_size(size, offset) else {
                return whole;
            };
            ((Vec2::ZERO, Vec2::new(w, h)), whole.1)
        }
        PictureShader::Border(b) => {
            if size.x <= 0.0 || size.y <= 0.0 {
                return whole;
            }
            let (outer, border, _) = b.bands(size);
            let edge = outer + border;
            if edge <= 0.0 {
                return whole;
            }
            let (x0, y0) = (edge.min(size.x / 2.0), edge.min(size.y / 2.0));
            let (x1, y1) = (size.x - x0, size.y - y0);
            let d = Vec2::new(
                (border / 2.0 + outer) / size.x,
                (border / 2.0 + outer) / size.y,
            );
            let u = |x: f32| (x / size.x) / (1.0 - 2.0 * d.x) - d.x;
            let v = |y: f32| (y / size.y) * (1.0 + 2.0 * d.y) - d.y;
            (
                (Vec2::new(x0, y0), Vec2::new(x1, y1)),
                (Vec2::new(u(x0), v(y0)), Vec2::new(u(x1), v(y1))),
            )
        }
        PictureShader::None | PictureShader::Scanlines => whole,
    }
}

/// The picture's size under `shadow.glsl` in a quad of `size`, `None`
/// when the offset leaves no picture (the quad is then drawn as is).
fn shadow_picture_size(size: Vec2, offset: f32) -> Option<(f32, f32)> {
    let (w, h) = (size.x, size.y);
    if w <= 0.0 || h <= 0.0 || offset >= w || offset <= -h || offset == 0.0 {
        return None;
    }
    Some((w - offset, h * h / (h + offset)))
}

/// The two rectangles (`(x, y, w, h)` in the quad's units) of the shadow
/// seen beside the picture of a quad of `size`: the shadow is the
/// picture's opaque area moved by the offset (`v_padtex + decal`), so it
/// covers `[o - o²/w, w - o²/w] x [o h / (h + o), h]`; what the picture
/// doesn't cover is a strip on its right and one under it.
pub fn shadow_strips(size: Vec2, offset: f32) -> Option<[(f32, f32, f32, f32); 2]> {
    let (pw, ph) = shadow_picture_size(size, offset)?;
    if offset < 0.0 {
        // a negative offset puts the shadow up and left, under the
        // picture's opaque area: nothing shows
        return None;
    }
    let (w, h) = (size.x, size.y);
    let x0 = offset - offset * offset / w;
    let x1 = w - offset * offset / w;
    let y0 = offset * h / (h + offset);
    Some([
        // right of the picture, down to the bottom
        (pw, y0, x1 - pw, h - y0),
        // under the picture, up to the right strip
        (x0, ph, pw - x0, h - ph),
    ])
}

/// Draws the shadow of `shadow.glsl` beside a picture of a quad of `size`
/// (the current matrix places the quad): black at half the picture's
/// alpha (`blurColor.a * 0.5`, times the vertex color's alpha). The
/// shader's 3-direction blur softens the edges over about two texels of
/// the video; it is not drawn.
pub fn draw_shadow(size: Vec2, offset: f32, alpha: u32) {
    let Some(strips) = shadow_strips(size, offset) else {
        return;
    };
    let color = (alpha * 128 + 127) / 255;
    if color == 0 {
        return;
    }
    for (x, y, w, h) in strips {
        if w > 0.0 && h > 0.0 {
            renderer::draw_rect(x, y, w, h, color, color);
        }
    }
}

/// Draws `border.glsl`'s bands over the edges of a quad of `size`: the
/// outer shadow (its color fading out toward the edge), the border, the
/// inner shadow (fading out inward, over the picture), each band one
/// rectangle per side. `alpha` is the vertex color's (`v_col.a`).
///
/// Batocera's bands follow the distance to the nearest edge (mitered at
/// the corners, rounded with `cornerRadius`); here the top and bottom
/// rectangles take the corners, square.
pub fn draw_border(b: &BorderShader, size: Vec2, alpha: u32) {
    let (outer, border, inner) = b.bands(size);
    let scale = |c: u32| {
        let a = (c & 0xFF) * alpha / 255;
        (c & 0xFFFF_FF00) | a
    };
    let transparent = |c: u32| c & 0xFFFF_FF00;
    // the outer shadow: `a * (1 - (outer + d) / outer)`, from 0 at the
    // edge to the color's alpha at its inner side
    if outer > 0.0 && b.outer_color & 0xFF != 0 {
        let c = scale(b.outer_color);
        band(size, 0.0, outer, transparent(c), c);
    }
    if border > 0.0 && b.color & 0xFF != 0 {
        let c = scale(b.color);
        band(size, outer, border, c, c);
    }
    // the inner shadow: `mix(picture, color, a * (1 - val))`, the color at
    // the border fading to nothing inward: blended over the picture
    if inner > 0.0 && b.inner_color & 0xFF != 0 {
        let c = scale(b.inner_color);
        band(size, outer + border, inner, c, transparent(c));
    }
}

/// One band of width `width` at `from` from the edges of a quad of
/// `size`, going from `outside` (at its outer side) to `inside` colors.
fn band(size: Vec2, from: f32, width: f32, outside: u32, inside: u32) {
    let (w, h) = (size.x, size.y);
    let (x0, y0) = (from, from);
    let (x1, y1) = (w - from, h - from);
    if x1 - x0 <= 0.0 || y1 - y0 <= 0.0 {
        return;
    }
    let t = width.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    let blend = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
    // ES quirk of `drawRect`: `true` is a top-to-bottom gradient
    let rect = |x: f32, y: f32, rw: f32, rh: f32, a: u32, b: u32, vertical: bool| {
        renderer::draw_rect_ex(x, y, rw, rh, a, b, vertical, blend.0, blend.1);
    };
    // top and bottom, the corners included
    rect(x0, y0, x1 - x0, t, outside, inside, true);
    rect(x0, y1 - t, x1 - x0, t, inside, outside, true);
    // left and right, between them
    let (sy, sh) = (y0 + t, y1 - y0 - 2.0 * t);
    if sh > 0.0 {
        rect(x0, sy, t, sh, outside, inside, false);
        rect(x1 - t, sy, t, sh, inside, outside, false);
    }
}

thread_local! {
    /// The 1x2 texture of [`draw_scanlines`], made on first use.
    static SCANLINES: OnceCell<TextureRef> = const { OnceCell::new() };
}

/// The texture of [`draw_scanlines`]: row 0 black at half alpha, row 1
/// transparent, nearest-sampled and repeated.
fn scanline_texture() -> TextureRef {
    SCANLINES.with(|t| {
        t.get_or_init(|| {
            renderer::create_texture(
                TextureType::Rgba,
                false,
                true,
                1,
                2,
                Some(&[0, 0, 0, 128, 0, 0, 0, 0]),
            )
        })
        .clone()
    })
}

/// The texture row (texel coordinate, 1 per screen row) of screen `y` for
/// [`draw_scanlines`]: texel 0 (the dark one) on the rows GL's
/// `mod(gl_FragCoord.y, 2.0) < 1.0` darkens, the even rows counted from
/// the bottom of a screen `screen_height` rows tall.
pub fn scanline_texel(y: f32, screen_height: i32) -> f32 {
    y + ((screen_height - 1) & 1) as f32
}

/// Draws `scanlines.glsl`'s dark rows over a picture drawn with
/// `vertices` (the current matrix places them): every other row at half
/// brightness (`rgb / 2`: black at half alpha over the opaque picture),
/// faded with the picture (`alpha`). Straight pictures get one rectangle
/// per dark row; rotated ones the same quad again, its texture
/// coordinates following the screen rows (affine in the screen position,
/// so exact for any transform).
pub fn draw_scanlines(vertices: &[Vertex; 4], alpha: u32) {
    if alpha == 0 {
        return;
    }
    // (the screen's pixel rows, as `gl_FragCoord`: inside a Sinden border's
    // screen margin, the rows of the pixels showing the picture)
    let user = renderer::current_matrix();
    let m = renderer::screen_transform(&user);
    let screen_height = renderer::screen_height();
    if m.is_axis_aligned() {
        // the dark rows as solid rectangles, in screen space: half the
        // pixels, on the renderers' flat fill (the textured quad below
        // blends every pixel of the picture)
        let (a, b) = (m.apply2(vertices[0].pos), m.apply2(vertices[3].pos));
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        // the rows whose centers the picture covers
        let first = (y0 - 0.5).ceil() as i32;
        let end = (y1 - 0.5).ceil() as i32;
        let color = (alpha * 128 + 127) / 255;
        // `mod(gl_FragCoord.y, 2.0) < 1.0`: even rows from the bottom
        let dark = (screen_height - 1) & 1;
        let start = first + ((dark - first) & 1);
        renderer::in_screen_pixels(|| {
            renderer::set_matrix(&crate::core::math::Transform::IDENTITY);
            for y in (start..end).step_by(2) {
                #[allow(clippy::cast_precision_loss, reason = "screen rows, far below 2^24")]
                let y = y as f32;
                renderer::draw_rect(x0, y, x1 - x0, 1.0, color, color);
            }
        });
        renderer::set_matrix(&user);
        return;
    }
    let verts = vertices.map(|v| {
        let y = m.apply2(v.pos).y;
        Vertex::new(
            v.pos,
            Vec2::new(0.5, scanline_texel(y, screen_height) / 2.0),
            0xFFFF_FF00 | alpha,
        )
    });
    let texture = scanline_texture();
    renderer::bind_texture(Some(&texture));
    renderer::set_texture_linear(false);
    renderer::draw_triangle_strips(&verts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::Recorder;
    use crate::core::math::Transform;
    use crate::core::renderer::DisplayList;
    use crate::core::renderer::software;

    fn params(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn shaders_parse() {
        assert_eq!(
            PictureShader::from_shader(":/shaders/shadow.glsl", &[]),
            (PictureShader::Shadow { offset: 6.0 }, None)
        );
        assert_eq!(
            PictureShader::from_shader(":/shaders/shadow.glsl", &params(&[("shadowOffset", "10")]))
                .0,
            PictureShader::Shadow { offset: 10.0 }
        );
        assert_eq!(
            PictureShader::from_shader(
                ":/shaders/scanlines.glsl",
                &params(&[("saturation", "0.5")])
            ),
            (PictureShader::Scanlines, Some(0.5))
        );
        let (b, _) = PictureShader::from_shader(
            ":/shaders/border.glsl",
            &params(&[("borderSize", "4"), ("borderColor", "FF0000FF")]),
        );
        let PictureShader::Border(b) = b else {
            panic!("{b:?}")
        };
        assert_eq!((b.size, b.color, b.inner_size), (4.0, 0xFF0000FF, 0.0));
        for other in ["crt", "blur", "grayscale", "pixelate"] {
            let path = format!(":/shaders/{other}.glsl");
            assert_eq!(
                PictureShader::from_shader(&path, &[]).0,
                PictureShader::None
            );
        }
        assert_eq!(
            PictureShader::from_shader("./my.glsl", &[]).0,
            PictureShader::None
        );
    }

    /// `shadow.glsl` evaluated per pixel center over a `w` x `h` opaque
    /// video quad (rows going down, as a video's texture coordinates):
    /// the picture's coverage and the shadow's alpha (0-255).
    fn shadow_reference(w: usize, h: usize, offset: f32) -> Vec<(bool, u32)> {
        let decal = Vec2::new(-offset / w as f32, -offset / h as f32);
        let inside = |t: Vec2| (0.0..=1.0).contains(&t.x) && (0.0..=1.0).contains(&t.y);
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = Vec2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                // outputSize.y negative (the video's rows go down)
                let pad = Vec2::new(v.x / (1.0 + decal.x), v.y * (1.0 - decal.y));
                let picture = inside(pad);
                let shadow = inside(Vec2::new(pad.x + decal.x, pad.y + decal.y));
                out.push((picture, if shadow { 128 } else { 0 }));
            }
        }
        out
    }

    fn rasterize(f: impl FnOnce(), w: i32, h: i32) -> Vec<u32> {
        let list: DisplayList = renderer::record_offscreen(f);
        software::rasterize(&list, w, h)
    }

    #[test]
    fn the_shadow_is_where_the_shader_draws_it() {
        let _rec = Recorder::install(64, 48);
        renderer::set_batocera_rendering(true);
        let (w, h, o) = (64usize, 48usize, 6.0);
        let size = Vec2::new(w as f32, h as f32);
        let ((p0, p1), _) = picture_rect(&PictureShader::Shadow { offset: o }, size);
        assert_eq!(p0, Vec2::ZERO);
        assert_eq!(p1, Vec2::new(58.0, 48.0 * 48.0 / 54.0));
        let pixels = rasterize(
            || {
                renderer::set_matrix(&Transform::IDENTITY);
                // a white picture over a white background: the shadow
                // darkens it to 127 where the picture doesn't cover it
                renderer::draw_rect(0.0, 0.0, size.x, size.y, 0xFFFFFFFF, 0xFFFFFFFF);
                draw_shadow(size, o, 255);
            },
            w as i32,
            h as i32,
        );
        let reference = shadow_reference(w, h, o);
        // the shader's blur aside (its edges' two texels), the same pixels
        let mut shadowed = 0;
        for (i, (&px, &(picture, shadow))) in pixels.iter().zip(&reference).enumerate() {
            let expected: u32 = if !picture && shadow > 0 { 127 } else { 255 };
            let (x, y) = (i % w, i / w);
            assert_eq!(px & 0xFF, expected, "({x}, {y})");
            shadowed += usize::from(expected == 127);
        }
        // the L: about 5 px right of the picture, 5 px under it
        assert!(shadowed > 5 * 40 + 5 * 50, "{shadowed}");
        renderer::set_batocera_rendering(false);
    }

    #[test]
    fn negative_or_oversized_offsets_draw_no_shadow() {
        let size = Vec2::new(40.0, 30.0);
        assert!(shadow_strips(size, -4.0).is_none());
        assert!(shadow_strips(size, 40.0).is_none());
        assert!(shadow_strips(Vec2::ZERO, 6.0).is_none());
        let ((_, p1), _) = picture_rect(&PictureShader::Shadow { offset: 40.0 }, size);
        assert_eq!(p1, size);
    }

    #[test]
    fn scanlines_darken_the_rows_gl_darkens() {
        // axis-aligned (rows of rectangles) or turned half a turn (the
        // textured quad)
        for (screen_h, turned) in [(48, false), (47, false), (48, true), (47, true)] {
            let _rec = Recorder::install(32, screen_h);
            let quad = |x0: f32, y0: f32, x1: f32, y1: f32| {
                [
                    Vertex::new(Vec2::new(x0, y0), Vec2::ZERO, 0xFFFFFFFF),
                    Vertex::new(Vec2::new(x0, y1), Vec2::ZERO, 0xFFFFFFFF),
                    Vertex::new(Vec2::new(x1, y0), Vec2::ZERO, 0xFFFFFFFF),
                    Vertex::new(Vec2::new(x1, y1), Vec2::ZERO, 0xFFFFFFFF),
                ]
            };
            let pixels = rasterize(
                || {
                    renderer::draw_rect(0.0, 0.0, 32.0, screen_h as f32, 0xFFFFFFFF, 0xFFFFFFFF);
                    // a quad placed by a scaled, translated matrix
                    let mut m = Transform::IDENTITY;
                    if turned {
                        m.translate(crate::core::math::Vec3::new(23.0, 36.0, 0.0));
                        m.rotate_z(std::f32::consts::PI);
                    } else {
                        m.translate(crate::core::math::Vec3::new(3.0, 5.0, 0.0));
                    }
                    m.scale(2.0);
                    renderer::set_matrix(&m);
                    assert_eq!(m.is_axis_aligned(), !turned);
                    draw_scanlines(&quad(0.0, 0.0, 10.0, 15.5), 255);
                },
                32,
                screen_h,
            );
            for y in 0..screen_h {
                let px = pixels[y as usize * 32 + 10] & 0xFF;
                let inside = (5..36).contains(&y);
                // `mod(gl_FragCoord.y, 2.0) < 1.0`: even rows from the bottom
                let dark = (screen_h - 1 - y) % 2 == 0;
                let expected = if inside && dark { 127 } else { 255 };
                // (the textured quad's blend rounds the half alpha up)
                assert!(
                    px.abs_diff(expected) <= 1,
                    "screen {screen_h}, turned {turned}, row {y}: {px}"
                );
            }
        }
    }

    /// One frame of a video picture `w` x `h` (a 320x240 texture)
    /// rasterized by the software renderer with `shader`'s shapes.
    #[inline(never)]
    fn bench_frame(shader: &PictureShader, w: f32, h: f32, picture: &TextureRef) -> Vec<u32> {
        let size = Vec2::new(w, h);
        let list = renderer::record_offscreen(|| {
            renderer::set_matrix(&Transform::IDENTITY);
            renderer::draw_rect(0.0, 0.0, w + 20.0, h + 20.0, 0x336699FF, 0x336699FF);
            let mut m = Transform::IDENTITY;
            m.translate(crate::core::math::Vec3::new(10.0, 10.0, 0.0));
            renderer::set_matrix(&m);
            let ((p0, p1), (t0, t1)) = picture_rect(shader, size);
            let v = [
                Vertex::new(p0, t0, 0xFFFFFFFF),
                Vertex::new(Vec2::new(p0.x, p1.y), Vec2::new(t0.x, t1.y), 0xFFFFFFFF),
                Vertex::new(Vec2::new(p1.x, p0.y), Vec2::new(t1.x, t0.y), 0xFFFFFFFF),
                Vertex::new(p1, t1, 0xFFFFFFFF),
            ];
            if let PictureShader::Shadow { offset } = shader {
                draw_shadow(size, *offset, 255);
            }
            renderer::bind_texture(Some(picture));
            renderer::draw_triangle_strips(&v);
            match shader {
                PictureShader::Scanlines => draw_scanlines(&v, 255),
                PictureShader::Border(b) => draw_border(b, size, 255),
                _ => {}
            }
        });
        software::rasterize(&list, w as i32 + 20, h as i32 + 20)
    }

    /// The software renderer's cost of the shaders' shapes: a picture
    /// drawn at the DE10-Nano's video box (the default detailed view's,
    /// 294 x 144 on its 640x360 surface) and at 640x480, with and
    /// without each shader. Time it, or count its instructions with
    /// `valgrind --tool=callgrind --toggle-collect='*bench_frame*'`:
    /// `cargo test --release --lib bench_picture_shaders -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore]
    fn bench_picture_shaders() {
        let _rec = Recorder::install(1280, 720);
        let texels: Vec<u8> = (0..320 * 240 * 4).map(|i| (i % 251) as u8 | 3).collect();
        let picture =
            renderer::create_texture(TextureType::Rgba, false, false, 320, 240, Some(&texels));
        let border = PictureShader::Border(BorderShader {
            size: 6.0,
            color: 0xFFFFFFFF,
            inner_size: 8.0,
            inner_color: 0x00000080,
            outer_size: 0.0,
            outer_color: 0,
        });
        let shaders = [
            ("plain", PictureShader::None),
            ("shadow", PictureShader::Shadow { offset: 6.0 }),
            ("scanlines", PictureShader::Scanlines),
            ("border", border),
        ];
        // `MS_PICTURE_BENCH=scanlines@294`: that shader at that width only
        // (to count its instructions under callgrind)
        let only = std::env::var("MS_PICTURE_BENCH").ok();
        for (w, h) in [(294.0, 144.0), (640.0, 480.0)] {
            for (name, shader) in &shaders {
                if only.as_deref().is_some_and(|o| o != format!("{name}@{w}")) {
                    continue;
                }
                // the best of 20 batches (other jobs share the machine)
                let n = 20;
                let mut best = f64::MAX;
                for _ in 0..20 {
                    let t = std::time::Instant::now();
                    for _ in 0..n {
                        std::hint::black_box(bench_frame(shader, w, h, &picture));
                    }
                    best = best.min(t.elapsed().as_secs_f64() * 1e6 / f64::from(n));
                }
                eprintln!("{w}x{h} {name}: {best:.1} us per frame");
            }
        }
    }

    #[test]
    fn the_border_draws_its_bands() {
        let _rec = Recorder::install(40, 40);
        renderer::set_batocera_rendering(true);
        let b = BorderShader {
            size: 4.0,
            color: 0xFF0000FF,
            inner_size: 0.0,
            inner_color: 0,
            outer_size: 2.0,
            outer_color: 0x000000FF,
        };
        let size = Vec2::new(40.0, 40.0);
        let ((p0, p1), (t0, t1)) = picture_rect(&PictureShader::Border(b), size);
        assert_eq!((p0, p1), (Vec2::new(6.0, 6.0), Vec2::new(34.0, 34.0)));
        // d = (2 + 2) / 40: the picture slightly cropped
        assert!((t0.x - (0.15 / 0.8 - 0.1)).abs() < 1e-6);
        assert!((t0.y - (0.15 * 1.2 - 0.1)).abs() < 1e-6);
        assert!(t1.x <= 1.0 + 1e-6 && t1.y <= 1.0 + 1e-6);
        let pixels = rasterize(
            || {
                renderer::draw_rect(0.0, 0.0, 40.0, 40.0, 0xFFFFFFFF, 0xFFFFFFFF);
                draw_border(&b, size, 255);
            },
            40,
            40,
        );
        let at = |x: usize, y: usize| pixels[y * 40 + x] & 0x00FF_FFFF;
        // the border, red, 2 to 6 px from the edges
        assert_eq!(at(20, 3), 0xFF0000);
        assert_eq!(at(37, 20), 0xFF0000);
        // the outer shadow darkens toward the border
        assert!(at(20, 1) & 0xFF < 255 && at(20, 1) & 0xFF > 0);
        assert!(at(20, 0) & 0xFF > at(20, 1) & 0xFF);
        // inside: untouched
        assert_eq!(at(20, 20), 0xFFFFFF);
        renderer::set_batocera_rendering(false);
    }
}
