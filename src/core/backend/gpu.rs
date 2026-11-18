//! `backend::gpu`: what the GPU backends ([`super::gl`],
//! [`super::gl_legacy`], [`super::vulkan`]) share. Not an ES file: ES
//! issues one draw per `drawTriangleStrips` / `drawLines` call
//! (`Renderer_GL21.cpp`, `Renderer_GLES20.cpp`, `Renderer_GL14.cpp`,
//! `Renderer_GLES10.cpp`); here the whole display list of a frame is known
//! at `swapBuffers` time, so every GPU backend converts its vertices once
//! into ES's 20-byte `Vertex` layout ([`GpuVertex`]) and draws consecutive
//! commands sharing their state with one call ([`build_batches`]).
//!
//! Also here: the texel conversions of the uploads, the gathering of a
//! texture's changed rectangle for a partial upload ([`gather_region`]),
//! and, for the OpenGL backends, `Renderer::init`'s viewport and
//! projection and `setScissor` (bottom-left origin).

#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
use crate::core::renderer::Geometry;
#[cfg(any(feature = "gl", feature = "vulkan"))]
use crate::core::renderer::effects::ScreenEffect;
use crate::core::renderer::{DisplayList, ListCmd, Primitive, Rect, Vertex, same_texture};
#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
use sdl2::{VideoSubsystem, video::SwapInterval};

// ---------------------------------------------------------------------------
// Vertices

/// `Renderer::convertColor`: ES `0xRRGGBBAA` to the bytes `r, g, b, a`
/// that the vertex color attribute reads (`glVertexAttribPointer(..., 4,
/// GL_UNSIGNED_BYTE, GL_TRUE, ...)`, `glColorPointer(4, GL_UNSIGNED_BYTE,
/// ...)`, `R8G8B8A8_UNORM`). ES builds the `0xAABBGGRR` word, which is these
/// bytes on little-endian machines; this is endian-independent.
pub fn convert_color(color: u32) -> [u8; 4] {
    color.to_be_bytes()
}

/// ES's `Renderer::Vertex` as laid out in the vertex buffer or the
/// client-side arrays: position, texture coordinates, color bytes `r, g,
/// b, a`. 20 bytes, no padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVertex {
    pub pos: [f32; 2],
    pub tex: [f32; 2],
    pub col: [u8; 4],
}

/// Byte offsets of the [`GpuVertex`] fields (`&_vertices[0].pos`, `.tex`,
/// `.col` in ES's attribute pointer calls) and its size (`sizeof(Vertex)`,
/// the stride).
pub const VERTEX_STRIDE: usize = std::mem::size_of::<GpuVertex>();
pub const VERTEX_POS: usize = std::mem::offset_of!(GpuVertex, pos);
pub const VERTEX_TEX: usize = std::mem::offset_of!(GpuVertex, tex);
pub const VERTEX_COL: usize = std::mem::offset_of!(GpuVertex, col);

impl From<&Vertex> for GpuVertex {
    fn from(v: &Vertex) -> Self {
        Self {
            pos: [v.pos.x, v.pos.y],
            tex: [v.tex.x, v.tex.y],
            col: convert_color(v.col),
        }
    }
}

/// The bytes of a vertex array, as uploaded.
pub fn vertex_bytes(verts: &[GpuVertex]) -> &[u8] {
    // `Pod` checks at compile time that `GpuVertex` has no padding
    bytemuck::cast_slice(verts)
}

// ---------------------------------------------------------------------------
// Batching

/// One draw call (`glDrawArrays`, `vkCmdDraw`) over `count` vertices from
/// `first`, with the state of `cmds[cmd]` (the first command of the batch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    pub mode: Primitive,
    pub first: usize,
    pub count: usize,
    pub cmd: usize,
}

/// Whether two commands can be drawn by the same draw call.
fn same_state(a: &ListCmd, b: &ListCmd) -> bool {
    a.kind == b.kind
        && a.src == b.src
        && a.dst == b.dst
        && a.clip == b.clip
        && a.smooth == b.smooth
        && same_texture(a.texture.as_ref(), b.texture.as_ref())
}

/// Converts a frame's display list into one vertex array and the batches
/// drawing it. Commands that draw nothing (strips of fewer than 3 vertices,
/// lines of fewer than 2) are skipped; an odd trailing line vertex is
/// dropped, as `GL_LINES` and a line list ignore it. Consecutive strips are
/// joined with degenerate triangles (face culling is never enabled).
pub fn build_batches(list: &DisplayList, verts: &mut Vec<GpuVertex>, batches: &mut Vec<Batch>) {
    verts.clear();
    batches.clear();
    let cmds = list.cmds();
    for (i, (cmd, cmd_verts)) in list.iter().enumerate() {
        let (src, min) = match cmd.kind {
            Primitive::Lines => (&cmd_verts[..cmd_verts.len() & !1], 2),
            Primitive::TriangleStrip => (cmd_verts, 3),
        };
        if src.len() < min {
            continue;
        }
        let merge = batches
            .last()
            .is_some_and(|b| same_state(&cmds[b.cmd], cmd));
        if merge {
            if cmd.kind == Primitive::TriangleStrip {
                // Degenerate triangles joining the strips: repeat the last
                // vertex of the previous strip and the first of this one.
                if let Some(&last) = verts.last() {
                    verts.push(last);
                }
                verts.push(GpuVertex::from(&src[0]));
            }
        } else {
            batches.push(Batch {
                mode: cmd.kind,
                first: verts.len(),
                count: 0,
                cmd: i,
            });
        }
        verts.extend(src.iter().map(GpuVertex::from));
        if let Some(b) = batches.last_mut() {
            b.count = verts.len() - b.first;
        }
    }
}

// ---------------------------------------------------------------------------
// Texels

/// `0xAARRGGBB` texels to `r, g, b, a` bytes (GLES without BGRA uploads).
pub fn argb_to_rgba(texels: &[u32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(texels.len() * 4);
    for &t in texels {
        out.extend_from_slice(&[(t >> 16) as u8, (t >> 8) as u8, t as u8, (t >> 24) as u8]);
    }
}

/// The bytes of `0xAARRGGBB` words in memory order (`b, g, r, a` on
/// little-endian machines).
pub fn words_as_bytes(words: &[u32]) -> &[u8] {
    bytemuck::cast_slice(words)
}

/// The texels of `region` (inside a `width` texels wide image) as one
/// tightly packed array, for a partial upload (`glTexSubImage2D` without
/// `GL_UNPACK_ROW_LENGTH`, which GLES 2.0 and 1.x lack): a slice of
/// `texels` when the region spans whole rows, else the rows copied into
/// `scratch`.
pub fn gather_region<'a, T: Copy>(
    texels: &'a [T],
    width: u32,
    region: Rect,
    scratch: &'a mut Vec<T>,
) -> &'a [T] {
    let (w, x, y) = (width as usize, region.x as usize, region.y as usize);
    let (rw, rh) = (region.w as usize, region.h as usize);
    // the uploads read `rw * rh` texels from the result: a region past the
    // texels is a caller bug, not a shorter upload
    assert!(
        x + rw <= w && texels.len() >= (y + rh) * w,
        "region {region:?} outside {} texels of width {w}",
        texels.len()
    );
    if x == 0 && rw == w {
        return &texels[y * w..(y + rh) * w];
    }
    scratch.clear();
    scratch.reserve(rw * rh);
    for row in texels[y * w..].chunks(w).take(rh) {
        scratch.extend_from_slice(&row[x..x + rw]);
    }
    scratch
}

// ---------------------------------------------------------------------------
// Screen effects (OpenGL 2.1 / ES 2.0 and Vulkan shaders)

/// The `param` uniform of an effect: the software renderer's fixed-point
/// factors (`ScreenEffectRegion::apply`), exact multiples of 1/256.
#[cfg(any(feature = "gl", feature = "vulkan"))]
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

// ---------------------------------------------------------------------------
// OpenGL context

/// `setSwapInterval`. Returns whether the swaps wait for the vertical
/// blank (`VSync` asked for and accepted by the driver).
#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
pub fn set_swap_interval(video: &VideoSubsystem, vsync: bool) -> bool {
    // vsync
    if vsync {
        // SDL_GL_SetSwapInterval(0) for immediate updates (no vsync, default),
        // 1 for updates synchronized with the vertical retrace,
        // or -1 for late swap tearing.
        // SDL_GL_SetSwapInterval returns 0 on success, -1 on error.
        // if vsync is requested, try normal vsync; if that doesn't work, try late swap tearing
        // if that doesn't work, report an error
        if video.gl_set_swap_interval(SwapInterval::VSync).is_err()
            && video
                .gl_set_swap_interval(SwapInterval::LateSwapTearing)
                .is_err()
        {
            log::warn!(
                "Tried to enable vsync, but failed! ({})",
                super::sdl::last_error()
            );
            return false;
        }
        true
    } else {
        let _ = video.gl_set_swap_interval(SwapInterval::Immediate);
        false
    }
}

// ---------------------------------------------------------------------------
// OpenGL geometry (`Renderer::init`, `setViewport`, `setScissor`)

/// `Renderer::init`: the viewport for `ScreenRotate`, in window coordinates
/// (top-left origin).
#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
pub fn viewport(g: &Geometry) -> Rect {
    g.screen_rect_to_window(Rect::new(0, 0, g.screen_width, g.screen_height))
}

/// `setViewport` / `setScissor`: "glViewport starts at the bottom left of
/// the window".
#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
pub fn to_gl_rect(r: Rect, window_height: i32) -> Rect {
    Rect::new(r.x, window_height - r.y - r.h, r.w, r.h)
}

/// `Renderer::init`'s projection, column-major (as `glUniformMatrix4fv` and
/// `glLoadMatrixf` read it): `orthoProjection(0, w, h, 0, -1, 1)` followed
/// by the `ScreenRotate` rotation and translation. Display-list vertices
/// are already in screen space, so this is the whole MVP (ES multiplies it
/// with the model-view matrix that our renderer applied on the CPU).
/// Rotations use exact quarter-turn coefficients where ES's `sinf`/`cosf`
/// leave ~1e-8 residues.
#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
pub fn projection(g: &Geometry) -> [f32; 16] {
    let sx = 2.0 / g.screen_width as f32;
    let sy = 2.0 / g.screen_height as f32;
    // clip.x = a * x + b * y + tx ; clip.y = c * x + d * y + ty
    let (a, b, tx, c, d, ty) = match g.screen_rotate {
        // (sh - y) / sh * 2 - 1, 1 - x / sw * 2
        1 => (0.0, -sy, 1.0, -sx, 0.0, 1.0),
        // (sw - x) / sw * 2 - 1, 1 - (sh - y) / sh * 2
        2 => (-sx, 0.0, 1.0, 0.0, sy, -1.0),
        // y / sh * 2 - 1, 1 - (sw - x) / sw * 2
        3 => (0.0, sy, -1.0, sx, 0.0, -1.0),
        _ => (sx, 0.0, -1.0, 0.0, -sy, 1.0),
    };
    [
        a, c, 0.0, 0.0, //
        b, d, 0.0, 0.0, //
        0.0, 0.0, -1.0, 0.0, //
        tx, ty, 0.0, 1.0,
    ]
}

/// `setScissor` for a command's clip rectangle: the GL scissor box
/// (bottom-left origin), or `None` (scissor test disabled) when it covers
/// the whole screen, ES's empty clip stack (the viewport bounds drawing
/// anyway).
#[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
pub fn scissor(clip: Rect, g: &Geometry) -> Option<Rect> {
    if clip.x <= 0
        && clip.y <= 0
        && clip.x + clip.w >= g.screen_width
        && clip.y + clip.h >= g.screen_height
    {
        return None;
    }
    Some(to_gl_rect(g.screen_rect_to_window(clip), g.window_height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::Vec2;
    use crate::core::renderer::{Blend, DrawCmd, Texture, TextureRef, TextureType};

    fn vert(x: f32, y: f32) -> Vertex {
        Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), 0xFFFF_FFFF)
    }

    fn cmd(kind: Primitive, n: usize, texture: Option<TextureRef>, clip: Rect) -> DrawCmd {
        DrawCmd {
            kind,
            verts: (0..n).map(|i| vert(i as f32, 0.0)).collect(),
            texture,
            tex_version: 0,
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip,
            bounds: clip,
            smooth: false,
        }
    }

    #[test]
    fn color_conversion_matches_es() {
        // ES convertColor: 0xRRGGBBAA -> 0xAABBGGRR, read as bytes on a
        // little-endian machine.
        for c in [0x1122_3344u32, 0xFF00_00FF, 0x0000_0000, 0xFFFF_FFFF] {
            let es = {
                let (r, g, b, a) = (c >> 24, (c >> 16) & 255, (c >> 8) & 255, c & 255);
                (a << 24) | (b << 16) | (g << 8) | r
            };
            assert_eq!(convert_color(c), es.to_le_bytes());
        }
        assert_eq!(convert_color(0x1122_3344), [0x11, 0x22, 0x33, 0x44]);
    }

    #[test]
    fn gpu_vertex_has_es_layout() {
        assert_eq!(VERTEX_STRIDE, 20);
        assert_eq!((VERTEX_POS, VERTEX_TEX, VERTEX_COL), (0, 8, 16));
        let v = GpuVertex::from(&Vertex::new(
            Vec2::new(1.0, 2.0),
            Vec2::new(0.5, 0.25),
            0xAABB_CCDD,
        ));
        let bytes = vertex_bytes(std::slice::from_ref(&v));
        assert_eq!(&bytes[0..4], &1.0f32.to_ne_bytes());
        assert_eq!(&bytes[4..8], &2.0f32.to_ne_bytes());
        assert_eq!(&bytes[8..12], &0.5f32.to_ne_bytes());
        assert_eq!(&bytes[12..16], &0.25f32.to_ne_bytes());
        assert_eq!(&bytes[16..20], &[0xAA, 0xBB, 0xCC, 0xDD]);
    }

    #[test]
    fn consecutive_compatible_strips_share_one_draw() {
        let clip = Rect::new(0, 0, 640, 480);
        let tex = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let cmds = vec![
            cmd(Primitive::TriangleStrip, 4, Some(tex.clone()), clip),
            cmd(Primitive::TriangleStrip, 4, Some(tex.clone()), clip),
            cmd(Primitive::TriangleStrip, 4, Some(tex), clip),
        ];
        let (mut verts, mut batches) = (Vec::new(), Vec::new());
        build_batches(&DisplayList::from_cmds(&cmds), &mut verts, &mut batches);
        assert_eq!(batches.len(), 1);
        // 4 + (2 + 4) + (2 + 4)
        assert_eq!(batches[0].count, 16);
        assert_eq!(verts.len(), 16);
        // Degenerate join: last of the first strip, first of the second.
        assert_eq!(verts[4], verts[3]);
        assert_eq!(verts[5], verts[6]);
    }

    #[test]
    fn state_changes_split_batches() {
        let clip = Rect::new(0, 0, 640, 480);
        let a = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let b = Texture::new(TextureType::Alpha, false, false, 1, 1, None);
        let mut blended = cmd(Primitive::TriangleStrip, 4, None, clip);
        blended.dst = Blend::One;
        let cmds = vec![
            cmd(Primitive::TriangleStrip, 4, Some(a.clone()), clip),
            cmd(Primitive::TriangleStrip, 4, Some(b), clip),
            cmd(Primitive::TriangleStrip, 4, Some(a), clip),
            cmd(Primitive::TriangleStrip, 4, None, clip),
            blended,
            cmd(Primitive::TriangleStrip, 4, None, Rect::new(0, 0, 10, 10)),
            cmd(Primitive::Lines, 4, None, Rect::new(0, 0, 10, 10)),
        ];
        let (mut verts, mut batches) = (Vec::new(), Vec::new());
        build_batches(&DisplayList::from_cmds(&cmds), &mut verts, &mut batches);
        assert_eq!(batches.len(), 7);
        assert_eq!(
            batches.iter().map(|b| b.cmd).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6]
        );
        assert_eq!(batches[6].mode, Primitive::Lines);
        assert_eq!(verts.len(), 28);
    }

    #[test]
    fn lines_concatenate_and_drop_odd_vertices() {
        let clip = Rect::new(0, 0, 640, 480);
        let cmds = vec![
            cmd(Primitive::Lines, 3, None, clip),
            cmd(Primitive::Lines, 2, None, clip),
            cmd(Primitive::TriangleStrip, 2, None, clip),
            cmd(Primitive::Lines, 1, None, clip),
        ];
        let (mut verts, mut batches) = (Vec::new(), Vec::new());
        build_batches(&DisplayList::from_cmds(&cmds), &mut verts, &mut batches);
        assert_eq!(
            batches,
            [Batch {
                mode: Primitive::Lines,
                first: 0,
                count: 4,
                cmd: 0
            }]
        );
    }

    #[test]
    fn argb_words_convert_to_rgba_bytes() {
        let mut out = vec![9; 3];
        argb_to_rgba(&[0x8011_2233, 0xFF00_00FF], &mut out);
        assert_eq!(out, [0x11, 0x22, 0x33, 0x80, 0, 0, 0xFF, 0xFF]);
        assert_eq!(
            words_as_bytes(&[0x8011_2233u32]),
            0x8011_2233u32.to_ne_bytes()
        );
    }

    #[test]
    fn regions_gather_like_a_row_by_row_copy() {
        // 5 x 4 texels numbered row by row
        let texels: Vec<u16> = (0..20).collect();
        let mut scratch = vec![99];
        let reference = |r: Rect| -> Vec<u16> {
            let mut out = Vec::new();
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    out.push((y * 5 + x) as u16);
                }
            }
            out
        };
        for r in [
            Rect::new(0, 0, 5, 4),
            Rect::new(0, 1, 5, 2),
            Rect::new(1, 1, 3, 2),
            Rect::new(4, 3, 1, 1),
            Rect::new(0, 2, 2, 2),
        ] {
            assert_eq!(
                gather_region(&texels, 5, r, &mut scratch),
                reference(r),
                "{r:?}"
            );
        }
        // whole rows borrow the texels, nothing is copied
        scratch.clear();
        let rows = gather_region(&texels, 5, Rect::new(0, 1, 5, 2), &mut scratch);
        assert_eq!(rows.as_ptr(), texels[5..].as_ptr());
    }

    /// A region past the texels panics instead of returning fewer texels
    /// than the upload reads (S6 of the unsafe review).
    #[test]
    fn gather_region_rejects_a_region_past_the_texels() {
        let texels = [0u8; 20];
        for r in [Rect::new(1, 2, 3, 3), Rect::new(3, 0, 3, 1)] {
            let result =
                std::panic::catch_unwind(|| gather_region(&texels, 5, r, &mut Vec::new()).len());
            assert!(result.is_err(), "{r:?}");
        }
    }

    #[cfg(any(feature = "gl", feature = "gl14", feature = "gles1"))]
    mod gl_geometry {
        use super::super::*;
        use crate::test_support::geometry;

        #[test]
        fn viewport_matches_renderer_init() {
            assert_eq!(viewport(&geometry(0)), Rect::new(10, 20, 640, 480));
            assert_eq!(
                viewport(&geometry(1)),
                Rect::new(1000 - 20 - 480, 10, 480, 640)
            );
            assert_eq!(
                viewport(&geometry(2)),
                Rect::new(1000 - 10 - 640, 800 - 20 - 480, 640, 480)
            );
            assert_eq!(
                viewport(&geometry(3)),
                Rect::new(20, 800 - 10 - 640, 480, 640)
            );
            for r in 0..4 {
                let g = geometry(r);
                let full = Rect::new(0, 0, g.screen_width, g.screen_height);
                assert_eq!(viewport(&g), g.screen_rect_to_window(full));
            }
            assert_eq!(
                to_gl_rect(Rect::new(10, 20, 640, 480), 800),
                Rect::new(10, 300, 640, 480)
            );
        }

        /// Screen point -> window point (top-left origin) through the MVP
        /// and the viewport, as the GPU does.
        fn through_gpu(g: &Geometry, x: f32, y: f32) -> (f32, f32) {
            let m = projection(g);
            let cx = m[0] * x + m[4] * y + m[12];
            let cy = m[1] * x + m[5] * y + m[13];
            let vp = viewport(g);
            (
                vp.x as f32 + (cx + 1.0) / 2.0 * vp.w as f32,
                vp.y as f32 + (1.0 - cy) / 2.0 * vp.h as f32,
            )
        }

        #[test]
        fn projection_places_pixels_like_the_clip_transform() {
            for r in 0..4 {
                let g = geometry(r);
                for &(x, y) in &[(0, 0), (639, 0), (0, 479), (639, 479), (100, 200)] {
                    let w = g.screen_rect_to_window(Rect::new(x, y, 1, 1));
                    let (wx, wy) = through_gpu(&g, x as f32 + 0.5, y as f32 + 0.5);
                    assert!(
                        (wx - (w.x as f32 + 0.5)).abs() < 1e-3
                            && (wy - (w.y as f32 + 0.5)).abs() < 1e-3,
                        "rotate {r}: ({x},{y}) -> ({wx},{wy}), expected {w:?}"
                    );
                }
            }
        }

        #[test]
        fn projection_matches_es_matrix_for_rotation_0() {
            // orthoProjection(0, w, h, 0, -1, 1)
            let m = projection(&geometry(0));
            assert_eq!(m[0], 2.0 / 640.0);
            assert_eq!(m[5], -2.0 / 480.0);
            assert_eq!(m[10], -1.0);
            assert_eq!((m[12], m[13], m[14], m[15]), (-1.0, 1.0, 0.0, 1.0));
        }

        #[test]
        fn scissor_follows_set_scissor_for_every_rotation() {
            let g = geometry(0);
            assert_eq!(scissor(Rect::new(0, 0, 640, 480), &g), None);
            // window y = 20 + 40 = 60 -> GL y = 800 - 60 - 50
            assert_eq!(
                scissor(Rect::new(30, 40, 100, 50), &g),
                Some(Rect::new(40, 690, 100, 50))
            );
            for r in 1..4 {
                let g = geometry(r);
                assert_eq!(scissor(Rect::new(0, 0, 640, 480), &g), None);
                let w = g.screen_rect_to_window(Rect::new(30, 40, 100, 50));
                let (ww, wh) = if r == 2 { (100, 50) } else { (50, 100) };
                assert_eq!(
                    scissor(Rect::new(30, 40, 100, 50), &g),
                    Some(Rect::new(w.x, 800 - w.y - w.h, ww, wh)),
                    "rotate {r}"
                );
            }
        }
    }
}
