//! `backend::gl_legacy`: fixed-function OpenGL 1.4 / OpenGL ES 1.0
//! renderer backend. Not an ES file: it ports `Renderer_GL14.cpp` (feature
//! `gl14`) and `Renderer_GLES10.cpp` (feature `gles1`), which are the same
//! code apart from the context profile and version they request, plus the
//! projection and viewport set up by `Renderer::init` (`Renderer.cpp`).
//!
//! ES chooses one renderer at compile time (`USE_OPENGL_14` for "Desktop
//! OpenGL" without `USE_GL21`, `USE_OPENGLES_10` for "Embedded OpenGL" with
//! `USE_GLES1`). Here `gles1` selects GLES 1.0 and `gl14` desktop GL 1.4;
//! when both features are enabled GLES 1.0 wins, as `gles` wins over `gl`
//! in [`super::gl`].
//!
//! Drawing is ES's: `GL_TEXTURE_2D` always enabled with the default
//! `GL_MODULATE` texture environment, a 1x1 white texture bound for
//! untextured draws, client-side vertex / texture coordinate / color arrays
//! over ES's 20-byte `Vertex` layout, `glBlendFunc`, `glDrawArrays`. The
//! display list's vertices are already in screen space (the renderer applies
//! the model-view matrix on the CPU), so the model-view matrix is the
//! identity and the projection is `Renderer::init`'s.
//!
//! As in [`super::gl`], the whole frame is known at `swapBuffers` time:
//! vertices are converted once into one client-side array, consecutive
//! commands sharing state become one `glDrawArrays`, and texture, blend and
//! scissor state is only changed when it differs. Textures are uploaded
//! lazily and re-uploaded when [`Texture::version`] changed; dropping a
//! [`Texture`] queues its GL name for deletion at the next frame.

mod ffi;

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use log::{error, info, warn};
use sdl2::VideoSubsystem;
use sdl2::video::{GLContext, GLProfile, SwapInterval};

use self::ffi::{GLenum, GLuint, Gl};
use super::sdl::{SdlDisplay, screen_rect_to_window};
use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, Geometry, GpuHandle, ListCmd, Pixels, Primitive, Rect,
    Swap, Texture, TextureType, Vertex, same_texture,
};

/// Whether this build drives an OpenGL ES 1.0 context (`USE_OPENGLES_10`)
/// rather than desktop OpenGL 1.4 (`USE_OPENGL_14`).
pub const GLES: bool = cfg!(feature = "gles1");

// ---------------------------------------------------------------------------
// Pure helpers (unit tested)

/// `convertBlendFactor`.
pub fn convert_blend_factor(blend_factor: Blend) -> GLenum {
    match blend_factor {
        Blend::Zero => ffi::ZERO,
        Blend::One => ffi::ONE,
        Blend::SrcColor => ffi::SRC_COLOR,
        Blend::OneMinusSrcColor => ffi::ONE_MINUS_SRC_COLOR,
        Blend::SrcAlpha => ffi::SRC_ALPHA,
        Blend::OneMinusSrcAlpha => ffi::ONE_MINUS_SRC_ALPHA,
        Blend::DstColor => ffi::DST_COLOR,
        Blend::OneMinusDstColor => ffi::ONE_MINUS_DST_COLOR,
        Blend::DstAlpha => ffi::DST_ALPHA,
        Blend::OneMinusDstAlpha => ffi::ONE_MINUS_DST_ALPHA,
    }
}

/// `convertTextureType`.
pub fn convert_texture_type(texture_type: TextureType) -> GLenum {
    match texture_type {
        TextureType::Rgba => ffi::RGBA,
        TextureType::Alpha => ffi::ALPHA,
    }
}

/// `convertColor`: "convert from rgba to abgr". ES builds the `0xAABBGGRR`
/// word that `glColorPointer(4, GL_UNSIGNED_BYTE, ...)` reads as the bytes
/// `r, g, b, a` on little-endian machines; this returns those bytes
/// directly (endian independent).
pub fn convert_color(color: u32) -> [u8; 4] {
    color.to_be_bytes()
}

/// `Renderer::init`: the viewport for `ScreenRotate`, in window coordinates
/// (top-left origin).
pub fn viewport(g: &Geometry) -> Rect {
    let (ww, wh) = (g.window_width, g.window_height);
    let (sw, sh) = (g.screen_width, g.screen_height);
    let (ox, oy) = (g.screen_offset_x, g.screen_offset_y);
    match g.screen_rotate {
        1 => Rect::new(ww - oy - sh, ox, sh, sw),
        2 => Rect::new(ww - ox - sw, wh - oy - sh, sw, sh),
        3 => Rect::new(oy, wh - ox - sw, sh, sw),
        _ => Rect::new(ox, oy, sw, sh),
    }
}

/// `setViewport` / `setScissor`: "glViewport starts at the bottom left of
/// the window".
pub fn to_gl_rect(r: Rect, window_height: i32) -> Rect {
    Rect::new(r.x, window_height - r.y - r.h, r.w, r.h)
}

/// `Renderer::init`'s projection, column-major as `glLoadMatrixf` reads it:
/// `orthoProjection(0, w, h, 0, -1, 1)` followed by the `ScreenRotate`
/// rotation and translation. Rotations use exact quarter-turn coefficients
/// where ES's `sinf`/`cosf` leave ~1e-8 residues.
pub fn projection(g: &Geometry) -> [f32; 16] {
    let sx = 2.0 / g.screen_width as f32;
    let sy = 2.0 / g.screen_height as f32;
    // clip.x = a * x + b * y + tx ; clip.y = c * x + d * y + ty
    let (a, b, tx, c, d, ty) = match g.screen_rotate {
        1 => (0.0, -sy, 1.0, -sx, 0.0, 1.0),
        2 => (-sx, 0.0, 1.0, 0.0, sy, -1.0),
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

/// The model-view matrix: `setMatrix(Transform4x4f::Identity())`, since
/// display-list vertices are already transformed.
pub const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// `setScissor` for a command's clip rectangle: the GL scissor box
/// (bottom-left origin), or `None` (scissor test disabled) when it covers
/// the whole screen, ES's empty clip stack.
pub fn scissor(clip: Rect, g: &Geometry) -> Option<Rect> {
    if clip.x <= 0
        && clip.y <= 0
        && clip.x + clip.w >= g.screen_width
        && clip.y + clip.h >= g.screen_height
    {
        return None;
    }
    Some(to_gl_rect(screen_rect_to_window(clip, g), g.window_height))
}

/// ES's `Renderer::Vertex` as the client-side arrays read it: position,
/// texture coordinates, color bytes `r, g, b, a`. 20 bytes, no padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuVertex {
    pub pos: [f32; 2],
    pub tex: [f32; 2],
    pub col: [u8; 4],
}

/// Byte offsets of the [`GpuVertex`] fields (`&_vertices[0].pos`, `.tex`,
/// `.col` in ES's `glVertexPointer` / `glTexCoordPointer` /
/// `glColorPointer` calls) and its size (`sizeof(Vertex)`, the stride).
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

fn vertex_bytes(verts: &[GpuVertex]) -> &[u8] {
    // SAFETY: `GpuVertex` is `repr(C)`, made of `f32`s and `u8`s with no
    // padding (asserted by a test), so every byte is initialized; `u8` has
    // no alignment requirement.
    unsafe { std::slice::from_raw_parts(verts.as_ptr().cast::<u8>(), std::mem::size_of_val(verts)) }
}

/// One `glDrawArrays` over `count` vertices from `first`, with the state of
/// `cmds[cmd]` (the first command of the batch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    pub mode: Primitive,
    pub first: usize,
    pub count: usize,
    pub cmd: usize,
}

/// Whether two commands can be drawn by the same `glDrawArrays`.
fn same_state(a: &ListCmd, b: &ListCmd) -> bool {
    a.kind == b.kind
        && a.src == b.src
        && a.dst == b.dst
        && a.clip == b.clip
        && same_texture(a.texture.as_ref(), b.texture.as_ref())
}

/// Converts a frame's display list into one vertex array and the batches
/// drawing it. Commands that draw nothing (strips of fewer than 3 vertices,
/// lines of fewer than 2) are skipped; an odd trailing line vertex is
/// dropped, as `GL_LINES` ignores it. Consecutive strips are joined with
/// degenerate triangles (face culling is never enabled).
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

/// `0xAARRGGBB` texels to `r, g, b, a` bytes (GLES 1 without BGRA uploads).
pub fn argb_to_rgba(texels: &[u32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(texels.len() * 4);
    for &t in texels {
        out.extend_from_slice(&[(t >> 16) as u8, (t >> 8) as u8, t as u8, (t >> 24) as u8]);
    }
}

fn words_as_bytes(words: &[u32]) -> &[u8] {
    // SAFETY: any `u32` is 4 initialized bytes; `u8` has no alignment
    // requirement.
    unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), std::mem::size_of_val(words)) }
}

// ---------------------------------------------------------------------------
// Context setup

/// `setupWindow`: context attributes requested before the window is
/// created.
pub fn setup_window(video: &VideoSubsystem) {
    let attr = video.gl_attr();
    if GLES {
        // Renderer_GLES10
        attr.set_context_profile(GLProfile::GLES);
        attr.set_context_version(1, 0);
    } else {
        // Renderer_GL14. ES quirk: a "core" 1.4 context is requested;
        // profiles only exist from GL 3.2, so drivers hand out a legacy
        // (compatibility) context with the fixed-function pipeline.
        attr.set_context_profile(GLProfile::Core);
        attr.set_context_version(1, 4);
    }
    attr.set_red_size(8);
    attr.set_green_size(8);
    attr.set_blue_size(8);
    attr.set_depth_size(24);
    attr.set_double_buffer(true);
    attr.set_accelerated_visual(true);
}

/// `setSwapInterval`. Returns whether the swaps wait for the vertical
/// blank (`VSync` asked for and accepted by the driver).
fn set_swap_interval(video: &VideoSubsystem, vsync: bool) -> bool {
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
            warn!("Tried to enable vsync, but failed! ({})", sdl2::get_error());
            return false;
        }
        true
    } else {
        let _ = video.gl_set_swap_interval(SwapInterval::Immediate);
        false
    }
}

// ---------------------------------------------------------------------------
// Textures

static NEXT_CONTEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A GL texture name. Dropping it only queues the name: the GL context may
/// not be current (or may be gone) when a [`Texture`] is dropped.
struct GlName {
    name: GLuint,
    /// The backend (GL context) the name belongs to.
    context: u64,
    graveyard: Rc<RefCell<Vec<GLuint>>>,
}

impl Drop for GlName {
    fn drop(&mut self) {
        self.graveyard.borrow_mut().push(self.name);
    }
}

/// The [`GpuHandle`] stored in a [`Texture`]. Shared so the version can be
/// bumped (by replacing the handle) without deleting the GL texture.
struct GlLegacyTexture(Rc<GlName>);

impl GpuHandle for GlLegacyTexture {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// How RGBA texels (`0xAARRGGBB` words) reach GL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RgbaUpload {
    /// Desktop GL 1.4: `GL_BGRA` + `GL_UNSIGNED_INT_8_8_8_8_REV` (GL 1.2),
    /// no conversion.
    BgraRev,
    /// GLES 1 with `GL_EXT_texture_format_BGRA8888` on little-endian: the
    /// words are `b, g, r, a` bytes.
    BgraExt,
    /// Plain GLES 1.0: converted to `r, g, b, a` bytes (ES's format).
    Convert,
}

/// The `glTexImage2D` internal format, format and type of an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TexelFormat {
    internal: GLenum,
    format: GLenum,
    ty: GLenum,
}

/// How a texture of `kind` is uploaded. ES passes `convertTextureType` as
/// both internal format and format with `GL_UNSIGNED_BYTE`; RGBA texels
/// here are `0xAARRGGBB` words, uploaded as BGRA when GL accepts it.
fn texel_format(kind: TextureType, rgba_upload: RgbaUpload) -> TexelFormat {
    let es = |t: GLenum| TexelFormat {
        internal: t,
        format: t,
        ty: ffi::UNSIGNED_BYTE,
    };
    match (kind, rgba_upload) {
        (TextureType::Alpha, _) | (TextureType::Rgba, RgbaUpload::Convert) => {
            es(convert_texture_type(kind))
        }
        (TextureType::Rgba, RgbaUpload::BgraRev) => TexelFormat {
            internal: ffi::RGBA,
            format: ffi::BGRA,
            ty: ffi::UNSIGNED_INT_8_8_8_8_REV,
        },
        (TextureType::Rgba, RgbaUpload::BgraExt) => es(ffi::BGRA),
    }
}

/// GL state as last set, to skip redundant calls.
#[derive(Default)]
struct StateCache {
    texture: Option<GLuint>,
    blend: Option<(Blend, Blend)>,
    /// `None`: unknown; `Some(None)`: scissor test disabled.
    scissor: Option<Option<Rect>>,
}

/// Scratch buffers above this size are released after use.
const SCRATCH_KEEP: usize = 4 << 20;

// ---------------------------------------------------------------------------
// Backend

/// The fixed-function OpenGL renderer: draws the display list into the SDL
/// window.
pub struct GlLegacyBackend {
    gl: Gl,
    white_texture: GLuint,
    id: u64,
    graveyard: Rc<RefCell<Vec<GLuint>>>,
    rgba_upload: RgbaUpload,
    verts: Vec<GpuVertex>,
    batches: Vec<Batch>,
    scratch: Vec<u8>,
    cache: StateCache,
    /// What a swap does: [`Swap::Synced`] with a `VSync` swap interval,
    /// [`Swap::Presented`] without.
    swap: Swap,
    /// What the last frame did ([`Backend::last_swap`]).
    last_swap: Swap,
    /// The window shows the last frame handed to the backend (false until
    /// the first one is swapped in).
    shown: bool,
    // Drop order: the context goes before the window (`destroyContext`, then
    // `SDL_DestroyWindow`).
    context: GLContext,
    display: SdlDisplay,
}

impl GlLegacyBackend {
    /// `createContext` + `setIcon` + `setSwapInterval`, then `Renderer::init`
    /// (viewport, projection, first `swapBuffers`).
    pub fn new(display: SdlDisplay, vsync: bool) -> Result<Self, String> {
        // createContext
        let context = display.window.gl_create_context().map_err(|e| {
            error!("Error creating GL context!\n\t{e}");
            format!("Error creating GL context: {e}")
        })?;
        display.window.gl_make_current(&context)?;
        let gl = Gl::load(&display.video)?;

        let vendor = gl.get_string(ffi::VENDOR);
        let renderer = gl.get_string(ffi::RENDERER);
        let version = gl.get_string(ffi::VERSION);
        let extensions = gl.get_string(ffi::EXTENSIONS);

        info!("GL vendor:   {vendor}");
        info!("GL renderer: {renderer}");
        info!("GL version:  {version}");
        info!("Checking available OpenGL extensions...");
        info!(
            " ARB_texture_non_power_of_two: {}",
            if extensions.contains("ARB_texture_non_power_of_two") {
                "ok"
            } else {
                "MISSING"
            }
        );

        let rgba_upload = if !GLES {
            RgbaUpload::BgraRev
        } else if cfg!(target_endian = "little")
            && extensions
                .split_ascii_whitespace()
                .any(|e| e == "GL_EXT_texture_format_BGRA8888")
        {
            RgbaUpload::BgraExt
        } else {
            RgbaUpload::Convert
        };

        let mut backend = Self {
            gl,
            white_texture: 0,
            id: NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed),
            graveyard: Rc::new(RefCell::new(Vec::new())),
            rgba_upload,
            verts: Vec::new(),
            batches: Vec::new(),
            scratch: Vec::new(),
            cache: StateCache::default(),
            swap: Swap::Synced,
            last_swap: Swap::Unchanged,
            shown: false,
            context,
            display,
        };

        let data: [u8; 4] = [255, 255, 255, 255];
        backend.white_texture = backend.create_texture(
            false,
            true,
            1,
            1,
            texel_format(TextureType::Rgba, RgbaUpload::Convert),
            &data,
        );

        let gl = &backend.gl;
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.enable(ffi::TEXTURE_2D);
        gl.enable(ffi::BLEND);
        gl.pixel_storei(ffi::PACK_ALIGNMENT, 1);
        gl.pixel_storei(ffi::UNPACK_ALIGNMENT, 1);
        gl.enable_client_state(ffi::VERTEX_ARRAY);
        gl.enable_client_state(ffi::TEXTURE_COORD_ARRAY);
        gl.enable_client_state(ffi::COLOR_ARRAY);

        // Renderer::createWindow, after createContext.
        backend.display.set_icon();
        backend.swap = if set_swap_interval(&backend.display.video, vsync) {
            Swap::Synced
        } else {
            Swap::Presented
        };

        // Renderer::init
        let geometry = backend.display.geometry;
        backend.set_viewport(viewport(&geometry));
        backend.set_projection(&projection(&geometry));
        backend.set_matrix(&IDENTITY);
        // swapBuffers(): present a cleared frame.
        backend.render(&[], true);

        Ok(backend)
    }

    /// `createTexture`: a new GL texture, left bound, with ES's parameters
    /// and texels (`data` as described by `format`).
    fn create_texture(
        &mut self,
        linear: bool,
        repeat: bool,
        width: u32,
        height: u32,
        format: TexelFormat,
        data: &[u8],
    ) -> GLuint {
        let texture = self.gl.gen_texture();
        self.bind_name(texture);

        let wrap = if repeat {
            ffi::REPEAT
        } else {
            ffi::CLAMP_TO_EDGE
        } as f32;
        self.gl
            .tex_parameterf(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_S, wrap);
        self.gl
            .tex_parameterf(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_T, wrap);

        let min = if linear { ffi::LINEAR } else { ffi::NEAREST } as f32;
        self.gl
            .tex_parameterf(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, min);
        self.gl.tex_parameterf(
            ffi::TEXTURE_2D,
            ffi::TEXTURE_MAG_FILTER,
            ffi::NEAREST as f32,
        );

        self.gl.tex_image_2d(
            format.internal,
            width as i32,
            height as i32,
            format.format,
            format.ty,
            data,
        );

        texture
    }

    /// `destroyTexture`, for the names of dropped [`Texture`]s.
    fn collect_garbage(&mut self) {
        let dead = std::mem::take(&mut *self.graveyard.borrow_mut());
        if dead.is_empty() {
            return;
        }
        for name in dead {
            self.gl.delete_texture(name);
        }
        // Names may be recycled by the next glGenTextures.
        self.cache.texture = None;
    }

    fn bind_name(&mut self, name: GLuint) {
        if self.cache.texture != Some(name) {
            self.gl.bind_texture(ffi::TEXTURE_2D, name);
            self.cache.texture = Some(name);
        }
    }

    /// `bindTexture`: the white texture for `None` (`bindTexture(0)`);
    /// otherwise the texture's GL name, created (`createTexture`) or
    /// refreshed (`updateTexture`) when needed.
    fn bind_texture(&mut self, tex: Option<&Texture>) {
        let Some(tex) = tex else {
            self.bind_name(self.white_texture);
            return;
        };
        let current = {
            let handle = tex.gpu_handle();
            handle.as_ref().and_then(|(version, h)| {
                h.as_any()
                    .downcast_ref::<GlLegacyTexture>()
                    .filter(|g| g.0.context == self.id)
                    .map(|g| (*version, g.0.clone()))
            })
        };
        match current {
            Some((version, name)) => {
                self.bind_name(name.name);
                if version != tex.version() {
                    self.upload(tex, Some(name.name));
                    tex.set_gpu_handle(Some(Box::new(GlLegacyTexture(name))));
                }
            }
            None => {
                let name = self.upload(tex, None);
                tex.set_gpu_handle(Some(Box::new(GlLegacyTexture(Rc::new(GlName {
                    name,
                    context: self.id,
                    graveyard: self.graveyard.clone(),
                })))));
            }
        }
    }

    /// Uploads a [`Texture`]'s texels: `createTexture` when `existing` is
    /// `None`, else `updateTexture` of the whole (bound) texture. Returns
    /// the GL name.
    fn upload(&mut self, tex: &Texture, existing: Option<GLuint>) -> GLuint {
        let (w, h) = (tex.width(), tex.height());
        let pixels = tex.pixels();
        let mut scratch = std::mem::take(&mut self.scratch);
        let format = texel_format(tex.kind(), self.rgba_upload);
        let data: &[u8] = match &*pixels {
            Pixels::Alpha(p) => p,
            Pixels::Rgba(p) if self.rgba_upload == RgbaUpload::Convert => {
                argb_to_rgba(p, &mut scratch);
                &scratch
            }
            Pixels::Rgba(p) => words_as_bytes(p),
        };
        let name = match existing {
            // updateTexture. ES then rebinds the white texture; here the
            // texture is about to be drawn with, so it stays bound.
            Some(name) => {
                self.gl
                    .tex_sub_image_2d(0, 0, w as i32, h as i32, format.format, format.ty, data);
                name
            }
            None => self.create_texture(tex.linear(), tex.repeat(), w, h, format, data),
        };
        drop(pixels);
        if scratch.capacity() <= SCRATCH_KEEP {
            self.scratch = scratch;
        }
        name
    }

    fn set_blend(&mut self, src: Blend, dst: Blend) {
        if self.cache.blend != Some((src, dst)) {
            self.gl
                .blend_func(convert_blend_factor(src), convert_blend_factor(dst));
            self.cache.blend = Some((src, dst));
        }
    }

    /// `setProjection`.
    fn set_projection(&self, projection: &[f32; 16]) {
        self.gl.matrix_mode(ffi::PROJECTION);
        self.gl.load_matrixf(projection);
    }

    /// `setMatrix`. Display-list vertices are already transformed (and the
    /// matrix rounded) by the renderer, so only the identity is loaded.
    fn set_matrix(&self, matrix: &[f32; 16]) {
        self.gl.matrix_mode(ffi::MODELVIEW);
        self.gl.load_matrixf(matrix);
    }

    /// `setViewport`.
    fn set_viewport(&self, viewport: Rect) {
        // glViewport starts at the bottom left of the window
        let r = to_gl_rect(viewport, self.display.geometry.window_height);
        self.gl.viewport(r.x, r.y, r.w, r.h);
    }

    /// `setScissor`, already converted by [`scissor`].
    fn set_scissor(&mut self, s: Option<Rect>) {
        if self.cache.scissor == Some(s) {
            return;
        }
        let enabled = matches!(self.cache.scissor, Some(Some(_)));
        match s {
            None => self.gl.disable(ffi::SCISSOR_TEST),
            Some(r) => {
                // glScissor starts at the bottom left of the window
                self.gl.scissor(r.x, r.y, r.w, r.h);
                if !enabled {
                    self.gl.enable(ffi::SCISSOR_TEST);
                }
            }
        }
        self.cache.scissor = Some(s);
    }

    /// Draws a display list into the back buffer: the `glClear` of the
    /// previous `swapBuffers`, then every `drawTriangleStrips` /
    /// `drawLines` of the frame.
    fn draw_list(&mut self, list: &DisplayList) {
        self.collect_garbage();
        build_batches(list, &mut self.verts, &mut self.batches);
        let cmds = list.cmds();

        // swapBuffers' glClear, with the scissor test off (ES's clip stack
        // is empty at that point).
        self.set_scissor(None);
        self.gl.clear(ffi::COLOR_BUFFER_BIT | ffi::DEPTH_BUFFER_BIT);
        if self.batches.is_empty() {
            return;
        }

        // glVertexPointer / glTexCoordPointer / glColorPointer, once for the
        // whole frame's array.
        self.gl.vertex_arrays(
            vertex_bytes(&self.verts),
            VERTEX_STRIDE,
            VERTEX_POS,
            VERTEX_TEX,
            VERTEX_COL,
        );

        let geometry = self.display.geometry;
        for i in 0..self.batches.len() {
            let batch = self.batches[i];
            let cmd = &cmds[batch.cmd];
            self.bind_texture(cmd.texture.as_deref());
            self.set_blend(cmd.src, cmd.dst);
            self.set_scissor(scissor(cmd.clip, &geometry));
            let mode = match batch.mode {
                Primitive::TriangleStrip => ffi::TRIANGLE_STRIP,
                Primitive::Lines => ffi::LINES,
            };
            // SAFETY: the arrays given to `vertex_arrays` above are
            // `self.verts`, unchanged since, and the batch lies within it.
            unsafe {
                self.gl
                    .draw_arrays(mode, batch.first as i32, batch.count as i32);
            }
        }
    }

    /// [`draw_list`](Self::draw_list) of owned commands (tests).
    #[cfg(test)]
    fn draw(&mut self, cmds: &[DrawCmd]) {
        self.draw_list(&DisplayList::from_cmds(cmds));
    }

    /// Reads back the window's back buffer as bottom-up RGBA rows (tests).
    #[cfg(test)]
    fn read_pixels(&self) -> Vec<u8> {
        let g = self.display.geometry;
        self.gl.read_rgba(g.window_width, g.window_height)
    }
}

impl Backend for GlLegacyBackend {
    /// Draws the frame and swaps (`swapBuffers`: `SDL_GL_SwapWindow`, whose
    /// trailing `glClear` is done at the start of the next frame by
    /// [`GlLegacyBackend::draw_list`]), repainting everything like ES; but
    /// a frame drawing exactly what the window shows (the same display list
    /// as the previous frame, which was swapped in, and nothing invalidated
    /// the window since: `force`) is neither drawn nor swapped. Every frame
    /// is a whole repaint, so the back buffer's stale contents (the frame
    /// before last, after a swap) never show.
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        if !force && self.shown && list == prev {
            // textures dropped meanwhile are still deleted
            self.collect_garbage();
            self.last_swap = Swap::Unchanged;
            return;
        }
        self.draw_list(list);
        self.display.window.gl_swap_window();
        self.shown = true;
        self.last_swap = self.swap;
        #[cfg(feature = "perf-stats")]
        list.gpu_frame_stats(&self.display.geometry);
    }

    fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
        self.render_list(&DisplayList::from_cmds(cmds), &DisplayList::new(), true);
    }

    fn last_swap(&self) -> Swap {
        self.last_swap
    }
}

impl Drop for GlLegacyBackend {
    fn drop(&mut self) {
        // Names still referenced by live `Texture`s become stale with the
        // context; those handles are recognized by their context id and
        // re-created by the next backend. Never delete names in another
        // backend's context.
        if self.display.window.gl_make_current(&self.context).is_err() {
            return;
        }
        self.collect_garbage();
        self.gl.delete_texture(self.white_texture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::math::Vec2;
    use crate::core::renderer::TextureRef;

    fn geometry(rotate: i32) -> Geometry {
        Geometry {
            window_width: 1000,
            window_height: 800,
            screen_width: 640,
            screen_height: 480,
            screen_offset_x: 10,
            screen_offset_y: 20,
            screen_rotate: rotate,
        }
    }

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
    fn blend_factors_and_texture_types_map_to_gl() {
        assert_eq!(convert_blend_factor(Blend::Zero), 0);
        assert_eq!(convert_blend_factor(Blend::One), 1);
        assert_eq!(convert_blend_factor(Blend::SrcColor), 0x0300);
        assert_eq!(convert_blend_factor(Blend::OneMinusSrcColor), 0x0301);
        assert_eq!(convert_blend_factor(Blend::SrcAlpha), 0x0302);
        assert_eq!(convert_blend_factor(Blend::OneMinusSrcAlpha), 0x0303);
        assert_eq!(convert_blend_factor(Blend::DstAlpha), 0x0304);
        assert_eq!(convert_blend_factor(Blend::OneMinusDstAlpha), 0x0305);
        assert_eq!(convert_blend_factor(Blend::DstColor), 0x0306);
        assert_eq!(convert_blend_factor(Blend::OneMinusDstColor), 0x0307);
        assert_eq!(convert_texture_type(TextureType::Rgba), 0x1908);
        assert_eq!(convert_texture_type(TextureType::Alpha), 0x1906);
    }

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
            assert_eq!(viewport(&g), screen_rect_to_window(full, &g));
        }
        assert_eq!(
            to_gl_rect(Rect::new(10, 20, 640, 480), 800),
            Rect::new(10, 300, 640, 480)
        );
    }

    /// Screen point -> window point (top-left origin) through the
    /// fixed-function transform (projection * identity model-view) and the
    /// viewport.
    fn through_pipeline(g: &Geometry, x: f32, y: f32) -> (f32, f32) {
        let p = projection(g);
        let mut m = [0.0f32; 16];
        for col in 0..4 {
            for row in 0..4 {
                m[col * 4 + row] = (0..4).map(|k| p[k * 4 + row] * IDENTITY[col * 4 + k]).sum();
            }
        }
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
                let w = screen_rect_to_window(Rect::new(x, y, 1, 1), &g);
                let (wx, wy) = through_pipeline(&g, x as f32 + 0.5, y as f32 + 0.5);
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
            let w = screen_rect_to_window(Rect::new(30, 40, 100, 50), &g);
            let (ww, wh) = if r == 2 { (100, 50) } else { (50, 100) };
            assert_eq!(
                scissor(Rect::new(30, 40, 100, 50), &g),
                Some(Rect::new(w.x, 800 - w.y - w.h, ww, wh)),
                "rotate {r}"
            );
        }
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
    fn context_attributes_follow_the_feature() {
        assert_eq!(GLES, cfg!(feature = "gles1"));
    }

    // -----------------------------------------------------------------------
    // Rendering through a real context (SDL `offscreen` driver, EGL),
    // compared with the software backend.

    use crate::core::backend::sdl::tests::{SDL_LOCK, test_config};
    use crate::core::backend::{RendererKind, sdl::window_to_screen};
    use crate::core::renderer::software::{SoftwareBackend, Surface};

    const SW: i32 = 64;
    const SH: i32 = 48;

    struct NullSurface;

    impl Surface for NullSurface {
        fn present(&mut self, _: &[u32], _: i32, _: i32, _: Rect) {}
    }

    /// The software backend's frame (`0xFFRRGGBB`) for `cmds`.
    fn software_frame(cmds: &[DrawCmd]) -> Vec<u32> {
        let mut sw = SoftwareBackend::new(SW, SH, Box::new(NullSurface));
        sw.render(cmds, true);
        sw.frame().to_vec()
    }

    /// An ES quad (`drawRect` / `ImageComponent` vertex order) with
    /// per-corner colors `[top-left, bottom-left, top-right, bottom-right]`.
    fn quad(x0: f32, y0: f32, x1: f32, y1: f32, cols: [u32; 4]) -> Vec<Vertex> {
        vec![
            Vertex::new(Vec2::new(x0, y0), Vec2::new(0.0, 0.0), cols[0]),
            Vertex::new(Vec2::new(x0, y1), Vec2::new(0.0, 1.0), cols[1]),
            Vertex::new(Vec2::new(x1, y0), Vec2::new(1.0, 0.0), cols[2]),
            Vertex::new(Vec2::new(x1, y1), Vec2::new(1.0, 1.0), cols[3]),
        ]
    }

    fn draw(
        verts: Vec<Vertex>,
        texture: Option<&TextureRef>,
        blend: (Blend, Blend),
        clip: Rect,
    ) -> DrawCmd {
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts,
            texture: texture.cloned(),
            tex_version: texture.map_or(0, |t| t.version()),
            src: blend.0,
            dst: blend.1,
            clip,
            bounds: clip,
        }
    }

    /// A frame exercising what ES draws: a gradient, opaque and translucent
    /// rectangles, a font-like alpha texture tinted by the vertex color, a
    /// clipped RGBA texture, `ComponentList`'s invert blend and an additive
    /// blend.
    fn scene(glyph: &TextureRef, image: &TextureRef) -> Vec<DrawCmd> {
        let full = Rect::new(0, 0, SW, SH);
        let alpha = (Blend::SrcAlpha, Blend::OneMinusSrcAlpha);
        let (a, b) = (0x2040_60FF, 0x80A0_C0FF);
        let white = [0xFFFF_FFFF; 4];
        vec![
            draw(quad(0.0, 0.0, 64.0, 48.0, [a, a, b, b]), None, alpha, full),
            draw(
                quad(4.0, 4.0, 20.0, 20.0, [0xFF00_00FF; 4]),
                None,
                alpha,
                full,
            ),
            draw(
                quad(12.0, 12.0, 36.0, 28.0, [0x0000_FF80; 4]),
                None,
                alpha,
                full,
            ),
            draw(
                quad(40.0, 4.0, 56.0, 12.0, [0x00FF_00FF; 4]),
                Some(glyph),
                alpha,
                full,
            ),
            draw(
                quad(4.0, 28.0, 20.0, 44.0, white),
                Some(image),
                alpha,
                Rect::new(0, 0, 14, 48),
            ),
            draw(
                quad(44.0, 30.0, 60.0, 44.0, white),
                None,
                (Blend::OneMinusDstColor, Blend::Zero),
                full,
            ),
            draw(
                quad(24.0, 34.0, 40.0, 46.0, [0x4040_4040; 4]),
                None,
                (Blend::One, Blend::One),
                full,
            ),
        ]
    }

    fn textures() -> (TextureRef, TextureRef) {
        // 4x2 alpha atlas, 4x4 screen pixels per texel.
        let glyph = Texture::new(
            TextureType::Alpha,
            false,
            false,
            4,
            2,
            Some(&[255, 128, 0, 64, 32, 255, 192, 0]),
        );
        // 2x2 RGBA image, 8x8 screen pixels per texel.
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
        (glyph, image)
    }

    /// Opens the backend on SDL's offscreen driver, or `None` (skipped).
    fn open(rotate: i32) -> Option<GlLegacyBackend> {
        // SDL_Quit (previous test or iteration) clears the hints.
        sdl2::hint::set_with_priority("SDL_VIDEODRIVER", "offscreen", &sdl2::hint::Hint::Override);
        let mut config = test_config(RendererKind::OpenGlLegacy);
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
        match GlLegacyBackend::new(display, false) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("skipped: no offscreen GL context ({e})");
                None
            }
        }
    }

    /// Compares the GL back buffer with the software frame: every window
    /// pixel showing a screen pixel within `tolerance` per channel, every
    /// other window pixel black.
    fn assert_matches_software(backend: &GlLegacyBackend, frame: &[u32], what: &str) {
        let g = backend.display.geometry;
        let px = backend.read_pixels();
        let mut worst = 0;
        for wy in 0..g.window_height {
            for wx in 0..g.window_width {
                let i = (((g.window_height - 1 - wy) * g.window_width + wx) * 4) as usize;
                let gl = [px[i], px[i + 1], px[i + 2]];
                let (sx, sy) = window_to_screen(wx, wy, &g);
                let expected = if (0..SW).contains(&sx) && (0..SH).contains(&sy) {
                    let c = frame[(sy * SW + sx) as usize];
                    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
                } else {
                    [0, 0, 0]
                };
                let diff = (0..3)
                    .map(|c| gl[c].abs_diff(expected[c]))
                    .max()
                    .unwrap_or(0);
                assert!(
                    diff <= 2,
                    "{what}, rotate {}: window ({wx}, {wy}) = screen ({sx}, {sy}): \
                     GL {gl:?}, software {expected:?}",
                    g.screen_rotate
                );
                worst = worst.max(diff);
            }
        }
        eprintln!(
            "{what}, rotate {}: max channel difference {worst}",
            g.screen_rotate
        );
    }

    #[test]
    fn renders_like_the_software_backend_on_a_real_context() {
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (glyph, image) = textures();
        let reference = software_frame(&scene(&glyph, &image));
        for rotate in 0..4 {
            let Some(mut backend) = open(rotate) else {
                return;
            };
            if rotate == 0 {
                eprintln!(
                    "offscreen GL: {} / {} / {:?}",
                    backend.gl.get_string(ffi::RENDERER),
                    backend.gl.get_string(ffi::VERSION),
                    backend.rgba_upload
                );
            }
            backend.draw(&scene(&glyph, &image));
            assert_matches_software(&backend, &reference, "scene");
            // Drawn twice: the cached state and uploaded textures are reused.
            backend.draw(&scene(&glyph, &image));
            assert_matches_software(&backend, &reference, "second frame");
            assert_eq!(backend.gl.errors.get(), 0, "GL errors");
        }
    }

    #[test]
    fn frames_equal_to_the_one_on_display_are_not_drawn_again() {
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut backend) = open(0) else {
            return;
        };
        let (glyph, image) = textures();
        let first = DisplayList::from_cmds(&scene(&glyph, &image));
        backend.render_list(&first, &DisplayList::new(), true);
        // VSync off: shown without waiting, so the main loop paces itself
        assert_eq!(backend.last_swap(), Swap::Presented);
        let same = DisplayList::from_cmds(&scene(&glyph, &image));
        backend.render_list(&same, &first, false);
        assert_eq!(backend.last_swap(), Swap::Unchanged);
        // the window was invalidated
        backend.render_list(&same, &first, true);
        assert_eq!(backend.last_swap(), Swap::Presented);
        // new glyphs in an atlas: a new texture version, a new frame
        glyph.update(0, 0, 1, 1, &[7]);
        let updated = DisplayList::from_cmds(&scene(&glyph, &image));
        backend.render_list(&updated, &same, false);
        assert_eq!(backend.last_swap(), Swap::Presented);
        assert_eq!(backend.gl.errors.get(), 0, "GL errors");
    }

    #[test]
    fn uploads_updates_and_deletes_textures_on_a_real_context() {
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut backend) = open(0) else {
            return;
        };
        let (glyph, image) = textures();
        backend.draw(&scene(&glyph, &image));
        assert!(glyph.gpu_handle().is_some() && image.gpu_handle().is_some());

        // Growing the atlas re-uploads it (`updateTexture`).
        glyph.update(2, 0, 2, 1, &[255, 255]);
        let updated = scene(&glyph, &image);
        backend.draw(&updated);
        assert_matches_software(&backend, &software_frame(&updated), "updated atlas");

        // RGBA textures through ES's plain RGBA upload (GLES 1 without the
        // BGRA extension), whatever the context supports.
        backend.rgba_upload = RgbaUpload::Convert;
        let (glyph2, image2) = textures();
        let converted = scene(&glyph2, &image2);
        backend.draw(&converted);
        assert_matches_software(&backend, &software_frame(&converted), "RGBA conversion");

        // Lines: a horizontal line through pixel centers.
        let mut line = draw(
            vec![
                Vertex::new(Vec2::new(2.0, 46.5), Vec2::ZERO, 0xFFFF_FFFF),
                Vertex::new(Vec2::new(60.0, 46.5), Vec2::ZERO, 0xFFFF_FFFF),
            ],
            None,
            (Blend::SrcAlpha, Blend::OneMinusSrcAlpha),
            Rect::new(0, 0, SW, SH),
        );
        line.kind = Primitive::Lines;
        backend.draw(std::slice::from_ref(&line));
        let px = backend.read_pixels();
        let g = backend.display.geometry;
        let at = |sx: i32, sy: i32| {
            let w = screen_rect_to_window(Rect::new(sx, sy, 1, 1), &g);
            let i = (((g.window_height - 1 - w.y) * g.window_width + w.x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        assert_eq!(at(30, 46), [255, 255, 255]);
        assert_eq!(at(30, 45), [0, 0, 0]);
        assert_eq!(
            software_frame(&[line])[(46 * SW + 30) as usize],
            0xFFFF_FFFF
        );

        // Dropping textures queues their names; the next frame deletes them.
        backend.draw(&[]);
        drop((updated, converted, glyph, image, glyph2, image2));
        assert_eq!(backend.graveyard.borrow().len(), 4);
        backend.draw(&[]);
        assert!(backend.graveyard.borrow().is_empty());
        assert_eq!(backend.gl.errors.get(), 0, "GL errors");
    }
}
