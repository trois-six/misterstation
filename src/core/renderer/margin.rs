//! Batocera's screen margin (`Renderer::setScreenMargin`,
//! `screenToviewport`, in Batocera's `es-core/src/renderers/Renderer.cpp`):
//! the UI shrunk inside a Sinden light gun's border. Not in ES.
//!
//! Batocera keeps the screen's projection (`0..screenWidth` by
//! `0..screenHeight`) and sets the GL viewport to the screen less the
//! margin on each side: everything drawn is laid out on the whole screen
//! and shown scaled into the margin's inside, by `dx = (screenWidth - 2 *
//! marginX) / screenWidth` across and `dy` down, and offset by the margin.
//! Its scissor rectangles go through `screenToviewport` (the same scale and
//! offset, truncated to integers), and so do the rectangles its hit tests
//! compare the pointer with (`getScreenRect(..., viewPort = true)`): the
//! pointer stays in the screen's pixels.
//!
//! Here the vertices are recorded in the screen's pixels: the scale and
//! offset are folded into the matrix the renderer transforms them by
//! ([`Viewport::map_matrix`]: the GL viewport transform `x * w / W + vx`
//! is that product), the scissor is mapped as Batocera maps it and kept
//! inside the viewport (GL clips every primitive to it), so that every
//! backend (software, GL, GLES, Vulkan) draws the same frame without a
//! viewport of its own. See the renderer's `set_screen_margin`.
//!
//! **The frame on the layout screen too** ([`Layout`], MiSTerStation, not
//! in Batocera). MiSTer's menu core shows the frames of a motion at half
//! the size, scaled by its UI layer (the software renderer's `half`), and
//! can scale them by any step: a frame of the UI laid out on the whole
//! screen, halved, is shown scaled into the margin's inside, the border
//! around it at the full size. When the backend asks for it
//! ([`super::set_layout_wanted`]: a display that shows the border of such
//! frames), the renderer records each command of a frame inside a margin
//! a second time, as the frame without a margin records it (the same
//! vertices, clip rectangle and bounds, bit for bit), into the frame's
//! [`Layout`]: the half-size frames then see exactly what they see
//! without a margin (the fast paths of whole-pixel halves, the caches),
//! instead of a UI shrunk by 0.973 x 0.952 that none of them takes. What
//! is drawn in the screen's pixels (the border, the crosshairs, the mouse
//! pointer, [`super::in_screen_pixels`]) goes there through the inverse
//! of the viewport's mapping ([`Viewport::unmap_point`]; the border lands
//! outside the layout screen, which the display shows anyway). The two
//! lists have the same commands in the same order (one entry for each:
//! a command whose bounds are empty on the layout screen keeps its place
//! with empty bounds), so that what a backend drops from the head of the
//! frame (the hidden commands, the bottom image a hardware layer shows)
//! leaves both ([`super::DisplayList::drop_head`]). The full-size frames
//! are the screen's list, drawn the usual way.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "Batocera's int and float conversions of screen coordinates, far below 2^24"
)]

use super::Rect;
use crate::core::math::{Transform, Vec2};

/// The place of the UI on the screen with a screen margin: the margin's
/// inside, and the scale from the screen to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// `screenMargin`, in pixels on each side.
    pub margin: (i32, i32),
    /// `(screenWidth - 2 * screenMargin.x()) / (float)screenWidth`.
    pub dx: f32,
    /// `(screenHeight - 2 * screenMargin.y()) / (float)screenHeight`.
    pub dy: f32,
    /// The viewport: the screen less the margin on each side (empty when
    /// the margin leaves nothing).
    pub rect: Rect,
}

impl Viewport {
    /// The viewport of margin `(x, y)` on a `width` x `height` screen;
    /// `None` for no margin (or no screen): the screen is drawn as it is.
    #[must_use]
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Option<Self> {
        if (x, y) == (0, 0) || width <= 0 || height <= 0 {
            return None;
        }
        let (w, h) = (width - 2 * x, height - 2 * y);
        Some(Self {
            margin: (x, y),
            dx: w as f32 / width as f32,
            dy: h as f32 / height as f32,
            rect: Rect::new(x, y, w.max(0), h.max(0)),
        })
    }

    /// `screenToviewport`: a rectangle of the screen to the pixels showing
    /// it, truncated toward zero as Batocera's `int` conversions.
    #[must_use]
    pub fn map_rect(&self, r: Rect) -> Rect {
        let (mx, my) = (self.margin.0 as f32, self.margin.1 as f32);
        Rect::new(
            (mx + r.x as f32 * self.dx) as i32,
            (my + r.y as f32 * self.dy) as i32,
            (r.w as f32 * self.dx) as i32,
            (r.h as f32 * self.dy) as i32,
        )
    }

    /// `m` followed by the viewport's scale and offset: a draw placed by
    /// `m` on the screen, placed in the pixels showing it.
    #[must_use]
    pub fn map_matrix(&self, m: &Transform) -> Transform {
        let mut out = *m;
        let (mx, my) = (self.margin.0 as f32, self.margin.1 as f32);
        // (the last row is always 0 0 0 1)
        for c in [0, 4, 8, 12] {
            out.m[c] *= self.dx;
            out.m[c + 1] *= self.dy;
        }
        out.m[12] += mx;
        out.m[13] += my;
        out
    }

    /// A point of the screen to the pixel position showing it.
    #[must_use]
    pub fn map_point(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            self.margin.0 as f32 + p.x * self.dx,
            self.margin.1 as f32 + p.y * self.dy,
        )
    }

    /// A size on the screen to its size in pixels.
    #[must_use]
    pub fn map_size(&self, s: Vec2) -> Vec2 {
        Vec2::new(s.x * self.dx, s.y * self.dy)
    }

    /// The rectangle of the screen (as laid out) that the pixels of `r`
    /// show: the inverse of [`Self::map_rect`], rounded outwards.
    #[must_use]
    pub fn unmap_rect(&self, r: Rect) -> Rect {
        let a = self.unmap_point(r.x as f32, r.y as f32);
        let b = self.unmap_point((r.x + r.w) as f32, (r.y + r.h) as f32);
        let (floor, ceil) = (crate::core::math::floor, crate::core::math::ceil);
        let (x0, y0) = (floor(a.x) as i32, floor(a.y) as i32);
        let (x1, y1) = (ceil(b.x) as i32, ceil(b.y) as i32);
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    /// The point of the screen shown at pixel position `(x, y)` (the
    /// inverse of [`Self::map_point`]).
    #[must_use]
    pub fn unmap_point(&self, x: f32, y: f32) -> Vec2 {
        let unscale = |v: f32, m: i32, d: f32| {
            if d > 0.0 { (v - m as f32) / d } else { v }
        };
        Vec2::new(
            unscale(x, self.margin.0, self.dx),
            unscale(y, self.margin.1, self.dy),
        )
    }
}

/// A frame inside a screen margin recorded on the layout screen as well
/// (see the module documentation): the frame's
/// [`super::DisplayList::layout`].
pub struct Layout {
    /// The margin the frame is shown inside.
    pub viewport: Viewport,
    /// The frame's commands, one for each of the frame's, as the frame
    /// without a margin has them.
    pub list: super::DisplayList,
}

/// Tests: `list` (a frame of a `width` x `height` screen) recorded again
/// through the renderer inside a screen margin of `margin` pixels on each
/// side, as the window records a frame inside a Sinden border; its frame
/// border is kept. Takes the renderer of this thread (none installed
/// after).
#[cfg(test)]
pub(crate) fn record_inside(
    list: &super::DisplayList,
    width: i32,
    height: i32,
    margin: i32,
) -> super::DisplayList {
    use crate::core::renderer as r;
    let frames = tests::Frames::install(width, height);
    r::set_screen_margin(margin, margin);
    replay(list);
    let mut out = super::DisplayList::from_cmds(&frames.frame());
    out.frame_border = list.frame_border();
    r::set_screen_margin(0, 0);
    drop(r::deinit());
    out
}

/// Tests: draws the commands of `list` again through the renderer, each in
/// its clip rectangle.
#[cfg(test)]
fn replay(list: &super::DisplayList) {
    use super::Primitive;
    use crate::core::renderer as r;
    for (cmd, verts) in list.iter() {
        let c = cmd.clip;
        r::push_clip_rect(
            crate::core::math::Vec2i::new(c.x, c.y),
            crate::core::math::Vec2i::new(c.w, c.h),
        );
        r::bind_texture(cmd.texture.as_ref());
        r::set_matrix(&Transform::IDENTITY);
        match cmd.kind {
            Primitive::TriangleStrip => r::draw_triangle_strips_ex(verts, cmd.src, cmd.dst),
            Primitive::Lines => r::draw_lines(verts),
        }
        r::pop_clip_rect();
    }
}

/// Tests: `list` (a frame of a `width` x `height` screen) recorded again
/// through the renderer as the window records a frame inside the Sinden
/// border of a display showing the border of half-size frames (the layout
/// recorded too, [`super::set_layout_wanted`]): inside a screen margin of
/// `t` pixels on each side, then the border (`gun_manager::render_borders`),
/// `t` pixels of white on the whole screen, told to the renderer as a
/// frame. Takes the renderer of this thread (none installed after).
#[cfg(test)]
pub(crate) fn record_with_border(
    list: &super::DisplayList,
    width: i32,
    height: i32,
    t: i32,
) -> super::DisplayList {
    use crate::core::renderer as r;
    let lists = tests::Lists::install(width, height);
    r::set_layout_wanted(true);
    r::set_screen_margin(t, t);
    replay(list);
    // the border, on the whole screen
    r::set_screen_margin(0, 0);
    r::set_matrix(&Transform::IDENTITY);
    r::bind_texture(None);
    r::set_frame_border(super::FrameBorder {
        left: t,
        top: t,
        right: t,
        bottom: t,
        color: 0xFF_FFFF,
    });
    let (w, h, b) = (width as f32, height as f32, t as f32);
    for (x, y, rw, rh) in [
        (0.0, 0.0, w, b),
        (w - b, 0.0, b, h),
        (0.0, h - b, w, b),
        (0.0, 0.0, b, h),
    ] {
        r::draw_rect(x, y, rw, rh, 0xFFFF_FFFF, 0xFFFF_FFFF);
    }
    r::set_screen_margin(t, t);
    let out = lists.frame();
    r::set_screen_margin(0, 0);
    r::set_layout_wanted(false);
    drop(r::deinit());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_margin_is_no_viewport() {
        assert_eq!(Viewport::new(0, 0, 1920, 1080), None);
        assert_eq!(Viewport::new(3, 3, 0, 1080), None);
    }

    /// The scale, the inside and the mapping of rectangles, for borders of
    /// odd and even widths and Batocera's 4:3 frame (a horizontal margin
    /// larger than the vertical one).
    #[test]
    #[allow(clippy::float_cmp)]
    fn the_margin_maps_the_screen_into_its_inside() {
        for (w, h, mx, my) in [
            (1920, 1080, 39, 39),
            (1920, 1080, 20, 20),
            (1920, 1080, 59, 59),
            (1280, 720, 26, 26),
            (1280, 720, 13, 13),
            (1280, 720, 199, 39),
            (640, 480, 7, 7),
        ] {
            let v = Viewport::new(mx, my, w, h).unwrap();
            assert_eq!(v.rect, Rect::new(mx, my, w - 2 * mx, h - 2 * my));
            assert_eq!(v.dx, (w - 2 * mx) as f32 / w as f32);
            assert_eq!(v.dy, (h - 2 * my) as f32 / h as f32);
            // the whole screen is the inside (to the float rounding of the
            // scale: never a pixel more)
            let all = v.map_rect(Rect::new(0, 0, w, h));
            assert_eq!((all.x, all.y), (mx, my));
            assert!((w - 2 * mx - all.w).abs() <= 1 && all.w <= w - 2 * mx);
            assert!((h - 2 * my - all.h).abs() <= 1 && all.h <= h - 2 * my);
            // a rectangle: Batocera's formula, truncated
            let mapped = v.map_rect(Rect::new(101, 57, 333, 91));
            assert_eq!(mapped.x, (mx as f32 + 101.0 * v.dx) as i32);
            assert_eq!(mapped.y, (my as f32 + 57.0 * v.dy) as i32);
            assert_eq!(mapped.w, (333.0 * v.dx) as i32);
            assert_eq!(mapped.h, (91.0 * v.dy) as i32);
            // the matrix places points where the viewport shows them
            let mut trans = Transform::IDENTITY;
            trans.translate(crate::core::math::Vec3::new(10.5, -3.0, 0.0));
            trans.scale(2.0);
            let point = Vec2::new(17.0, 23.0);
            let by_matrix = v.map_matrix(&trans).apply2(point);
            let shown = v.map_point(trans.apply2(point));
            assert!((by_matrix.x - shown.x).abs() < 1e-3 && (by_matrix.y - shown.y).abs() < 1e-3);
            // and back
            let back = v.unmap_point(shown.x, shown.y);
            let want = trans.apply2(point);
            assert!((back.x - want.x).abs() < 1e-3 && (back.y - want.y).abs() < 1e-3);
        }
    }

    /// Negative coordinates truncate toward zero, as C's `int` conversion.
    #[test]
    fn rectangles_off_the_screen_truncate_toward_zero() {
        let v = Viewport::new(39, 39, 1920, 1080).unwrap();
        let m = v.map_rect(Rect::new(-100, -2000, 10, 10));
        assert_eq!(m.x, (39.0 - 100.0 * v.dx) as i32);
        assert_eq!(m.x, -56);
        assert_eq!(m.y, (39.0 - 2000.0 * v.dy) as i32);
    }

    // -- the renderer with a screen margin ------------------------------

    use std::cell::RefCell;
    use std::rc::Rc;

    use super::super::effects::{ScreenEffect, ScreenEffectRegion};
    use super::super::{Backend, DisplayList, DrawCmd, Geometry, Vertex};
    use crate::core::math::{Vec2i, Vec3};
    use crate::core::renderer;

    /// Keeps each frame's commands and screen effects.
    #[derive(Clone, Default)]
    pub(super) struct Frames {
        cmds: Rc<RefCell<Vec<Vec<DrawCmd>>>>,
        effects: Rc<RefCell<Vec<Rect>>>,
    }

    impl Backend for Frames {
        fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
            self.cmds.borrow_mut().push(cmds.to_vec());
        }
        fn set_screen_effects(&mut self, effects: &[ScreenEffectRegion]) {
            *self.effects.borrow_mut() = effects.iter().map(|e| e.rect).collect();
        }
    }

    impl Frames {
        pub(super) fn install(w: i32, h: i32) -> Self {
            let frames = Self::default();
            renderer::init(
                Geometry {
                    window_width: w,
                    window_height: h,
                    screen_width: w,
                    screen_height: h,
                    ..Geometry::default()
                },
                Box::new(frames.clone()),
            );
            frames
        }

        pub(super) fn frame(&self) -> Vec<DrawCmd> {
            renderer::swap_buffers();
            self.cmds.borrow_mut().pop().unwrap_or_default()
        }
    }

    /// Keeps each frame's whole list, its layout included.
    #[derive(Clone, Default)]
    pub(super) struct Lists {
        lists: Rc<RefCell<Vec<DisplayList>>>,
    }

    impl Backend for Lists {
        fn render_list(&mut self, list: &DisplayList, _prev: &DisplayList, _force: bool) {
            self.lists.borrow_mut().push(list.copy_all());
        }
        fn render(&mut self, _cmds: &[DrawCmd], _force: bool) {}
    }

    impl Lists {
        pub(super) fn install(w: i32, h: i32) -> Self {
            let lists = Self::default();
            renderer::init(
                Geometry {
                    window_width: w,
                    window_height: h,
                    screen_width: w,
                    screen_height: h,
                    ..Geometry::default()
                },
                Box::new(lists.clone()),
            );
            lists
        }

        pub(super) fn frame(&self) -> DisplayList {
            renderer::swap_buffers();
            self.lists.borrow_mut().pop().unwrap_or_default()
        }
    }

    /// A frame of the kinds of draws a view makes: a full-screen
    /// background, a clipped list with a fractional translation, a
    /// rectangle in a nested clip, a line.
    fn scene(w: i32, h: i32) {
        let (fw, fh) = (w as f32, h as f32);
        renderer::set_matrix(&Transform::IDENTITY);
        renderer::draw_rect(0.0, 0.0, fw, fh, 0x2040_60FF, 0x2040_60FF);
        renderer::push_clip_rect(Vec2i::new(w / 8, h / 6), Vec2i::new(w / 2, h / 2));
        let mut t = Transform::IDENTITY;
        t.translate(Vec3::new(fw / 7.0 + 0.4, fh / 5.0 + 0.6, 0.0));
        renderer::set_matrix(&t);
        renderer::draw_rect(0.0, 0.0, fw / 3.0, fh / 9.0, 0xC080_40FF, 0xFFFF_FF80);
        renderer::push_clip_rect(Vec2i::new(0, 0), Vec2i::new(w / 4, 0));
        renderer::draw_rect(-5.0, 3.0, fw / 2.0, 7.0, 0x00FF_00FF, 0x00FF_00FF);
        renderer::pop_clip_rect();
        renderer::pop_clip_rect();
        renderer::set_matrix(&Transform::IDENTITY);
        renderer::bind_texture(None);
        renderer::draw_lines(&[
            Vertex::new(Vec2::new(3.0, fh - 4.0), Vec2::ZERO, 0xFFFF_FFFF),
            Vertex::new(Vec2::new(fw - 3.0, fh - 4.0), Vec2::ZERO, 0xFFFF_FFFF),
        ]);
    }

    type Bits = Vec<(Vec<[u32; 4]>, Rect, Rect)>;

    fn bits(cmds: &[DrawCmd]) -> Bits {
        cmds.iter()
            .map(|c| {
                let v = c
                    .verts
                    .iter()
                    .map(|v| {
                        [
                            v.pos.x.to_bits(),
                            v.pos.y.to_bits(),
                            v.tex.x.to_bits(),
                            v.col,
                        ]
                    })
                    .collect();
                (v, c.clip, c.bounds)
            })
            .collect()
    }

    /// Free when unused: a margin of (0, 0) changes nothing, and a margin
    /// set then taken away leaves the frames exactly what they were, with
    /// ES's rendering and Batocera's.
    #[test]
    fn without_a_margin_the_frames_are_unchanged() {
        let _lock = crate::core::test_lock::lock();
        for batocera in [false, true] {
            renderer::set_batocera_rendering(batocera);
            let frames = Frames::install(320, 240);
            scene(320, 240);
            let before = bits(&frames.frame());
            assert_eq!(renderer::set_screen_margin(0, 0), (0, 0));
            scene(320, 240);
            assert_eq!(bits(&frames.frame()), before);
            assert_eq!(renderer::set_screen_margin(7, 7), (0, 0));
            scene(320, 240);
            assert_ne!(bits(&frames.frame()), before);
            assert_eq!(renderer::set_screen_margin(0, 0), (7, 7));
            scene(320, 240);
            assert_eq!(bits(&frames.frame()), before);
            assert_eq!(renderer::screen_margin(), (0, 0));
            assert_eq!(renderer::viewport(), None);
        }
        renderer::set_batocera_rendering(false);
        drop(renderer::deinit());
    }

    /// Inside the margin of Sinden borders of odd and even widths (and the
    /// 4:3 frame's wider horizontal margin), the frame is the screen's
    /// layout scaled into the inside: every vertex where the viewport
    /// shows it, every scissor Batocera's mapping of the clip rectangle
    /// kept inside the viewport, nothing outside it.
    #[test]
    #[allow(clippy::cast_sign_loss)]
    fn the_ui_is_drawn_scaled_inside_the_margin() {
        let _lock = crate::core::test_lock::lock();
        for (w, h, mx, my) in [
            (320, 240, 4, 4),
            (320, 240, 5, 5),
            (320, 240, 7, 3),
            (321, 181, 9, 9),
            (256, 192, 40, 6),
        ] {
            let frames = Frames::install(w, h);
            scene(w, h);
            let plain = frames.frame();
            renderer::set_screen_margin(mx, my);
            let v = renderer::viewport().unwrap();
            scene(w, h);
            let shrunk = frames.frame();
            assert_eq!(plain.len(), shrunk.len(), "{w}x{h} margin {mx}, {my}");
            for (a, b) in plain.iter().zip(&shrunk) {
                assert_eq!(b.clip, v.map_rect(a.clip).intersect(&v.rect));
                assert_eq!(b.bounds.intersect(&v.rect), b.bounds);
                for (p, q) in a.verts.iter().zip(&b.verts) {
                    let want = v.map_point(p.pos);
                    assert!(
                        (want.x - q.pos.x).abs() < 1e-3 && (want.y - q.pos.y).abs() < 1e-3,
                        "{want:?} {:?}",
                        q.pos
                    );
                    assert_eq!((p.tex, p.col), (q.tex, q.col));
                }
            }
            // the background fills the inside exactly; outside, nothing
            let pixels = super::super::software::rasterize(&DisplayList::from_cmds(&shrunk), w, h);
            let at = |x: i32, y: i32| pixels[(y * w + x) as usize] & 0x00FF_FFFF;
            for y in 0..h {
                for x in 0..w {
                    let inside = v.rect.intersect(&Rect::new(x, y, 1, 1)).w == 1;
                    if !inside {
                        assert_eq!(at(x, y), 0, "{w}x{h} margin {mx}, {my}: pixel {x}, {y}");
                    }
                }
            }
            assert_eq!(at(mx, my), 0x0020_4060);
            assert_eq!(at(w - mx - 1, h - my - 1), 0x0020_4060);
            renderer::set_screen_margin(0, 0);
        }
        drop(renderer::deinit());
    }

    /// The matrix a component reads back is its own (the layout's); a
    /// picture drawn in the screen's pixels is not scaled; offscreen
    /// pictures (text glows, shader passes) never are; the margin stays
    /// over the frames until set again; a new screen drops it.
    #[test]
    fn matrices_offscreen_lists_and_frames_with_a_margin() {
        let _lock = crate::core::test_lock::lock();
        let frames = Frames::install(200, 100);
        renderer::set_screen_margin(10, 5);
        let mut t = Transform::IDENTITY;
        t.translate(Vec3::new(20.0, 30.0, 0.0));
        renderer::set_matrix(&t);
        assert_eq!(renderer::current_matrix(), t);
        let v = renderer::viewport().unwrap();
        assert_eq!(renderer::screen_transform(&t), v.map_matrix(&t));
        assert_eq!(renderer::scissor(), v.rect);
        // in the screen's pixels: placed as given, the scissor kept
        renderer::in_screen_pixels(|| {
            renderer::set_matrix(&Transform::IDENTITY);
            renderer::draw_rect(12.0, 7.0, 4.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
            assert_eq!(renderer::scissor(), v.rect);
        });
        // and the matrix before it is back, scaled
        assert_eq!(renderer::current_matrix(), t);
        renderer::draw_rect(0.0, 0.0, 4.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        let offscreen = renderer::record_offscreen(|| {
            renderer::draw_rect(0.0, 0.0, 4.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        });
        let (cmd, verts) = offscreen.iter().next().unwrap();
        assert_eq!(verts[3].pos, Vec2::new(4.0, 4.0));
        assert!(cmd.clip.w > 1_000_000);
        let frame = frames.frame();
        assert_eq!(frame[0].verts[0].pos, Vec2::new(12.0, 7.0));
        assert_eq!(frame[0].verts[3].pos, Vec2::new(16.0, 11.0));
        assert_eq!(frame[1].verts[0].pos, v.map_point(Vec2::new(20.0, 30.0)));
        // the next frame starts with the margin, the identity scaled
        assert_eq!(renderer::screen_margin(), (10, 5));
        assert_eq!(renderer::scissor(), v.rect);
        assert_eq!(renderer::current_matrix(), Transform::IDENTITY);
        renderer::draw_rect(0.0, 0.0, 200.0, 100.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        let frame = frames.frame();
        assert_eq!(frame[0].verts[0].pos, Vec2::new(10.0, 5.0));
        assert_eq!(frame[0].bounds, v.rect);
        // a screen effect covers the pixels showing its rectangle
        renderer::push_screen_effect(
            Rect::new(0, 0, 100, 50),
            ScreenEffect::Grayscale { colorize: 0 },
        );
        frames.frame();
        assert_eq!(
            *frames.effects.borrow(),
            [v.map_rect(Rect::new(0, 0, 100, 50))]
        );
        // a new screen: no margin until the window sets it again
        let _frames = Frames::install(200, 100);
        assert_eq!(renderer::screen_margin(), (0, 0));
        drop(renderer::deinit());
    }

    // -- the frame on the layout screen (MiSTer's half-size frames) ------

    fn list_bits(list: &DisplayList) -> Bits {
        bits(&list.to_draw_cmds())
    }

    /// The frame's layout (what MiSTer's half-size frames inside a margin
    /// are drawn from) is, bit for bit, the frame recorded without a
    /// margin: every vertex, clip rectangle and bound, with ES's rendering
    /// and Batocera's; the frame itself is the one recorded inside the
    /// margin without a layout. Free when unused: nothing without a margin
    /// or before the backend asks for it (from the next frame), and the
    /// frame where the margin goes away has none.
    #[test]
    fn the_layout_is_the_frame_without_a_margin() {
        let _lock = crate::core::test_lock::lock();
        for batocera in [false, true] {
            renderer::set_batocera_rendering(batocera);
            for (w, h, mx, my) in [(320, 240, 4, 4), (320, 240, 7, 3), (321, 181, 9, 9)] {
                let lists = Lists::install(w, h);
                scene(w, h);
                let plain = lists.frame();
                assert!(plain.layout().is_none());
                renderer::set_screen_margin(mx, my);
                scene(w, h);
                let shrunk = lists.frame();
                assert!(shrunk.layout().is_none());
                // asked between two frames: from the next one
                renderer::set_layout_wanted(true);
                scene(w, h);
                assert!(lists.frame().layout().is_none());
                scene(w, h);
                let framed = lists.frame();
                let layout = framed.layout().expect("the frame's layout");
                assert_eq!(Some(layout.viewport), renderer::viewport());
                assert_eq!(list_bits(&framed), list_bits(&shrunk));
                assert!(framed == shrunk);
                assert_eq!(list_bits(&layout.list), list_bits(&plain));
                assert!(layout.list == plain);
                // the margin goes away: the frame has no layout
                renderer::set_screen_margin(0, 0);
                scene(w, h);
                let after = lists.frame();
                assert!(after.layout().is_none());
                assert_eq!(list_bits(&after), list_bits(&plain));
                renderer::set_layout_wanted(false);
            }
        }
        renderer::set_batocera_rendering(false);
        drop(renderer::deinit());
    }

    /// What is drawn in the screen's pixels (the Sinden border and the
    /// crosshairs, with no margin; a picture of [`in_screen_pixels`]) goes
    /// to the layout through the inverse of the viewport's mapping, one
    /// command for each of the frame's: the border lands outside the
    /// layout screen (the layout drawn is the frame without a margin, pixel
    /// for pixel), a crosshair where the screen shows it. The video key and
    /// the commands dropped from the head follow.
    #[test]
    #[allow(clippy::cast_sign_loss)]
    fn draws_in_the_screen_s_pixels_go_back_to_the_layout_screen() {
        let _lock = crate::core::test_lock::lock();
        for (w, h, t) in [(320, 240, 4), (320, 240, 5), (256, 192, 7)] {
            let lists = Lists::install(w, h);
            scene(w, h);
            let plain = lists.frame();
            renderer::set_layout_wanted(true);
            renderer::set_screen_margin(t, t);
            let v = renderer::viewport().unwrap();
            scene(w, h);
            renderer::draw_video_key(
                &[
                    Vertex::new(Vec2::new(40.0, 30.0), Vec2::ZERO, 0xFFFF_FFFF),
                    Vertex::new(Vec2::new(40.0, 90.0), Vec2::ZERO, 0xFFFF_FFFF),
                    Vertex::new(Vec2::new(120.0, 30.0), Vec2::ZERO, 0xFFFF_FFFF),
                    Vertex::new(Vec2::new(120.0, 90.0), Vec2::ZERO, 0xFFFF_FFFF),
                ],
                None,
            );
            // the border, as `gun_manager::render_borders` draws it
            renderer::set_screen_margin(0, 0);
            renderer::set_matrix(&Transform::IDENTITY);
            let (fw, fh, ft) = (w as f32, h as f32, t as f32);
            for (x, y, rw, rh) in [
                (0.0, 0.0, fw, ft),
                (fw - ft, 0.0, ft, fh),
                (0.0, fh - ft, fw, ft),
                (0.0, 0.0, ft, fh),
            ] {
                renderer::draw_rect(x, y, rw, rh, 0xFFFF_FFFF, 0xFFFF_FFFF);
            }
            // a crosshair
            renderer::draw_rect(100.0, 50.0, 10.0, 10.0, 0xFF00_00FF, 0xFF00_00FF);
            renderer::set_screen_margin(t, t);
            // a picture in the screen's pixels
            renderer::in_screen_pixels(|| {
                renderer::set_matrix(&Transform::IDENTITY);
                renderer::draw_rect(60.0, 70.0, 8.0, 8.0, 0x00FF_00FF, 0x00FF_00FF);
            });
            let mut frame = lists.frame();
            let layout = frame.layout().expect("the frame's layout");
            assert_eq!(layout.list.len(), frame.len());
            assert_eq!(layout.list.video_key(), frame.video_key());
            let n = plain.len();
            // the scene and the video key: as without a margin
            for ((a, va), (b, vb)) in plain.iter().zip(layout.list.iter()) {
                assert!(va.iter().zip(vb).all(|(p, q)| p.pos == q.pos));
                assert_eq!((a.clip, a.bounds), (b.clip, b.bounds));
            }
            // the rest: where the screen shows them, back on the layout
            for ((a, va), (b, vb)) in frame.iter().zip(layout.list.iter()).skip(n + 1) {
                for (p, q) in va.iter().zip(vb) {
                    let want = v.unmap_point(p.pos.x, p.pos.y);
                    assert!((want.x - q.pos.x).abs() < 1e-3 && (want.y - q.pos.y).abs() < 1e-3);
                }
                let screen = Rect::new(0, 0, w, h);
                assert_eq!(b.clip, v.unmap_rect(a.clip).intersect(&screen));
                assert_eq!(b.bounds.intersect(&b.clip), b.bounds);
            }
            // the border draws nothing on the layout screen
            let (cross, picture) = (n + 5, n + 6);
            let mut drawn = DisplayList::new();
            for (i, (c, verts)) in layout.list.iter().enumerate() {
                if i != cross && i != picture && Some(i) != frame.video_key().map(|k| k.cmd) {
                    drawn.push_cmd(c, verts);
                }
            }
            assert_eq!(
                super::super::software::rasterize(&drawn, w, h),
                super::super::software::rasterize(&plain, w, h),
                "{w}x{h} border {t}"
            );
            // the crosshair: its corner where the screen shows it
            let corner = layout.list.verts(&layout.list.cmds()[cross])[0].pos;
            let want = v.unmap_point(100.0, 50.0);
            assert!((corner.x - want.x).abs() < 1e-3 && (corner.y - want.y).abs() < 1e-3);
            // a head dropped from the frame leaves its layout too
            let third = layout.list.verts(&layout.list.cmds()[2]).to_vec();
            frame.drop_head(2);
            let layout = frame.layout().unwrap();
            assert_eq!(layout.list.len(), frame.len());
            assert_eq!(
                layout.list.verts(&layout.list.cmds()[0])[0].pos,
                third[0].pos
            );
            assert_eq!(
                layout.list.video_key().map(|k| k.cmd),
                frame.video_key().map(|k| k.cmd)
            );
            renderer::set_screen_margin(0, 0);
            renderer::set_layout_wanted(false);
        }
        drop(renderer::deinit());
    }

    /// A frame whose margin is set after it started drawing records no
    /// layout (both lists keep one command for each); the next one does.
    /// An offscreen picture never has one.
    #[test]
    fn a_margin_set_during_a_frame_waits_for_the_next_one() {
        let _lock = crate::core::test_lock::lock();
        let lists = Lists::install(200, 100);
        renderer::set_layout_wanted(true);
        renderer::draw_rect(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        renderer::set_screen_margin(10, 5);
        renderer::draw_rect(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        assert!(lists.frame().layout().is_none());
        let offscreen = renderer::record_offscreen(|| {
            renderer::draw_rect(0.0, 0.0, 4.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        });
        assert!(offscreen.layout().is_none());
        renderer::draw_rect(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        let frame = lists.frame();
        assert_eq!(frame.layout().map(|l| l.list.len()), Some(1));
        renderer::set_screen_margin(0, 0);
        renderer::set_layout_wanted(false);
        drop(renderer::deinit());
    }
}
