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
//! lazily and, when [`Texture::version`] changed, the rectangle changed
//! since ([`Texture::dirty_rect`]) is uploaded again; dropping a
//! [`Texture`] queues its GL name for deletion at the next frame.
//!
//! Batocera themes' screen effects and the frame read-back for the menu
//! background are applied on the CPU over a read-back, see [`effects`].

mod effects;
mod ffi;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use log::{error, info, warn};
use sdl2::VideoSubsystem;
use sdl2::video::{GLContext, GLProfile, SwapInterval};

use self::ffi::{GLenum, GLuint, Gl};
use super::gpu::{
    Batch, GpuVertex, argb_to_rgba, build_batches, convert_color, gather_region, projection,
    scissor, to_gl_rect, vertex_bytes, viewport, words_as_bytes,
};
use super::gpu::{VERTEX_COL, VERTEX_POS, VERTEX_STRIDE, VERTEX_TEX};
use super::sdl::SdlDisplay;
use crate::core::renderer::effects::{ScreenEffectRegion, apply_row};
use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, GpuHandle, Pixels, Primitive, Rect, Swap, Texture,
    TextureType,
};

/// Whether this build drives an OpenGL ES 1.0 context (`USE_OPENGLES_10`)
/// rather than desktop OpenGL 1.4 (`USE_OPENGL_14`).
pub const GLES: bool = cfg!(feature = "gles1");

// ---------------------------------------------------------------------------
// Pure helpers (unit tested; the vertex layout, batching and GL geometry
// shared with the other GPU backends are in `super::gpu`)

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

/// The model-view matrix: `setMatrix(Transform4x4f::Identity())`, since
/// display-list vertices are already transformed.
pub const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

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
    /// Its filters are Batocera's `GL_LINEAR` both ways ([`DrawCmd`]'s
    /// `smooth`), else ES's (the texture's own).
    smooth: Cell<bool>,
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
    scratch_words: Vec<u32>,
    cache: StateCache,
    /// What a swap does: [`Swap::Synced`] with a `VSync` swap interval,
    /// [`Swap::Presented`] without.
    swap: Swap,
    /// What the last frame did ([`Backend::last_swap`]).
    last_swap: Swap,
    /// The window shows the last frame handed to the backend (false until
    /// the first one is swapped in).
    shown: bool,
    /// Non-power-of-two textures are complete (`GL_ARB_texture_non_power_of_two`,
    /// `GL_OES_texture_npot`).
    npot: bool,
    /// The screen effects of the frames (batocera themes' `screenshader`
    /// elements; empty otherwise), applied after the display list.
    effects: Vec<ScreenEffectRegion>,
    /// The effects changed since the frame on display was drawn.
    effects_changed: bool,
    /// Their texture and buffers, while there are effects.
    effect_pass: Option<effects::EffectPass>,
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

        let npot = extensions
            .split_ascii_whitespace()
            .any(|e| e == "GL_ARB_texture_non_power_of_two" || e == "GL_OES_texture_npot");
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
            scratch_words: Vec::new(),
            cache: StateCache::default(),
            swap: Swap::Synced,
            last_swap: Swap::Unchanged,
            shown: false,
            npot,
            effects: Vec::new(),
            effects_changed: false,
            effect_pass: None,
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
            Some(data),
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

    /// `glTexParameter` of the bound texture's filters: ES's
    /// (`createTexture`), or Batocera's `GL_LINEAR` both ways for a
    /// texture it creates `linear` (`smooth`).
    fn set_filters(&self, tex: &Texture, smooth: bool) {
        let min = if smooth || tex.linear() {
            ffi::LINEAR
        } else {
            ffi::NEAREST
        } as f32;
        let mag = if smooth { ffi::LINEAR } else { ffi::NEAREST } as f32;
        self.gl
            .tex_parameterf(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, min);
        self.gl
            .tex_parameterf(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, mag);
    }

    /// `bindTexture`: the white texture for `None` (`bindTexture(0)`);
    /// otherwise the texture's GL name, created (`createTexture`) or
    /// refreshed (`updateTexture`) when needed, with ES's filters or
    /// Batocera's (`smooth`, see [`set_filters`](Self::set_filters)), set
    /// again only when a texture changes from one to the other (never
    /// with ES's rendering).
    fn bind_texture(&mut self, tex: Option<&Texture>, smooth: bool) {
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
                if name.smooth.get() != smooth {
                    self.set_filters(tex, smooth);
                    name.smooth.set(smooth);
                }
                if version != tex.version() {
                    if tex.is_released() {
                        for (r, piece) in tex.take_pending() {
                            let all = Rect::new(0, 0, r.w, r.h);
                            self.upload(tex, &piece, r.w as u32, all, Some((name.name, r)));
                            tex.recycle(piece);
                        }
                    } else {
                        let r = tex.dirty_rect();
                        self.upload(tex, &tex.pixels(), tex.width(), r, Some((name.name, r)));
                    }
                    tex.set_gpu_handle(Some(Box::new(GlLegacyTexture(name))));
                }
            }
            None => {
                let whole = Rect::new(0, 0, tex.width() as i32, tex.height() as i32);
                let name = self.upload(tex, &tex.upload_source(), tex.width(), whole, None);
                if smooth {
                    self.set_filters(tex, smooth);
                }
                tex.set_gpu_handle(Some(Box::new(GlLegacyTexture(Rc::new(GlName {
                    name,
                    context: self.id,
                    smooth: Cell::new(smooth),
                    graveyard: self.graveyard.clone(),
                })))));
                // the GPU holds the texels: the RAM copy can go
                tex.on_uploaded();
            }
        }
    }

    /// Uploads texels of a [`Texture`], the texels `src` of `pixels`
    /// (`stride` texels per row: the texture's, or a pending update's):
    /// `createTexture` of the whole texture when `existing` is `None`,
    /// else `updateTexture` of the given rectangle (the texels changed
    /// since the last upload, [`Texture::dirty_rect`], or a pending
    /// update) into the bound texture. Returns the GL name.
    fn upload(
        &mut self,
        tex: &Texture,
        pixels: &Pixels,
        stride: u32,
        src: Rect,
        existing: Option<(GLuint, Rect)>,
    ) -> GLuint {
        let (w, h) = (tex.width(), tex.height());
        let r = match existing {
            Some((_, r)) => r,
            None => Rect::new(0, 0, w as i32, h as i32),
        };
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut scratch_words = std::mem::take(&mut self.scratch_words);
        let format = texel_format(tex.kind(), self.rgba_upload);
        let data: &[u8] = match pixels {
            Pixels::Alpha(p) => gather_region(p, stride, src, &mut scratch),
            Pixels::Rgba(p) => {
                let texels = gather_region(p, stride, src, &mut scratch_words);
                if self.rgba_upload == RgbaUpload::Convert {
                    argb_to_rgba(texels, &mut scratch);
                    &scratch
                } else {
                    words_as_bytes(texels)
                }
            }
        };
        let name = match existing {
            // updateTexture. ES then rebinds the white texture; here the
            // texture is about to be drawn with, so it stays bound.
            Some((name, _)) => {
                if !r.is_empty() {
                    self.gl
                        .tex_sub_image_2d(r.x, r.y, r.w, r.h, format.format, format.ty, data);
                }
                name
            }
            None => self.create_texture(tex.linear(), tex.repeat(), w, h, format, data),
        };
        if scratch.capacity() <= SCRATCH_KEEP {
            self.scratch = scratch;
        }
        if scratch_words.capacity() * 4 <= SCRATCH_KEEP {
            self.scratch_words = scratch_words;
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
            self.bind_texture(cmd.texture.as_deref(), cmd.smooth);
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

    /// Applies the screen effects to the frame in the back buffer, on the
    /// CPU (see [`effects`]): the area they change is read back, turned
    /// into screen rows for the software renderer's [`apply_row`], and
    /// drawn back as a texture through the screen projection.
    fn apply_screen_effects(&mut self) {
        if self.effects.is_empty() {
            return;
        }
        let g = self.display.geometry;
        let area = effects::effect_area(&self.effects, &g);
        let win = effects::area_in_window(area, &g);
        if area.is_empty() || win.is_empty() {
            return;
        }
        let mut pass = match self.effect_pass.take() {
            Some(p) => p,
            None => {
                let p = effects::EffectPass::new(&self.gl);
                self.cache.texture = Some(p.texture);
                p
            }
        };

        // read back, in screen rows, with the effects applied
        let gl_win = to_gl_rect(win, g.window_height);
        self.gl
            .read_rgba_into(gl_win.x, gl_win.y, gl_win.w, gl_win.h, &mut pass.readback);
        pass.screen.clear();
        pass.screen.resize((area.w * area.h) as usize, 0xFF00_0000);
        effects::readback_to_screen(&pass.readback, win, &g, area, &mut pass.screen);
        for (r, row) in pass.screen.chunks_exact_mut(area.w as usize).enumerate() {
            apply_row(&self.effects, row, area.x, area.y + r as i32);
        }

        // drawn back: a texel per pixel, no blending, no clipping
        let format = texel_format(TextureType::Rgba, self.rgba_upload);
        let size = effects::texture_size(area.w, area.h, self.npot, pass.max_size);
        self.bind_name(pass.texture);
        if size.0 > pass.size.0 || size.1 > pass.size.1 {
            pass.size = (size.0.max(pass.size.0), size.1.max(pass.size.1));
            self.gl.tex_image_2d(
                format.internal,
                pass.size.0,
                pass.size.1,
                format.format,
                format.ty,
                None,
            );
        }
        self.set_blend(Blend::One, Blend::Zero);
        self.set_scissor(None);
        let col = convert_color(0xFFFF_FFFF);
        let mut scratch_words = std::mem::take(&mut self.scratch_words);
        for t in effects::tiles(area.w, area.h, pass.size) {
            let texels = gather_region(&pass.screen, area.w as u32, t, &mut scratch_words);
            let data = if self.rgba_upload == RgbaUpload::Convert {
                argb_to_rgba(texels, &mut pass.readback);
                &pass.readback
            } else {
                words_as_bytes(texels)
            };
            self.gl
                .tex_sub_image_2d(0, 0, t.w, t.h, format.format, format.ty, data);
            let (x0, y0) = ((area.x + t.x) as f32, (area.y + t.y) as f32);
            let (x1, y1) = (x0 + t.w as f32, y0 + t.h as f32);
            let (u, v) = (
                t.w as f32 / pass.size.0 as f32,
                t.h as f32 / pass.size.1 as f32,
            );
            let vert = |x, y, s, t| GpuVertex {
                pos: [x, y],
                tex: [s, t],
                col,
            };
            let quad = [
                vert(x0, y0, 0.0, 0.0),
                vert(x0, y1, 0.0, v),
                vert(x1, y0, u, 0.0),
                vert(x1, y1, u, v),
            ];
            self.gl.vertex_arrays(
                vertex_bytes(&quad),
                VERTEX_STRIDE,
                VERTEX_POS,
                VERTEX_TEX,
                VERTEX_COL,
            );
            // SAFETY: the arrays given to `vertex_arrays` just above are
            // `quad`'s four vertices, alive until after the draw.
            unsafe { self.gl.draw_arrays(ffi::TRIANGLE_STRIP, 0, 4) };
        }
        if scratch_words.capacity() * 4 <= SCRATCH_KEEP {
            self.scratch_words = scratch_words;
        }
        self.effect_pass = Some(pass);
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
    /// Batocera's `GLES10Renderer::getDriverInformation` (`OPENGL ES
    /// 1.0`; `OPENGL 1.4` for ES's GL 1.4 renderer): the API, then the
    /// driver's vendor, renderer and version when it gives them.
    fn driver_information(&mut self) -> Vec<(String, String)> {
        let api = if cfg!(feature = "gles1") {
            "OPENGL ES 1.0"
        } else {
            "OPENGL 1.4"
        };
        let mut info = vec![("GRAPHICS API".to_owned(), api.to_owned())];
        for (label, name) in [
            ("VENDOR", ffi::VENDOR),
            ("RENDERER", ffi::RENDERER),
            ("VERSION", ffi::VERSION),
        ] {
            let value = self.gl.get_string(name);
            if !value.is_empty() {
                info.push((label.to_owned(), value));
            }
        }
        info
    }

    /// Draws the frame and swaps (`swapBuffers`: `SDL_GL_SwapWindow`, whose
    /// trailing `glClear` is done at the start of the next frame by
    /// [`GlLegacyBackend::draw_list`]), repainting everything like ES; but
    /// a frame drawing exactly what the window shows (the same display list
    /// as the previous frame, which was swapped in, and nothing invalidated
    /// the window since: `force`) is neither drawn nor swapped. Every frame
    /// is a whole repaint, so the back buffer's stale contents (the frame
    /// before last, after a swap) never show.
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        if !force && self.shown && !self.effects_changed && list == prev {
            // textures dropped meanwhile are still deleted
            self.collect_garbage();
            self.last_swap = Swap::Unchanged;
            return;
        }
        self.draw_list(list);
        self.apply_screen_effects();
        self.effects_changed = false;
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

    fn set_screen_effects(&mut self, effects: &[ScreenEffectRegion]) {
        if effects == self.effects.as_slice() {
            return;
        }
        self.effects.clear();
        self.effects.extend_from_slice(effects);
        self.effects_changed = true;
        if effects.is_empty() {
            self.effects = Vec::new();
            if let Some(pass) = self.effect_pass.take() {
                pass.delete(&self.gl);
                self.cache.texture = None;
            }
        }
    }

    /// Draws the frame on display (`shown`) again into the back buffer,
    /// without its screen effects (the software renderer's frame is clean
    /// of them too), and reads the screen area back. The back buffer is
    /// never shown as is: the next frame is either skipped (nothing
    /// swapped) or drawn whole.
    fn capture_shown(&mut self, shown: &DisplayList, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        let g = self.display.geometry;
        if !(0..=3).contains(&g.screen_rotate) {
            return false;
        }
        self.draw_list(shown);
        let screen = Rect::new(0, 0, g.screen_width.max(0), g.screen_height.max(0));
        let win = effects::area_in_window(screen, &g);
        let gl_win = to_gl_rect(win, g.window_height);
        let mut rgba = Vec::new();
        self.gl.read_rgba_into(
            gl_win.x,
            gl_win.y,
            gl_win.w.max(0),
            gl_win.h.max(0),
            &mut rgba,
        );
        let mut frame = vec![0xFF00_0000u32; (screen.w * screen.h) as usize];
        effects::readback_to_screen(&rgba, win, &g, screen, &mut frame);
        drop(rgba);
        f(&frame, screen.w, screen.h);
        true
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
        if let Some(pass) = self.effect_pass.take() {
            pass.delete(&self.gl);
        }
        self.gl.delete_texture(self.white_texture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backend::sdl::screen_rect_to_window;
    use crate::core::math::Vec2;
    use crate::core::renderer::TextureRef;
    use crate::core::renderer::{Geometry, Vertex};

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
    fn context_attributes_follow_the_feature() {
        assert_eq!(GLES, cfg!(feature = "gles1"));
    }

    // -----------------------------------------------------------------------
    // Rendering through a real context (SDL `offscreen` driver, EGL),
    // compared with the software backend.

    use crate::core::backend::sdl::tests::{SDL_LOCK, test_config};
    use crate::core::backend::{RendererKind, sdl::window_to_screen};
    use crate::core::renderer::software::{SoftwareBackend, Surface};
    use std::cell::RefCell;
    use std::rc::Rc;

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
            smooth: false,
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
        // the window icon is read through ResourceManager (global state)
        let _lock = crate::core::test_lock::lock();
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

    /// Keeps the last frame presented (with the screen effects applied).
    struct Keep(Rc<RefCell<Vec<u32>>>);

    impl Surface for Keep {
        fn present(&mut self, frame: &[u32], _: i32, _: i32, _: Rect) {
            *self.0.borrow_mut() = frame.to_vec();
        }
    }

    /// Overlapping regions of every effect, one partly off the screen.
    fn screen_effects() -> Vec<ScreenEffectRegion> {
        use crate::core::renderer::effects::ScreenEffect;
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
                Rect::new(0, 25, 70, 30),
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

    /// The largest channel difference between the back buffer and a
    /// software frame, over every window pixel (black outside the screen).
    fn difference(backend: &GlLegacyBackend, frame: &[u32]) -> u8 {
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
        let (glyph, image) = textures();
        let cmds = scene(&glyph, &image);
        let list = DisplayList::from_cmds(&cmds);
        let effects = screen_effects();
        let presented = Rc::new(RefCell::new(Vec::new()));
        let mut sw = SoftwareBackend::new(SW, SH, Box::new(Keep(presented.clone())));
        sw.set_screen_effects(&effects);
        sw.render(&cmds, true);
        let clean = sw.frame().to_vec();
        let with_effects = presented.borrow().clone();
        assert_ne!(clean, with_effects);

        for rotate in 0..4 {
            let Some(mut backend) = open(rotate) else {
                return;
            };
            // the frame itself is within 2 of the software one (blending
            // and gradients): the effects are compared on the GL frame
            backend.draw_list(&list);
            let g = backend.display.geometry;
            let window = Rect::new(0, 0, g.window_width, g.window_height);
            let mut gl_frame = vec![0u32; (SW * SH) as usize];
            let screen = Rect::new(0, 0, SW, SH);
            effects::readback_to_screen(&backend.read_pixels(), window, &g, screen, &mut gl_frame);
            let mut expected = gl_frame.clone();
            for (y, row) in expected
                .as_chunks_mut::<{ SW as usize }>()
                .0
                .iter_mut()
                .enumerate()
            {
                apply_row(&effects, row, 0, y as i32);
            }

            // effects: applied after the list, every region in order
            backend.set_screen_effects(&effects);
            backend.draw_list(&list);
            backend.apply_screen_effects();
            assert!(backend.effect_pass.is_some(), "rotate {rotate}");
            assert_eq!(
                difference(&backend, &expected),
                0,
                "effects, rotate {rotate}"
            );
            assert!(
                difference(&backend, &with_effects) <= 2,
                "effects against the software frame, rotate {rotate}"
            );

            // the frame on display, read back without its effects
            backend.render_list(&list, &DisplayList::new(), true);
            assert_eq!(backend.last_swap(), Swap::Presented);
            let mut captured = None;
            assert!(backend.capture_shown(&list, &mut |f, w, h| {
                captured = Some((f.to_vec(), w, h));
            }));
            let (frame, w, h) = captured.expect("captured frame");
            assert_eq!((w, h), (SW, SH));
            assert_eq!(frame, gl_frame, "capture, rotate {rotate}");

            // unchanged frames are still skipped; changed effects are not
            backend.render_list(&list, &list, false);
            assert_eq!(backend.last_swap(), Swap::Unchanged);
            backend.set_screen_effects(&effects[..1]);
            backend.render_list(&list, &list, false);
            assert_eq!(backend.last_swap(), Swap::Presented);
            backend.render_list(&list, &list, false);
            assert_eq!(backend.last_swap(), Swap::Unchanged);
            // without effects their texture is gone
            backend.set_screen_effects(&[]);
            assert!(backend.effect_pass.is_none());
            backend.render_list(&list, &list, false);
            assert_eq!(backend.last_swap(), Swap::Presented);
            backend.draw_list(&list);
            assert_eq!(difference(&backend, &gl_frame), 0, "clean, rotate {rotate}");
            assert_eq!(backend.gl.errors.get(), 0, "GL errors");
        }
    }

    #[test]
    fn effect_areas_larger_than_the_texture_limit_are_drawn_in_tiles() {
        let _lock = crate::core::test_lock::lock();
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut backend) = open(1) else {
            return;
        };
        let (glyph, image) = textures();
        let list = DisplayList::from_cmds(&scene(&glyph, &image));
        let effects = screen_effects();
        backend.draw_list(&list);
        let reference = backend.read_pixels();
        backend.set_screen_effects(&effects);
        backend.draw_list(&list);
        backend.apply_screen_effects();
        let whole = backend.read_pixels();
        assert_ne!(whole, reference);
        // a 16-texel limit: the 64x48 area in 4x3 tiles
        if let Some(pass) = backend.effect_pass.take() {
            pass.delete(&backend.gl);
        }
        let mut pass = effects::EffectPass::new(&backend.gl);
        pass.max_size = 16;
        backend.cache.texture = Some(pass.texture);
        backend.effect_pass = Some(pass);
        backend.draw_list(&list);
        backend.apply_screen_effects();
        assert_eq!(backend.read_pixels(), whole);
        // through ES's plain RGBA upload (GLES 1 without the BGRA
        // extension), whatever the context supports
        backend.rgba_upload = RgbaUpload::Convert;
        backend.draw_list(&list);
        backend.apply_screen_effects();
        assert_eq!(backend.read_pixels(), whole);
        assert_eq!(backend.gl.errors.get(), 0, "GL errors");
    }

    #[test]
    fn frames_equal_to_the_one_on_display_are_not_drawn_again() {
        // the window icon is read through ResourceManager (global state)
        let _lock = crate::core::test_lock::lock();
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
        // the window icon is read through ResourceManager (global state)
        let _lock = crate::core::test_lock::lock();
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut backend) = open(0) else {
            return;
        };
        let (glyph, image) = textures();
        backend.draw(&scene(&glyph, &image));
        assert!(glyph.gpu_handle().is_some() && image.gpu_handle().is_some());

        // Growing the atlas re-uploads it (`updateTexture`): only the
        // changed texels, the others are kept.
        glyph.update(2, 0, 2, 1, &[255, 255]);
        let updated = scene(&glyph, &image);
        backend.draw(&updated);
        assert_matches_software(&backend, &software_frame(&updated), "updated atlas");
        // two updates between frames (their bounding rectangle), one of an
        // RGBA texture inside a row
        glyph.update(0, 1, 1, 1, &[0]);
        glyph.update(3, 1, 1, 1, &[200]);
        image.update(1, 1, 1, 1, &[0, 255, 255, 255]);
        assert_eq!(glyph.dirty_rect(), Rect::new(0, 1, 4, 1));
        assert_eq!(image.dirty_rect(), Rect::new(1, 1, 1, 1));
        let partial = scene(&glyph, &image);
        backend.draw(&partial);
        assert!(glyph.dirty_rect().is_empty() && image.dirty_rect().is_empty());
        assert_matches_software(&backend, &software_frame(&partial), "partial updates");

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
        drop((updated, partial, converted, glyph, image, glyph2, image2));
        assert_eq!(backend.graveyard.borrow().len(), 4);
        backend.draw(&[]);
        assert!(backend.graveyard.borrow().is_empty());
        assert_eq!(backend.gl.errors.get(), 0, "GL errors");
    }
}
