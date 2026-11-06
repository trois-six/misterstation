//! Batocera's theme shaders on the fixed-function backend (not an ES
//! file): the pointwise `screenshader` effects (`grayscale`, `negative`,
//! `scanlines`) and the read-back of the frame on display for the menu
//! background (`fadeShader`), with the software renderer's pixels (see
//! `docs/porting/batocera-theme-rendering.md`).
//!
//! GL 1.x and GLES 1 have no shaders, and their texture combiners can't
//! compute the effects' fixed point (no integer floor, no comparisons for
//! the scanline parity), so the effects run on the CPU: once the frame's
//! display list is drawn, the bounding rectangle of the effect regions is
//! read back (`glReadPixels`), turned into screen rows, the software
//! renderer's [`apply_row`](crate::core::renderer::effects::apply_row)
//! runs on them, and the result is uploaded into a texture drawn back over
//! the area in screen space (through `Renderer::init`'s projection, nearest
//! sampled one texel per pixel). The texture and the buffers exist only
//! while a theme shows effects.

use super::ffi::{self, GLuint, Gl};
use crate::core::backend::sdl::{screen_rect_to_window, window_to_screen};
use crate::core::renderer::effects::{ScreenEffectRegion, regions_bounds};
use crate::core::renderer::{Geometry, Rect};

/// The screen area the effects change: the union of their regions, on the
/// screen.
pub fn effect_area(effects: &[ScreenEffectRegion], g: &Geometry) -> Rect {
    regions_bounds(effects).intersect(&Rect::new(0, 0, g.screen_width, g.screen_height))
}

/// The window rectangle showing the screen rectangle `area`, clipped to
/// the window (top-left origin).
pub fn area_in_window(area: Rect, g: &Geometry) -> Rect {
    screen_rect_to_window(area, g).intersect(&Rect::new(0, 0, g.window_width, g.window_height))
}

/// Copies `rgba`, the read-back of the window rectangle `win` (`r, g, b,
/// a` bytes, rows bottom-up as `glReadPixels` returns them), into `out`,
/// the screen rectangle `area` in top-down rows of `0xFFRRGGBB` words,
/// undoing `ScreenRotate`. Pixels of `area` that `win` doesn't show are
/// left as they are.
pub fn readback_to_screen(rgba: &[u8], win: Rect, g: &Geometry, area: Rect, out: &mut [u32]) {
    if win.w <= 0 {
        return;
    }
    for (r, row) in rgba.chunks_exact(win.w as usize * 4).enumerate() {
        let wy = win.y + win.h - 1 - r as i32;
        for (c, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let (sx, sy) = window_to_screen(win.x + c as i32, wy, g);
            let (x, y) = (sx - area.x, sy - area.y);
            if (0..area.w).contains(&x) && (0..area.h).contains(&y) {
                out[(y * area.w + x) as usize] =
                    0xFF00_0000 | u32::from(px[0]) << 16 | u32::from(px[1]) << 8 | u32::from(px[2]);
            }
        }
    }
}

/// Size of the texture holding an `area` of `w x h` pixels: a power of
/// two per side unless the driver has non-power-of-two textures (GLES 1.0
/// and GL 1.4 require them), at most `max` per side (the area is then
/// drawn in tiles).
pub fn texture_size(w: i32, h: i32, npot: bool, max: i32) -> (i32, i32) {
    let side = |n: i32| {
        let n = n.max(1);
        let n = if npot {
            n
        } else {
            (n as u32).next_power_of_two() as i32
        };
        n.min(max.max(1))
    };
    (side(w), side(h))
}

/// The tiles (relative to the area) an `area_w x area_h` area is drawn in
/// with a `tex` texture: one when it fits.
pub fn tiles(area_w: i32, area_h: i32, tex: (i32, i32)) -> impl Iterator<Item = Rect> {
    let (tw, th) = (tex.0.max(1), tex.1.max(1));
    (0..area_h).step_by(th as usize).flat_map(move |y| {
        (0..area_w)
            .step_by(tw as usize)
            .map(move |x| Rect::new(x, y, tw.min(area_w - x), th.min(area_h - y)))
    })
}

/// The texture and buffers of the CPU pass, created when a theme first
/// shows a screen effect.
pub(super) struct EffectPass {
    pub texture: GLuint,
    /// Size of `texture` (grown on demand).
    pub size: (i32, i32),
    /// `GL_MAX_TEXTURE_SIZE`.
    pub max_size: i32,
    /// The read-back, then the texels uploaded when they are converted.
    pub readback: Vec<u8>,
    /// The effect area in screen rows.
    pub screen: Vec<u32>,
}

impl EffectPass {
    /// A texture name with nearest sampling and clamped coordinates; its
    /// texels are allocated by the first frame. Left bound.
    pub fn new(gl: &Gl) -> Self {
        let texture = gl.gen_texture();
        gl.bind_texture(ffi::TEXTURE_2D, texture);
        for (k, v) in [
            (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE),
            (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE),
            (ffi::TEXTURE_MIN_FILTER, ffi::NEAREST),
            (ffi::TEXTURE_MAG_FILTER, ffi::NEAREST),
        ] {
            gl.tex_parameterf(ffi::TEXTURE_2D, k, v as f32);
        }
        Self {
            texture,
            size: (0, 0),
            max_size: gl.get_integer(ffi::MAX_TEXTURE_SIZE).max(64),
            readback: Vec::new(),
            screen: Vec::new(),
        }
    }

    /// Deletes the texture (the buffers go with `self`).
    pub fn delete(self, gl: &Gl) {
        gl.delete_texture(self.texture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::renderer::effects::ScreenEffect;

    fn geometry(rotate: i32) -> Geometry {
        Geometry {
            window_width: 30,
            window_height: 26,
            screen_width: 16,
            screen_height: 12,
            screen_offset_x: 3,
            screen_offset_y: 5,
            screen_rotate: rotate,
        }
    }

    #[test]
    fn readbacks_are_turned_back_into_screen_rows() {
        for rotate in 0..4 {
            let g = geometry(rotate);
            let area = Rect::new(2, 3, 9, 5);
            let win = area_in_window(area, &g);
            // a read-back where each pixel holds its window position
            let mut rgba = Vec::new();
            for r in 0..win.h {
                for c in 0..win.w {
                    let (wx, wy) = (win.x + c, win.y + win.h - 1 - r);
                    rgba.extend_from_slice(&[wx as u8, wy as u8, 7, 255]);
                }
            }
            let mut out = vec![0; (area.w * area.h) as usize];
            readback_to_screen(&rgba, win, &g, area, &mut out);
            for y in 0..area.h {
                for x in 0..area.w {
                    let w = screen_rect_to_window(Rect::new(area.x + x, area.y + y, 1, 1), &g);
                    let expected = 0xFF00_0007 | (w.x as u32) << 16 | (w.y as u32) << 8;
                    assert_eq!(
                        out[(y * area.w + x) as usize],
                        expected,
                        "rotate {rotate}, ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn the_area_is_the_regions_on_the_screen() {
        let g = geometry(0);
        let region = |rect| ScreenEffectRegion {
            rect,
            effect: ScreenEffect::Grayscale { colorize: 0 },
            screen_height: 12,
        };
        let effects = [
            region(Rect::new(-4, 2, 6, 3)),
            region(Rect::new(10, 8, 20, 9)),
        ];
        assert_eq!(effect_area(&effects, &g), Rect::new(0, 2, 16, 10));
        // clipped to the window: a 16x12 screen at (20, 5) in a 30x26 one
        let g = Geometry {
            screen_offset_x: 20,
            ..g
        };
        assert_eq!(
            area_in_window(Rect::new(0, 0, 16, 12), &g),
            Rect::new(20, 5, 10, 12)
        );
    }

    #[test]
    fn textures_are_powers_of_two_within_the_limit() {
        assert_eq!(texture_size(640, 480, false, 4096), (1024, 512));
        assert_eq!(texture_size(640, 480, true, 4096), (640, 480));
        assert_eq!(texture_size(3000, 1, false, 2048), (2048, 1));
        assert_eq!(texture_size(0, 0, false, 2048), (1, 1));
        let t: Vec<Rect> = tiles(5, 3, (4, 2)).collect();
        assert_eq!(
            t,
            [
                Rect::new(0, 0, 4, 2),
                Rect::new(4, 0, 1, 2),
                Rect::new(0, 2, 4, 1),
                Rect::new(4, 2, 1, 1),
            ]
        );
        assert_eq!(tiles(5, 3, (8, 4)).count(), 1);
        assert_eq!(tiles(0, 3, (8, 4)).count(), 0);
    }
}
