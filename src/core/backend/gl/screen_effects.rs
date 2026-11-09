//! Batocera's theme shaders on the OpenGL 2.1 / GLES 2.0 backend (not an
//! ES file): the pointwise `screenshader` effects (`grayscale`,
//! `negative`, `scanlines`) and the read-back of the frame on display for
//! the menu background (`fadeShader`), with the results of the software
//! renderer's [`effects`](crate::core::renderer::effects) (see
//! `docs/porting/batocera-theme-rendering.md`).
//!
//! Effects run after the frame's display list is drawn, region by region
//! in their order, as the software renderer folds them into its present:
//! the region's pixels are copied into a texture (`glCopyTexSubImage2D`)
//! and drawn back through the effect's fragment shader, which computes in
//! the software renderer's fixed point. Nothing is created before a theme
//! shows a screen effect, and the programs and the copy texture are
//! deleted when the effects are gone.

#![allow(unsafe_code)]

use glow::HasContext;

use super::super::gpu::{GpuVertex, convert_color, to_gl_rect, vertex_bytes};
use super::super::sdl::{screen_rect_to_window, window_to_screen};
use super::build_program;
use crate::core::renderer::effects::{ScreenEffect, ScreenEffectRegion};
use crate::core::renderer::{Geometry, Rect};

/// Texels as the integers `0..=255` the software renderer computes with.
/// The fixed-point weights are written as `k / 65536` (exact binary
/// fractions): with 32-bit floats (`highp`, see `FRAGMENT_HEADER`) every
/// product and sum below is exact, so the output equals the software
/// renderer's. Every intermediate value stays within a few hundred: a
/// driver computing some operations at 16 bits anyway (NVIDIA's GLES)
/// is then off by one unit at most, where large integers overflowed. `saturate` is Batocera's saturation mix
/// `mix(gray, rgb, s)` (weights `0.34, 0.55, 0.11`) in the software
/// renderer's 16-bit and 8-bit fixed point, `s` the saturation in 1/256
/// steps. The uniforms hold exact factors (multiples of 1/256): no
/// division is left to the GPU.
const TEXEL: &str = "\
#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp sampler2D;   \n\
#endif\n\
uniform   sampler2D u_tex;   \n\
uniform   vec4      u_param; \n\
varying   vec2      v_tex;   \n\
vec3 texel()                                                      \n\
{                                                                 \n\
    return floor(texture2D(u_tex, v_tex).rgb * 255.0 + 0.5);      \n\
}                                                                 \n\
vec3 saturate(vec3 c, float s)                                    \n\
{                                                                 \n\
    float gray = floor(dot(c, vec3(0.339996337890625, 0.5500030517578125, 0.1100006103515625)) + 0.5); \n\
    return clamp(gray + floor((c - gray) * s), 0.0, 255.0); \n\
}                                                                 \n";

/// `grayscale.glsl`: the luma (`0.299, 0.587, 0.114` in 16-bit fixed
/// point, rounded), times `u_param.rgb` (1, or `(colorize + 1) / 256`).
const FRAGMENT_GRAYSCALE: &str = "\
void main(void)                                                   \n\
{                                                                 \n\
    float g = floor(dot(texel(), vec3(0.2989959716796875, 0.587005615234375, 0.1139984130859375)) + 0.5); \n\
    gl_FragColor = vec4(floor(g * u_param.rgb) / 255.0, 1.0); \n\
}                                                                 \n";

/// `negative.glsl`: `255 - rgb`, then the saturation mix (`u_param.x`;
/// 1 leaves it out).
const FRAGMENT_NEGATIVE: &str = "\
void main(void)                                                   \n\
{                                                                 \n\
    vec3 c = 255.0 - texel();                                     \n\
    if (u_param.x != 1.0) c = saturate(c, u_param.x);             \n\
    gl_FragColor = vec4(c / 255.0, 1.0);                          \n\
}                                                                 \n";

/// `scanlines.glsl`: every other screen row (counted from the bottom of
/// the screen; `u_row` gives it from the window position) at half
/// brightness, then the saturation mix (`u_param.x`).
const FRAGMENT_SCANLINES: &str = "\
uniform   vec3      u_row;   \n\
void main(void)                                                   \n\
{                                                                 \n\
    vec3 c = texel();                                             \n\
    float row = dot(floor(gl_FragCoord.xy), u_row.xy) + u_row.z;  \n\
    if (mod(row, 2.0) < 0.5) c = floor(c * 0.5);                  \n\
    if (u_param.x != 1.0) c = saturate(c, u_param.x);             \n\
    gl_FragColor = vec4(c / 255.0, 1.0);                          \n\
}                                                                 \n";

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// Which program draws an effect.
fn program_index(effect: &ScreenEffect) -> usize {
    match effect {
        ScreenEffect::Grayscale { .. } => 0,
        ScreenEffect::Negative { .. } => 1,
        ScreenEffect::Scanlines { .. } => 2,
    }
}

/// The `u_param` uniform of an effect: the software renderer's fixed-point
/// factors (`ScreenEffectRegion::apply`).
pub fn effect_param(effect: &ScreenEffect) -> [f32; 4] {
    match *effect {
        ScreenEffect::Grayscale { colorize } => {
            if colorize == 0 {
                [1.0, 1.0, 1.0, 0.0]
            } else {
                let k = |s: u32| (((colorize >> s) & 0xFF) + 1) as f32 / 256.0;
                [k(24), k(16), k(8), 0.0]
            }
        }
        ScreenEffect::Negative { saturation } | ScreenEffect::Scanlines { saturation } => {
            [(saturation * 256.0) as i32 as f32 / 256.0, 0.0, 0.0, 0.0]
        }
    }
}

/// The `u_row` uniform: `dot(floor(gl_FragCoord.xy), u_row.xy) + u_row.z`
/// (GL's bottom-left window origin) is the screen row of the fragment
/// counted from the bottom of the screen, whatever the `ScreenRotate`, the
/// parity the software renderer's `scanlines` uses.
pub fn scanline_row(g: &Geometry) -> [f32; 3] {
    // window_to_screen is affine: three points give its coefficients
    let row = |gx: i32, gy: i32| {
        let (_, sy) = window_to_screen(gx, g.window_height - 1 - gy, g);
        g.screen_height - 1 - sy
    };
    let k0 = row(0, 0);
    [(row(1, 0) - k0) as f32, (row(0, 1) - k0) as f32, k0 as f32]
}

/// The window rectangle of an effect region, in GL coordinates
/// (bottom-left origin), clipped to the screen then to the window.
pub fn region_gl_rect(region: Rect, g: &Geometry) -> Rect {
    // clipped to the screen first, as the software renderer does: a region
    // crossing the screen edge must not reach the window border around it
    let screen = Rect::new(0, 0, g.screen_width, g.screen_height);
    let window = Rect::new(0, 0, g.window_width, g.window_height);
    let r = screen_rect_to_window(region.intersect(&screen), g).intersect(&window);
    to_gl_rect(r, g.window_height)
}

/// Turns a bottom-up `r, g, b, a` read-back of the viewport `vp` (window
/// coordinates, top-left origin) into the screen's `0xFFRRGGBB` pixels in
/// top-down rows, undoing `ScreenRotate`.
pub fn readback_to_screen(rgba: &[u8], vp: Rect, g: &Geometry) -> Vec<u32> {
    let (sw, sh) = (g.screen_width.max(0), g.screen_height.max(0));
    let mut out = vec![0xFF00_0000u32; (sw * sh) as usize];
    if vp.w <= 0 {
        return out;
    }
    for (r, row) in rgba.chunks_exact(vp.w as usize * 4).enumerate() {
        let wy = vp.y + vp.h - 1 - r as i32;
        for (c, px) in row.as_chunks::<4>().0.iter().enumerate() {
            let (sx, sy) = window_to_screen(vp.x + c as i32, wy, g);
            if (0..sw).contains(&sx) && (0..sh).contains(&sy) {
                out[(sy * sw + sx) as usize] =
                    0xFF00_0000 | u32::from(px[0]) << 16 | u32::from(px[1]) << 8 | u32::from(px[2]);
            }
        }
    }
    out
}

/// The quad drawing the copy of `r` (GL window pixels) back over it, the
/// copy texture being `copy` texels large (texel `(0, 0)` at the bottom-left
/// pixel of `r`).
fn quad(r: Rect, copy: (i32, i32)) -> [GpuVertex; 4] {
    let (tw, th) = (r.w as f32 / copy.0 as f32, r.h as f32 / copy.1 as f32);
    let (x0, y0) = (r.x as f32, r.y as f32);
    let (x1, y1) = ((r.x + r.w) as f32, (r.y + r.h) as f32);
    let col = convert_color(0xFFFF_FFFF);
    let v = |x, y, u, t| GpuVertex {
        pos: [x, y],
        tex: [u, t],
        col,
    };
    [
        v(x0, y0, 0.0, 0.0),
        v(x0, y1, 0.0, th),
        v(x1, y0, tw, 0.0),
        v(x1, y1, tw, th),
    ]
}

// ---------------------------------------------------------------------------
// GL objects

/// The programs and the copy texture of the screen effects, created when a
/// theme first shows one.
pub(super) struct EffectPass {
    /// Grayscale, negative, scanlines.
    programs: [glow::Program; 3],
    params: [Option<glow::UniformLocation>; 3],
    copy: glow::Texture,
    /// Size of `copy` (grown on demand).
    copy_size: (i32, i32),
}

impl EffectPass {
    /// Compiles the effect programs: ES's vertex shader with a projection
    /// mapping GL window pixels (bottom-left origin) to clip space.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn new(gl: &glow::Context, g: &Geometry) -> Result<Self, String> {
        let (sx, sy) = (2.0 / g.window_width as f32, 2.0 / g.window_height as f32);
        #[rustfmt::skip]
        let mvp = [
            sx, 0.0, 0.0, 0.0,
            0.0, sy, 0.0, 0.0,
            0.0, 0.0, -1.0, 0.0,
            -1.0, -1.0, 0.0, 1.0,
        ];
        let sources = [
            format!("{TEXEL}{FRAGMENT_GRAYSCALE}"),
            format!("{TEXEL}{FRAGMENT_NEGATIVE}"),
            format!("{TEXEL}{FRAGMENT_SCANLINES}"),
        ];
        // SAFETY: (whole body) the caller guarantees a current context.
        unsafe {
            let mut programs = Vec::with_capacity(3);
            let mut failed = None;
            for src in &sources {
                match build_program(gl, src, &mvp) {
                    Ok(p) => programs.push(p),
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            let copy = match failed {
                Some(e) => Err(e),
                None => gl.create_texture(),
            };
            let copy = match copy {
                Ok(t) => t,
                Err(e) => {
                    for p in programs {
                        gl.delete_program(p);
                    }
                    return Err(e);
                }
            };
            let programs: [glow::Program; 3] = [programs[0], programs[1], programs[2]];
            let params = programs.map(|p| gl.get_uniform_location(p, "u_param"));
            if let Some(row) = gl.get_uniform_location(programs[2], "u_row") {
                gl.use_program(Some(programs[2]));
                gl.uniform_3_f32_slice(Some(&row), &scanline_row(g));
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(copy));
            for (k, v) in [
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            Ok(Self {
                programs,
                params,
                copy,
                copy_size: (0, 0),
            })
        }
    }

    /// Applies `effects`, in order, to the back buffer holding the frame
    /// drawn for `g`. Leaves the copy texture and an effect program bound,
    /// the scissor test disabled and the viewport on the whole window: the
    /// caller resets its state cache and viewport.
    ///
    /// # Safety
    /// The GL context must be current, with the backend's vertex buffer and
    /// attribute pointers bound.
    pub unsafe fn apply(
        &mut self,
        gl: &glow::Context,
        effects: &[ScreenEffectRegion],
        g: &Geometry,
    ) {
        // SAFETY: (whole body) the caller guarantees a current context.
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.viewport(0, 0, g.window_width, g.window_height);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.copy));
            for e in effects {
                let r = region_gl_rect(e.rect, g);
                if r.is_empty() {
                    continue;
                }
                if r.w > self.copy_size.0 || r.h > self.copy_size.1 {
                    let size = (r.w.max(self.copy_size.0), r.h.max(self.copy_size.1));
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGB as i32,
                        size.0,
                        size.1,
                        0,
                        glow::RGB,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(None),
                    );
                    self.copy_size = size;
                }
                gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, r.x, r.y, r.w, r.h);
                let i = program_index(&e.effect);
                gl.use_program(Some(self.programs[i]));
                gl.uniform_4_f32_slice(self.params[i].as_ref(), &effect_param(&e.effect));
                let verts = quad(r, self.copy_size);
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    vertex_bytes(&verts),
                    glow::STREAM_DRAW,
                );
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.enable(glow::BLEND);
        }
    }

    /// Deletes the GL objects.
    ///
    /// # Safety
    /// The GL context that created them must be current.
    pub unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: as the caller guarantees.
        unsafe {
            for p in self.programs {
                gl.delete_program(p);
            }
            gl.delete_texture(self.copy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn scanline_rows_follow_the_screen_for_every_rotation() {
        for rotate in 0..4 {
            let g = geometry(rotate);
            let k = scanline_row(&g);
            for sy in 0..g.screen_height {
                for sx in 0..g.screen_width {
                    let w = screen_rect_to_window(Rect::new(sx, sy, 1, 1), &g);
                    let (gx, gy) = (w.x, g.window_height - 1 - w.y);
                    let row = k[0] * gx as f32 + k[1] * gy as f32 + k[2];
                    assert_eq!(
                        row as i32,
                        g.screen_height - 1 - sy,
                        "rotate {rotate}, ({sx}, {sy})"
                    );
                }
            }
        }
    }

    #[test]
    fn readback_is_turned_back_into_the_screen() {
        for rotate in 0..4 {
            let g = geometry(rotate);
            let vp = super::super::super::gpu::viewport(&g);
            // a read-back where each pixel holds its window position
            let mut rgba = Vec::new();
            for r in 0..vp.h {
                for c in 0..vp.w {
                    let (wx, wy) = (vp.x + c, vp.y + vp.h - 1 - r);
                    rgba.extend_from_slice(&[wx as u8, wy as u8, 7, 255]);
                }
            }
            let screen = readback_to_screen(&rgba, vp, &g);
            for sy in 0..g.screen_height {
                for sx in 0..g.screen_width {
                    let w = screen_rect_to_window(Rect::new(sx, sy, 1, 1), &g);
                    let expected = 0xFF00_0007 | (w.x as u32) << 16 | (w.y as u32) << 8;
                    assert_eq!(
                        screen[(sy * g.screen_width + sx) as usize],
                        expected,
                        "rotate {rotate}, ({sx}, {sy})"
                    );
                }
            }
        }
    }

    #[test]
    fn regions_are_placed_in_gl_window_coordinates() {
        let g = geometry(0);
        // screen (2, 1) 4x3 -> window (5, 6) -> GL y = 26 - 6 - 3
        assert_eq!(
            region_gl_rect(Rect::new(2, 1, 4, 3), &g),
            Rect::new(5, 17, 4, 3)
        );
        let g = geometry(1);
        let w = screen_rect_to_window(Rect::new(2, 1, 4, 3), &g);
        assert_eq!(
            region_gl_rect(Rect::new(2, 1, 4, 3), &g),
            Rect::new(w.x, 26 - w.y - w.h, 3, 4)
        );
        // clipped to the screen, so the window border stays untouched:
        // screen (0, 0) 2x1 -> window (3, 5) -> GL y = 26 - 5 - 1
        let g = geometry(0);
        assert_eq!(
            region_gl_rect(Rect::new(-10, 0, 12, 1), &g),
            Rect::new(3, 20, 2, 1)
        );
        // and to the window when the screen is larger than it
        let g = Geometry {
            screen_offset_x: -4,
            ..geometry(0)
        };
        assert_eq!(
            region_gl_rect(Rect::new(0, 0, 6, 1), &g),
            Rect::new(0, 20, 2, 1)
        );
    }

    // -----------------------------------------------------------------------
    // Through a real context (SDL's `offscreen` driver, EGL), compared with
    // the software renderer; skipped without one.

    use super::super::{GlBackend, setup_window};
    use crate::core::backend::RendererKind;
    use crate::core::backend::sdl::SdlDisplay;
    use crate::core::backend::sdl::tests::{SDL_LOCK, test_config};
    use crate::core::math::Vec2;
    use crate::core::renderer::software::{SoftwareBackend, Surface};
    use crate::core::renderer::{
        Backend, Blend, DisplayList, DrawCmd, Primitive, Swap, Texture, TextureRef, TextureType,
        Vertex,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    const SW: i32 = 64;
    const SH: i32 = 48;

    /// Keeps the last frame presented (with the screen effects applied).
    struct Keep(Rc<RefCell<Vec<u32>>>);

    impl Surface for Keep {
        fn present(&mut self, frame: &[u32], _: i32, _: i32, _: Rect) {
            *self.0.borrow_mut() = frame.to_vec();
        }
    }

    fn rect(corners: [f32; 4], col: u32, tex: Option<&TextureRef>) -> DrawCmd {
        let [x0, y0, x1, y1] = corners;
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                Vertex::new(Vec2::new(x0, y0), Vec2::new(0.0, 0.0), col),
                Vertex::new(Vec2::new(x0, y1), Vec2::new(0.0, 1.0), col),
                Vertex::new(Vec2::new(x1, y0), Vec2::new(1.0, 0.0), col),
                Vertex::new(Vec2::new(x1, y1), Vec2::new(1.0, 1.0), col),
            ],
            texture: tex.cloned(),
            tex_version: 0,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, SW, SH),
            bounds: Rect::new(0, 0, SW, SH),
            smooth: false,
        }
    }

    /// Flat colors and a nearest-sampled image: exact on both renderers.
    fn scene(image: &TextureRef) -> Vec<DrawCmd> {
        vec![
            rect([0.0, 0.0, 64.0, 48.0], 0x3060_90FF, None),
            rect([4.0, 4.0, 36.0, 28.0], 0xE0B0_10FF, None),
            rect([30.0, 10.0, 62.0, 42.0], 0xFFFF_FFFF, Some(image)),
            rect([8.0, 30.0, 40.0, 46.0], 0x20F0_60FF, None),
        ]
    }

    fn effects() -> Vec<ScreenEffectRegion> {
        let region = |rect, effect| ScreenEffectRegion {
            rect,
            effect,
            screen_height: SH,
        };
        vec![
            region(
                Rect::new(2, 2, 30, 20),
                ScreenEffect::Grayscale {
                    colorize: 0xFFA0_40FF,
                },
            ),
            region(
                Rect::new(20, 14, 40, 30),
                ScreenEffect::Negative { saturation: 0.6 },
            ),
            region(
                Rect::new(0, 25, 64, 23),
                ScreenEffect::Scanlines { saturation: 1.3 },
            ),
            region(
                Rect::new(40, 0, 24, 12),
                ScreenEffect::Grayscale { colorize: 0 },
            ),
            region(
                Rect::new(44, 30, 10, 10),
                ScreenEffect::Scanlines { saturation: 1.0 },
            ),
        ]
    }

    fn open(rotate: i32) -> Option<GlBackend> {
        // SDL_Quit (previous iteration) clears the hints.
        sdl2::hint::set_with_priority("SDL_VIDEODRIVER", "offscreen", &sdl2::hint::Hint::Override);
        let mut config = test_config(RendererKind::OpenGl);
        config.windowed = true;
        config.vsync = false;
        let (ww, wh) = (72, 56);
        (config.window_width, config.window_height) =
            if rotate % 2 == 0 { (ww, wh) } else { (wh, ww) };
        config.screen_width = SW;
        config.screen_height = SH;
        config.screen_offset_x = 3;
        config.screen_offset_y = 5;
        config.screen_rotate = rotate;
        let display = match SdlDisplay::open(&config, true, setup_window) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skipped: no offscreen SDL display ({e})");
                return None;
            }
        };
        match GlBackend::new(display, false) {
            Ok(b) => {
                // SAFETY: the backend's context is current.
                let renderer = unsafe { b.gl.get_parameter_string(glow::RENDERER) };
                eprintln!("offscreen GL: {renderer}, rotate {rotate}");
                Some(b)
            }
            Err(e) => {
                eprintln!("skipped: no offscreen GL context ({e})");
                None
            }
        }
    }

    /// The largest channel difference between the GL back buffer and a
    /// software frame, over every window pixel (black outside the screen).
    fn difference(backend: &GlBackend, frame: &[u32]) -> u8 {
        let g = backend.display.geometry;
        let px = backend.read_pixels();
        let mut worst = 0;
        for wy in 0..g.window_height {
            for wx in 0..g.window_width {
                let i = (((g.window_height - 1 - wy) * g.window_width + wx) * 4) as usize;
                let (sx, sy) = window_to_screen(wx, wy, &g);
                let c = if (0..SW).contains(&sx) && (0..SH).contains(&sy) {
                    frame[(sy * SW + sx) as usize]
                } else {
                    0
                };
                let expected = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                for k in 0..3 {
                    worst = worst.max(px[i + k].abs_diff(expected[k]));
                }
            }
        }
        worst
    }

    #[test]
    fn effects_and_capture_match_the_software_renderer() {
        // the window icon is read through ResourceManager (global state)
        let _lock = crate::core::test_lock::lock();
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let image = Texture::new(
            TextureType::Rgba,
            false,
            false,
            2,
            2,
            Some(&[
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 255, 128,
            ]),
        );
        let cmds = scene(&image);
        let list = DisplayList::from_cmds(&cmds);
        let effects = effects();
        let presented = Rc::new(RefCell::new(Vec::new()));
        let mut sw = SoftwareBackend::new(SW, SH, Box::new(Keep(presented.clone())));
        sw.set_screen_effects(&effects);
        sw.render(&cmds, true);
        let clean = sw.frame().to_vec();
        let with_effects = presented.borrow().clone();
        assert_ne!(clean, with_effects);

        for rotate in 0..4 {
            let Some(mut gl) = open(rotate) else {
                return;
            };
            // effects: applied after the list, every region in order
            gl.set_screen_effects(&effects);
            gl.draw(&list);
            gl.apply_screen_effects();
            assert!(gl.effect_pass.is_some(), "rotate {rotate}");
            // exact with 32-bit fragment arithmetic (Mesa, desktop GL);
            // NVIDIA's GLES driver rounds some products at a lower
            // precision despite `highp`: 1 unit at most
            let diff = difference(&gl, &with_effects);
            eprintln!("effects, rotate {rotate}: max channel difference {diff}");
            assert!(diff <= 1, "effects, rotate {rotate}: {diff}");

            // the frame on display, read back without its effects
            gl.render_list(&list, &DisplayList::new(), true);
            assert_eq!(gl.last_swap(), Swap::Presented);
            let mut captured = None;
            assert!(gl.capture_shown(&list, &mut |f, w, h| {
                captured = Some((f.to_vec(), w, h));
            }));
            assert!(
                captured == Some((clean.clone(), SW, SH)),
                "capture, rotate {rotate}"
            );

            // unchanged frames are still skipped; changed effects are not
            gl.render_list(&list, &list, false);
            assert_eq!(gl.last_swap(), Swap::Unchanged);
            gl.set_screen_effects(&effects[..1]);
            gl.render_list(&list, &list, false);
            assert_eq!(gl.last_swap(), Swap::Presented);
            gl.render_list(&list, &list, false);
            assert_eq!(gl.last_swap(), Swap::Unchanged);
            // without effects their GL objects are gone
            gl.set_screen_effects(&[]);
            assert!(gl.effect_pass.is_none());
            gl.render_list(&list, &list, false);
            assert_eq!(gl.last_swap(), Swap::Presented);
            gl.draw(&list);
            assert_eq!(difference(&gl, &clean), 0, "clean, rotate {rotate}");
            // SAFETY: the backend's context is current.
            assert_eq!(unsafe { gl.gl.get_error() }, glow::NO_ERROR);
        }
    }

    #[test]
    fn copies_are_drawn_back_texel_for_pixel() {
        let q = quad(Rect::new(10, 20, 30, 40), (60, 50));
        assert_eq!(q[0].pos, [10.0, 20.0]);
        assert_eq!(q[3].pos, [40.0, 60.0]);
        assert_eq!(q[0].tex, [0.0, 0.0]);
        assert_eq!(q[3].tex, [0.5, 0.8]);
        // pixel centers sample texel centers
        let u = |x: f32| (x - 10.0) / 30.0 * q[3].tex[0] * 60.0;
        assert_eq!(u(10.5), 0.5);
        assert_eq!(u(39.5), 29.5);
    }

    #[test]
    fn parameters_match_the_software_fixed_point() {
        assert_eq!(
            effect_param(&ScreenEffect::Grayscale { colorize: 0 }),
            [1.0, 1.0, 1.0, 0.0]
        );
        assert_eq!(
            effect_param(&ScreenEffect::Grayscale {
                colorize: 0xFF7F_00FF
            }),
            [1.0, 0.5, 1.0 / 256.0, 0.0]
        );
        assert_eq!(
            effect_param(&ScreenEffect::Negative { saturation: 1.0 })[0],
            1.0
        );
        assert_eq!(
            effect_param(&ScreenEffect::Scanlines { saturation: 0.3 })[0],
            76.0 / 256.0
        );
    }
}
