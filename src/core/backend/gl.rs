//! `backend::gl`: OpenGL 2.1 / OpenGL ES 2.0 renderer backend. Not an ES
//! file: it ports the API-specific half of `es-core/src/renderers`
//! (`Renderer_GL21.cpp`, `Renderer_GLES20.cpp`) plus the projection and
//! viewport set up by `Renderer::init` (`Renderer.cpp`).
//!
//! ES issues one `glBufferData` + `glDrawArrays` per draw call. Here the
//! whole display list of a frame is known at `swapBuffers` time, so:
//! * the vertices of the frame are converted once and uploaded with a
//!   single `glBufferData`;
//! * consecutive commands sharing primitive, texture, blend factors and clip
//!   rectangle become one `glDrawArrays` (triangle strips are joined with
//!   degenerate triangles);
//! * GL state (program, texture, blend function, scissor) is only changed
//!   when it differs from the previous batch.
//!
//! The shaders are `Renderer_GLES20`'s, compiled for GLSL 1.10 (desktop GL
//! 2.1) or GLSL ES 1.00. ES's GLES20 renderer expands alpha textures to
//! `GL_LUMINANCE_ALPHA` (white + alpha); here they stay one byte per texel
//! (`GL_ALPHA`) and a second fragment shader produces the same white +
//! alpha texel. Untextured draws (ES binds a 1x1 white texture) use a third
//! shader without the texture fetch; the result is identical.
//!
//! Textures are uploaded lazily, the first time a command uses them, and
//! refreshed when [`Texture::version`] changed (glyphs added to a font
//! atlas): only the rectangle changed since ([`Texture::dirty_rect`]) is
//! uploaded, with one `glTexSubImage2D` as ES's `updateTexture`. Dropping
//! a [`Texture`] doesn't touch GL: its name is queued and deleted at the
//! start of the next frame.
//!
//! Batocera themes' screen effects and the frame read-back for the menu
//! background are in [`screen_effects`]; the vertex layout, batching and
//! GL geometry shared with the other GPU backends in [`super::gpu`].

#![allow(unsafe_code)]

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use glow::HasContext;
use log::{error, info, warn};
use sdl2::VideoSubsystem;
use sdl2::video::{GLContext, GLProfile};

use super::gpu::{
    Batch, GpuVertex, VERTEX_COL, VERTEX_POS, VERTEX_STRIDE, VERTEX_TEX, argb_to_rgba,
    build_batches, gather_region, projection, scissor, set_swap_interval, to_gl_rect, vertex_bytes,
    viewport, words_as_bytes,
};
use super::sdl::SdlDisplay;
use crate::core::renderer::effects::ScreenEffectRegion;
use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, GpuHandle, Pixels, Primitive, Rect, Swap, Texture,
    TextureType,
};

mod screen_effects;

/// The backend's GL context, current on this thread: [`CurrentGl::new`]
/// makes it current, and the program never makes another one current
/// while the backend lives (a backend's `Drop` makes its own current
/// again first). Any GL call through it is then made with a current
/// context, so the helpers taking a `&CurrentGl` (shader programs, the
/// screen effects) are safe functions; the backend's own GL calls stay in
/// `unsafe` blocks only because `glow`'s methods are all `unsafe fn`. Not
/// `Send`: a context is current on one thread.
pub(super) struct CurrentGl {
    gl: glow::Context,
    _thread: PhantomData<*const ()>,
}

impl CurrentGl {
    /// Makes `context` current on this thread and loads its functions.
    fn new(display: &SdlDisplay, context: &GLContext) -> Result<Self, String> {
        display.window.gl_make_current(context)?;
        // SAFETY: the context was just made current on this thread.
        let gl = unsafe {
            glow::Context::from_loader_function(|s| display.video.gl_get_proc_address(s).cast())
        };
        Ok(Self {
            gl,
            _thread: PhantomData,
        })
    }
}

impl Deref for CurrentGl {
    type Target = glow::Context;

    fn deref(&self) -> &glow::Context {
        &self.gl
    }
}

// ---------------------------------------------------------------------------
// Shaders (Renderer_GLES20::setupShaders)

const VERTEX_SHADER: &str = "\
uniform   mat4 u_mvp; \n\
attribute vec2 a_pos; \n\
attribute vec2 a_tex; \n\
attribute vec4 a_col; \n\
varying   vec2 v_tex; \n\
varying   vec4 v_col; \n\
void main(void)                                     \n\
{                                                   \n\
    gl_Position = u_mvp * vec4(a_pos.xy, 0.0, 1.0); \n\
    v_tex       = a_tex;                            \n\
    v_col       = a_col;                            \n\
}                                                   \n";

/// ES writes `precision highp float;`, which GLSL 1.10 (desktop GL 2.1)
/// rejects and GLES 2.0 only guarantees when `GL_FRAGMENT_PRECISION_HIGH`.
const FRAGMENT_HEADER: &str = "\
#ifdef GL_ES\n\
#ifdef GL_FRAGMENT_PRECISION_HIGH\n\
precision highp float;\n\
#else\n\
precision mediump float;\n\
#endif\n\
#endif\n";

/// ES's fragment shader, for RGBA textures.
const FRAGMENT_RGBA: &str = "\
uniform   sampler2D u_tex; \n\
varying   vec2      v_tex; \n\
varying   vec4      v_col; \n\
void main(void)                                     \n\
{                                                   \n\
    gl_FragColor = texture2D(u_tex, v_tex) * v_col; \n\
}                                                   \n";

/// `GL_ALPHA` textures sample as `(0, 0, 0, a)`; this yields ES's
/// `GL_LUMINANCE_ALPHA` `(1, 1, 1, a) * v_col`.
const FRAGMENT_ALPHA: &str = "\
uniform   sampler2D u_tex; \n\
varying   vec2      v_tex; \n\
varying   vec4      v_col; \n\
void main(void)                                     \n\
{                                                   \n\
    gl_FragColor = vec4(v_col.rgb, v_col.a * texture2D(u_tex, v_tex).a); \n\
}                                                   \n";

/// `bindTexture(0)` (the white texture): `white * v_col == v_col`.
const FRAGMENT_COLOR: &str = "\
varying   vec4      v_col; \n\
void main(void)                                     \n\
{                                                   \n\
    gl_FragColor = v_col;                           \n\
}                                                   \n";

const ATTRIB_POS: u32 = 0;
const ATTRIB_TEX: u32 = 1;
const ATTRIB_COL: u32 = 2;

// ---------------------------------------------------------------------------
// Pure helpers (unit tested; the vertex layout, batching and GL geometry
// shared with the other GPU backends are in `super::gpu`)

/// `convertBlendFactor`.
pub fn convert_blend_factor(factor: Blend) -> u32 {
    match factor {
        Blend::Zero => glow::ZERO,
        Blend::One => glow::ONE,
        Blend::SrcColor => glow::SRC_COLOR,
        Blend::OneMinusSrcColor => glow::ONE_MINUS_SRC_COLOR,
        Blend::SrcAlpha => glow::SRC_ALPHA,
        Blend::OneMinusSrcAlpha => glow::ONE_MINUS_SRC_ALPHA,
        Blend::DstColor => glow::DST_COLOR,
        Blend::OneMinusDstColor => glow::ONE_MINUS_DST_COLOR,
        Blend::DstAlpha => glow::DST_ALPHA,
        Blend::OneMinusDstAlpha => glow::ONE_MINUS_DST_ALPHA,
    }
}

// ---------------------------------------------------------------------------
// Context setup

/// `Renderer_GL21::setupWindow` / `Renderer_GLES20::setupWindow`: context
/// attributes requested before the window is created.
pub fn setup_window(video: &VideoSubsystem) {
    let attr = video.gl_attr();
    #[cfg(feature = "gles")]
    {
        attr.set_context_profile(GLProfile::GLES);
        attr.set_context_version(2, 0);
    }
    #[cfg(not(feature = "gles"))]
    {
        // As ES: a "core" 2.1 context. Profiles only exist from GL 3.2, so
        // drivers hand out a legacy 2.1 context.
        attr.set_context_profile(GLProfile::Core);
        attr.set_context_version(2, 1);
    }
    attr.set_red_size(8);
    attr.set_green_size(8);
    attr.set_blue_size(8);
    attr.set_depth_size(24);
    attr.set_double_buffer(true);
    attr.set_accelerated_visual(true);
}

/// Logs a shader/program info log the way `setupShaders` does.
fn log_info(what: &str, ok: bool, log: &str) {
    if log.len() <= 1 {
        return;
    }
    if !ok {
        error!("GLSL {what} Error\n{log}");
    } else if log.contains("WARNING") || log.contains("warning") || log.contains("Warning") {
        warn!("GLSL {what} Warning\n{log}");
    } else {
        info!("GLSL {what} Message\n{log}");
    }
}

/// Compiles and links one program with the attribute locations shared by
/// all programs (so one set of vertex attribute pointers serves them all).
fn build_program(
    gl: &CurrentGl,
    fragment_body: &str,
    mvp: &[f32; 16],
) -> Result<glow::Program, String> {
    // SAFETY: (whole body) the context is current (`CurrentGl`).
    unsafe {
        let vs = gl.create_shader(glow::VERTEX_SHADER)?;
        gl.shader_source(vs, VERTEX_SHADER);
        gl.compile_shader(vs);
        let ok = gl.get_shader_compile_status(vs);
        log_info("Vertex Compile", ok, &gl.get_shader_info_log(vs));

        let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
        gl.shader_source(fs, &format!("{FRAGMENT_HEADER}{fragment_body}"));
        gl.compile_shader(fs);
        let ok = gl.get_shader_compile_status(fs);
        log_info("Fragment Compile", ok, &gl.get_shader_info_log(fs));

        let program = gl.create_program()?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.bind_attrib_location(program, ATTRIB_POS, "a_pos");
        gl.bind_attrib_location(program, ATTRIB_TEX, "a_tex");
        gl.bind_attrib_location(program, ATTRIB_COL, "a_col");
        gl.link_program(program);
        let ok = gl.get_program_link_status(program);
        log_info("Link", ok, &gl.get_program_info_log(program));
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !ok {
            gl.delete_program(program);
            return Err("GLSL link error".into());
        }

        gl.use_program(Some(program));
        let mvp_uniform = gl.get_uniform_location(program, "u_mvp");
        gl.uniform_matrix_4_f32_slice(mvp_uniform.as_ref(), false, mvp);
        if let Some(tex_uniform) = gl.get_uniform_location(program, "u_tex") {
            gl.uniform_1_i32(Some(&tex_uniform), 0);
        }
        Ok(program)
    }
}

/// `Renderer::init`'s viewport and projection for a window of another size
/// (the program in use changes).
#[cfg(not(feature = "mister-system"))]
fn set_projection(
    gl: &CurrentGl,
    programs: &[glow::Program],
    geometry: &crate::core::renderer::Geometry,
) {
    let mvp = projection(geometry);
    let vp = to_gl_rect(viewport(geometry), geometry.window_height);
    // SAFETY: the context is current (`CurrentGl`), which made `programs`.
    unsafe {
        for &program in programs {
            gl.use_program(Some(program));
            let uniform = gl.get_uniform_location(program, "u_mvp");
            gl.uniform_matrix_4_f32_slice(uniform.as_ref(), false, &mvp);
        }
        gl.viewport(vp.x, vp.y, vp.w, vp.h);
    }
}

// ---------------------------------------------------------------------------
// Textures

static NEXT_CONTEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A GL texture name. Dropping it only queues the name: the GL context may
/// not be current (or may be gone) when a [`Texture`] is dropped.
struct GlName {
    name: glow::Texture,
    /// The backend (GL context) the name belongs to.
    context: u64,
    /// Its filters are Batocera's `GL_LINEAR` both ways ([`DrawCmd`]'s
    /// `smooth`), else ES's (the texture's own).
    smooth: Cell<bool>,
    graveyard: Rc<RefCell<Vec<glow::Texture>>>,
}

impl Drop for GlName {
    fn drop(&mut self) {
        self.graveyard.borrow_mut().push(self.name);
    }
}

/// The [`GpuHandle`] stored in a [`Texture`]. Shared so the version can be
/// bumped (by replacing the handle) without deleting the GL texture.
struct GlTexture(Rc<GlName>);

impl GpuHandle for GlTexture {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// How RGBA texels (`0xAARRGGBB` words) reach GL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RgbaUpload {
    /// Desktop GL: `GL_BGRA` + `GL_UNSIGNED_INT_8_8_8_8_REV`, no conversion.
    BgraRev,
    /// GLES with `GL_EXT_texture_format_BGRA8888` on little-endian: the
    /// words are `b, g, r, a` bytes.
    BgraExt,
    /// Plain GLES 2.0: converted to `r, g, b, a` bytes.
    Convert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shader {
    Color = 0,
    Rgba = 1,
    Alpha = 2,
}

/// GL state as last set, to skip redundant calls.
#[derive(Default)]
struct StateCache {
    program: Option<Shader>,
    texture: Option<glow::Texture>,
    blend: Option<(Blend, Blend)>,
    /// `None`: unknown; `Some(None)`: scissor test disabled.
    scissor: Option<Option<Rect>>,
}

/// Scratch buffers above this size are released after use.
const SCRATCH_KEEP: usize = 4 << 20;

// ---------------------------------------------------------------------------
// Backend

/// The OpenGL renderer: draws the display list into the SDL window.
pub struct GlBackend {
    gl: CurrentGl,
    programs: [glow::Program; 3],
    buffer: glow::Buffer,
    id: u64,
    graveyard: Rc<RefCell<Vec<glow::Texture>>>,
    rgba_upload: RgbaUpload,
    verts: Vec<GpuVertex>,
    batches: Vec<Batch>,
    scratch: Vec<u8>,
    scratch_words: Vec<u32>,
    cache: StateCache,
    /// Texture uploads and their texel bytes, refreshes and their texel
    /// bytes, and the bytes of the refreshes had they uploaded the whole
    /// texture (logged when the backend is dropped; profiling builds).
    #[cfg(feature = "perf-stats")]
    uploads: [u64; 5],
    /// What a swap does: [`Swap::Synced`] with a `VSync` swap interval,
    /// [`Swap::Presented`] without.
    swap: Swap,
    /// What the last frame did ([`Backend::last_swap`]).
    last_swap: Swap,
    /// The window shows the last frame handed to the backend (false until
    /// the first one is swapped in).
    shown: bool,
    /// The screen effects of the frames (batocera themes' `screenshader`
    /// elements; empty otherwise), applied after the display list.
    effects: Vec<ScreenEffectRegion>,
    /// The effects changed since the frame on display was drawn.
    effects_changed: bool,
    /// Their programs and copy texture, while there are effects.
    effect_pass: Option<screen_effects::EffectPass>,
    /// Setting the effects up failed: not retried (the frames are shown
    /// without them).
    effects_failed: bool,
    /// The frame's alpha is the window's: kept through the blending.
    transparent: bool,
    // Drop order: the context goes before the window (`destroyContext`, then
    // `SDL_DestroyWindow`).
    _context: GLContext,
    display: SdlDisplay,
}

impl GlBackend {
    /// `createContext` + `setIcon` + `setSwapInterval`, then `Renderer::init`
    /// (viewport, projection, first `swapBuffers`). `transparent`: the
    /// window shows what is under it where nothing is drawn (Batocera's
    /// control center over a game).
    pub fn new(mut display: SdlDisplay, vsync: bool, transparent: bool) -> Result<Self, String> {
        let context = display.window.gl_create_context().map_err(|e| {
            error!("Error creating GL context!\n\t{e}");
            format!("Error creating GL context: {e}")
        })?;
        let gl = CurrentGl::new(&display, &context)?;

        // SAFETY: (all GL calls below) the context is current.
        let (programs, buffer, rgba_upload) = unsafe {
            let vendor = gl.get_parameter_string(glow::VENDOR);
            let renderer = gl.get_parameter_string(glow::RENDERER);
            let version = gl.get_parameter_string(glow::VERSION);
            info!("GL vendor:   {vendor}");
            info!("GL renderer: {renderer}");
            info!("GL version:  {version}");
            info!("Checking available OpenGL extensions...");
            let npot = gl
                .supported_extensions()
                .iter()
                .any(|e| e.contains("ARB_texture_non_power_of_two"));
            info!(
                " ARB_texture_non_power_of_two: {}",
                if npot { "ok" } else { "MISSING" }
            );

            let rgba_upload = if !gl.version().is_embedded {
                RgbaUpload::BgraRev
            } else if cfg!(target_endian = "little")
                && gl
                    .supported_extensions()
                    .contains("GL_EXT_texture_format_BGRA8888")
            {
                RgbaUpload::BgraExt
            } else {
                RgbaUpload::Convert
            };

            // setupShaders
            let mvp = projection(&display.geometry);
            let programs = [
                build_program(&gl, FRAGMENT_COLOR, &mvp)?,
                build_program(&gl, FRAGMENT_RGBA, &mvp)?,
                build_program(&gl, FRAGMENT_ALPHA, &mvp)?,
            ];

            // setupVertexBuffer; the attribute pointers refer to the buffer
            // object, which keeps them valid across glBufferData calls.
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            let stride = VERTEX_STRIDE as i32;
            gl.enable_vertex_attrib_array(ATTRIB_POS);
            gl.enable_vertex_attrib_array(ATTRIB_TEX);
            gl.enable_vertex_attrib_array(ATTRIB_COL);
            gl.vertex_attrib_pointer_f32(
                ATTRIB_POS,
                2,
                glow::FLOAT,
                false,
                stride,
                VERTEX_POS as i32,
            );
            gl.vertex_attrib_pointer_f32(
                ATTRIB_TEX,
                2,
                glow::FLOAT,
                false,
                stride,
                VERTEX_TEX as i32,
            );
            gl.vertex_attrib_pointer_f32(
                ATTRIB_COL,
                4,
                glow::UNSIGNED_BYTE,
                true,
                stride,
                VERTEX_COL as i32,
            );

            let alpha = if transparent { 0.0 } else { 1.0 };
            gl.clear_color(0.0, 0.0, 0.0, alpha);
            gl.active_texture(glow::TEXTURE0);
            gl.enable(glow::BLEND);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);

            // Renderer::init: setViewport
            let vp = to_gl_rect(viewport(&display.geometry), display.geometry.window_height);
            gl.viewport(vp.x, vp.y, vp.w, vp.h);

            (programs, buffer, rgba_upload)
        };

        display.set_icon();
        let synced = set_swap_interval(&display.video, vsync);

        let mut backend = Self {
            gl,
            programs,
            buffer,
            id: NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed),
            graveyard: Rc::new(RefCell::new(Vec::new())),
            rgba_upload,
            verts: Vec::new(),
            batches: Vec::new(),
            scratch: Vec::new(),
            scratch_words: Vec::new(),
            cache: StateCache::default(),
            #[cfg(feature = "perf-stats")]
            uploads: [0; 5],
            swap: if synced {
                Swap::Synced
            } else {
                Swap::Presented
            },
            last_swap: Swap::Unchanged,
            shown: false,
            effects: Vec::new(),
            effects_changed: false,
            effect_pass: None,
            effects_failed: false,
            transparent,
            _context: context,
            display,
        };
        // Renderer::init ends with swapBuffers(): present a black frame.
        backend.render(&[], true);
        Ok(backend)
    }

    /// Deletes the GL textures of dropped [`Texture`]s.
    fn collect_garbage(&mut self) {
        let dead = std::mem::take(&mut *self.graveyard.borrow_mut());
        if dead.is_empty() {
            return;
        }
        for name in dead {
            // SAFETY: the context is current; `name` was created by it.
            unsafe { self.gl.delete_texture(name) };
        }
        // Names may be recycled by the next glGenTextures.
        self.cache.texture = None;
    }

    fn bind_name(&mut self, name: glow::Texture) {
        if self.cache.texture != Some(name) {
            // SAFETY: the context is current.
            unsafe { self.gl.bind_texture(glow::TEXTURE_2D, Some(name)) };
            self.cache.texture = Some(name);
        }
    }

    /// `glTexParameter` of the bound texture's filters: ES's
    /// (`createTexture`: `GL_LINEAR` minification for images, `GL_NEAREST`
    /// for font atlases, `GL_NEAREST` magnification), or Batocera's
    /// `GL_LINEAR` both ways for a texture it creates `linear` (`smooth`).
    fn set_filters(&self, tex: &Texture, smooth: bool) {
        let min = if smooth || tex.linear() {
            glow::LINEAR
        } else {
            glow::NEAREST
        } as i32;
        let mag = if smooth { glow::LINEAR } else { glow::NEAREST } as i32;
        // SAFETY: the context is current and the texture is bound.
        unsafe {
            let gl = &self.gl;
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, min);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, mag);
        }
    }

    /// `bindTexture`, creating (`createTexture`) or refreshing
    /// (`updateTexture`) the GL texture when needed, with ES's filters or
    /// Batocera's (`smooth`, see [`set_filters`](Self::set_filters)). The
    /// filters are only set again when a texture changes from one to the
    /// other: never with ES's rendering.
    fn bind_texture(&mut self, tex: &Texture, smooth: bool) {
        let current = {
            let handle = tex.gpu_handle();
            handle.as_ref().and_then(|(version, h)| {
                h.as_any()
                    .downcast_ref::<GlTexture>()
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
                    // `updateTexture`: only the texels changed since
                    // (glyphs added to a font atlas)
                    if tex.is_released() {
                        for (r, piece) in tex.take_pending() {
                            let all = Rect::new(0, 0, r.w, r.h);
                            self.upload(tex, &piece, r.w as u32, all, Some(r));
                            tex.recycle(piece);
                        }
                    } else {
                        let r = tex.dirty_rect();
                        self.upload(tex, &tex.pixels(), tex.width(), r, Some(r));
                    }
                    tex.set_gpu_handle(Some(Box::new(GlTexture(name))));
                }
            }
            None => {
                // SAFETY: the context is current.
                let name = match unsafe { self.gl.create_texture() } {
                    Ok(n) => n,
                    Err(e) => {
                        error!("glGenTextures failed: {e}");
                        return;
                    }
                };
                self.bind_name(name);
                let wrap = if tex.repeat() {
                    glow::REPEAT
                } else {
                    glow::CLAMP_TO_EDGE
                } as i32;
                // SAFETY: the context is current and `name` is bound.
                unsafe {
                    let gl = &self.gl;
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap);
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap);
                }
                self.set_filters(tex, smooth);
                let whole = Rect::new(0, 0, tex.width() as i32, tex.height() as i32);
                self.upload(tex, &tex.upload_source(), tex.width(), whole, None);
                tex.set_gpu_handle(Some(Box::new(GlTexture(Rc::new(GlName {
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

    /// `glTexImage2D` of the whole texture (`region == None`), or
    /// `glTexSubImage2D` of `region` (an empty one uploads nothing) into
    /// the bound texture, from the texels `src` of `pixels` (`stride`
    /// texels per row: the texture's, or a pending update's).
    fn upload(
        &mut self,
        tex: &Texture,
        pixels: &Pixels,
        stride: u32,
        src: Rect,
        region: Option<Rect>,
    ) {
        let (w, h) = (tex.width(), tex.height());
        let r = region.unwrap_or(Rect::new(0, 0, w as i32, h as i32));
        if r.is_empty() {
            return;
        }
        let (internal, format, ty, data): (u32, u32, u32, &[u8]) = match pixels {
            Pixels::Alpha(p) => {
                let texels = gather_region(p, stride, src, &mut self.scratch);
                (glow::ALPHA, glow::ALPHA, glow::UNSIGNED_BYTE, texels)
            }
            Pixels::Rgba(p) => {
                let texels = gather_region(p, stride, src, &mut self.scratch_words);
                match self.rgba_upload {
                    RgbaUpload::BgraRev => (
                        glow::RGBA,
                        glow::BGRA,
                        glow::UNSIGNED_INT_8_8_8_8_REV,
                        words_as_bytes(texels),
                    ),
                    RgbaUpload::BgraExt => (
                        glow::BGRA,
                        glow::BGRA,
                        glow::UNSIGNED_BYTE,
                        words_as_bytes(texels),
                    ),
                    RgbaUpload::Convert => {
                        argb_to_rgba(texels, &mut self.scratch);
                        (glow::RGBA, glow::RGBA, glow::UNSIGNED_BYTE, &self.scratch)
                    }
                }
            }
        };
        // GL reads `r.w * r.h` texels of the format from `data`
        // (`UNPACK_ALIGNMENT` is 1): a short slice must not be read past
        let bpp = if format == glow::ALPHA { 1 } else { 4 };
        assert!(
            data.len() >= r.w as usize * r.h as usize * bpp,
            "texture upload of {}x{} texels from {} bytes",
            r.w,
            r.h,
            data.len()
        );
        let data = glow::PixelUnpackData::Slice(Some(data));
        // SAFETY: the context is current, the texture is bound and `data`
        // holds at least the `r.w * r.h` texels of the declared format
        // (asserted above).
        unsafe {
            if region.is_some() {
                self.gl
                    .tex_sub_image_2d(glow::TEXTURE_2D, 0, r.x, r.y, r.w, r.h, format, ty, data);
            } else {
                self.gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    internal as i32,
                    r.w,
                    r.h,
                    0,
                    format,
                    ty,
                    data,
                );
            }
        }
        #[cfg(feature = "perf-stats")]
        {
            let bpp = if tex.kind() == TextureType::Rgba {
                4
            } else {
                1
            };
            let bytes = (r.w * r.h) as u64 * bpp;
            self.uploads[0] += 1;
            self.uploads[1] += bytes;
            if region.is_some() {
                self.uploads[2] += 1;
                self.uploads[3] += bytes;
                self.uploads[4] += u64::from(w * h) * bpp;
            }
        }
        if self.scratch.capacity() > SCRATCH_KEEP {
            self.scratch = Vec::new();
        }
        if self.scratch_words.capacity() * 4 > SCRATCH_KEEP {
            self.scratch_words = Vec::new();
        }
    }

    fn use_program(&mut self, shader: Shader) {
        if self.cache.program != Some(shader) {
            // SAFETY: the context is current; the program is ours.
            unsafe { self.gl.use_program(Some(self.programs[shader as usize])) };
            self.cache.program = Some(shader);
        }
    }

    fn set_blend(&mut self, src: Blend, dst: Blend) {
        if self.cache.blend != Some((src, dst)) {
            let (s, d) = (convert_blend_factor(src), convert_blend_factor(dst));
            // SAFETY: the context is current.
            unsafe {
                if self.transparent {
                    let left = glow::ONE_MINUS_SRC_ALPHA;
                    self.gl.blend_func_separate(s, d, glow::ONE, left);
                } else {
                    self.gl.blend_func(s, d);
                }
            };
            self.cache.blend = Some((src, dst));
        }
    }

    /// `setScissor`.
    fn set_scissor(&mut self, s: Option<Rect>) {
        if self.cache.scissor == Some(s) {
            return;
        }
        let enabled = matches!(self.cache.scissor, Some(Some(_)));
        // SAFETY: the context is current.
        unsafe {
            match s {
                None => self.gl.disable(glow::SCISSOR_TEST),
                Some(r) => {
                    self.gl.scissor(r.x, r.y, r.w, r.h);
                    if !enabled {
                        self.gl.enable(glow::SCISSOR_TEST);
                    }
                }
            }
        }
        self.cache.scissor = Some(s);
    }

    /// Draws a display list into the back buffer (everything `render` does
    /// but the swap).
    fn draw(&mut self, list: &DisplayList) {
        self.collect_garbage();
        build_batches(list, &mut self.verts, &mut self.batches);
        let cmds = list.cmds();

        // swapBuffers' glClear, with the scissor test off (ES's clip stack
        // is empty at that point).
        self.set_scissor(None);
        // SAFETY: the context is current; the vertex buffer is bound.
        unsafe {
            self.gl
                .clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            if !self.verts.is_empty() {
                self.gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    vertex_bytes(&self.verts),
                    glow::STREAM_DRAW,
                );
            }
        }

        let geometry = self.display.geometry;
        for i in 0..self.batches.len() {
            let batch = self.batches[i];
            let cmd = &cmds[batch.cmd];
            let shader = match &cmd.texture {
                None => Shader::Color,
                Some(tex) => {
                    self.bind_texture(tex, cmd.smooth);
                    match tex.kind() {
                        TextureType::Rgba => Shader::Rgba,
                        TextureType::Alpha => Shader::Alpha,
                    }
                }
            };
            self.use_program(shader);
            self.set_blend(cmd.src, cmd.dst);
            self.set_scissor(scissor(cmd.clip, &geometry));
            let mode = match batch.mode {
                Primitive::TriangleStrip => glow::TRIANGLE_STRIP,
                Primitive::Lines => glow::LINES,
            };
            // SAFETY: the context is current; the range lies within the
            // vertex buffer uploaded above.
            unsafe {
                self.gl
                    .draw_arrays(mode, batch.first as i32, batch.count as i32)
            };
        }
    }

    /// Applies the screen effects to the frame in the back buffer
    /// (`screen_effects`), setting their programs up on first use.
    fn apply_screen_effects(&mut self) {
        if self.effects.is_empty() || self.effects_failed {
            return;
        }
        let g = self.display.geometry;
        if self.effect_pass.is_none() {
            match screen_effects::EffectPass::new(&self.gl, &g) {
                Ok(pass) => self.effect_pass = Some(pass),
                Err(e) => {
                    error!("GL: screen effects unavailable: {e}");
                    self.effects_failed = true;
                    self.cache = StateCache::default();
                    return;
                }
            }
        }
        let Some(pass) = self.effect_pass.as_mut() else {
            return;
        };
        pass.apply(&self.gl, &self.effects, &g);
        // program, texture and scissor were changed behind the cache
        self.cache = StateCache {
            blend: self.cache.blend,
            scissor: Some(None),
            ..StateCache::default()
        };
    }

    /// Reads back the window's back buffer as bottom-up RGBA rows (tests).
    #[cfg(test)]
    fn read_pixels(&self) -> Vec<u8> {
        let g = self.display.geometry;
        let mut out = vec![0u8; (g.window_width * g.window_height * 4) as usize];
        // SAFETY: the context is current; `out` fits the requested area.
        unsafe {
            self.gl.finish();
            self.gl.read_pixels(
                0,
                0,
                g.window_width,
                g.window_height,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut out)),
            );
        }
        out
    }
}

impl Backend for GlBackend {
    #[cfg(not(feature = "mister-system"))]
    fn resize(&mut self, geometry: crate::core::renderer::Geometry) {
        self.display.geometry = geometry;
        set_projection(&self.gl, &self.programs, &geometry);
        // (the program in use changed behind the cache)
        self.cache = StateCache::default();
        // (sized for the old window)
        self.effects_failed = true;
        self.effects.clear();
    }

    /// Batocera's `GLES20Renderer::getDriverInformation` (`OPENGL ES 2.0`)
    /// and `OpenGL21Renderer`'s (`OPENGL 2.1`): the API, then the driver's
    /// vendor, renderer, version and shading language version when it
    /// gives them (this renderer draws with shaders on both).
    fn driver_information(&mut self) -> Vec<(String, String)> {
        let api = if self.gl.version().is_embedded {
            "OPENGL ES 2.0"
        } else {
            "OPENGL 2.1"
        };
        let mut info = vec![("GRAPHICS API".to_owned(), api.to_owned())];
        for (label, name) in [
            ("VENDOR", glow::VENDOR),
            ("RENDERER", glow::RENDERER),
            ("VERSION", glow::VERSION),
            ("SHADERS", glow::SHADING_LANGUAGE_VERSION),
        ] {
            // SAFETY: the context is current on the UI thread.
            let value = unsafe { self.gl.get_parameter_string(name) };
            if !value.is_empty() {
                info.push((label.to_owned(), value));
            }
        }
        info
    }

    /// Draws the frame and swaps (`swapBuffers`), repainting everything
    /// like ES; but a frame drawing exactly what the window shows (the same
    /// display list as the previous frame, which was swapped in, and
    /// nothing invalidated the window since: `force`) is neither drawn nor
    /// swapped. Every frame is a whole repaint, so the back buffer's stale
    /// contents (the frame before last, after a swap) never show.
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        if !force && self.shown && !self.effects_changed && list == prev {
            // textures dropped meanwhile are still deleted
            self.collect_garbage();
            self.last_swap = Swap::Unchanged;
            return;
        }
        self.draw(list);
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
                self.cache = StateCache::default();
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
        self.draw(shown);
        let vp = viewport(&g);
        let gl_vp = to_gl_rect(vp, g.window_height);
        let mut rgba = vec![0u8; (vp.w.max(0) * vp.h.max(0) * 4) as usize];
        // SAFETY: the context is current; `rgba` fits the requested area
        // (PACK_ALIGNMENT is 1).
        unsafe {
            self.gl.read_pixels(
                gl_vp.x,
                gl_vp.y,
                gl_vp.w,
                gl_vp.h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut rgba)),
            );
        }
        let frame = screen_effects::readback_to_screen(&rgba, vp, &g);
        drop(rgba);
        f(&frame, g.screen_width, g.screen_height);
        true
    }
}

impl Drop for GlBackend {
    fn drop(&mut self) {
        #[cfg(feature = "perf-stats")]
        info!(
            "GL texture uploads: {} ({} texel bytes), of which refreshes: {} ({} bytes, {} as whole textures)",
            self.uploads[0], self.uploads[1], self.uploads[2], self.uploads[3], self.uploads[4]
        );
        // Names still referenced by live `Texture`s become stale with the
        // context; those handles are recognized by their context id and
        // re-created by the next backend.
        // Another backend may have made its own context current meanwhile:
        // never delete names in someone else's context.
        if self.display.window.gl_make_current(&self._context).is_err() {
            return;
        }
        self.collect_garbage();
        if let Some(pass) = self.effect_pass.take() {
            pass.delete(&self.gl);
        }
        // SAFETY: this backend's context was made current above (it is
        // dropped after this).
        unsafe {
            for p in self.programs {
                self.gl.delete_program(p);
            }
            self.gl.delete_buffer(self.buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "sdl-bundled")]
    use crate::core::math::Vec2;
    #[cfg(feature = "sdl-bundled")]
    use crate::core::renderer::{TextureRef, Vertex};

    #[cfg(feature = "sdl-bundled")]
    fn vert(x: f32, y: f32) -> Vertex {
        Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), 0xFFFF_FFFF)
    }

    #[cfg(feature = "sdl-bundled")]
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
    fn blend_factors_map_to_gl() {
        assert_eq!(convert_blend_factor(Blend::Zero), 0);
        assert_eq!(convert_blend_factor(Blend::One), 1);
        assert_eq!(convert_blend_factor(Blend::SrcAlpha), 0x0302);
        assert_eq!(convert_blend_factor(Blend::OneMinusSrcAlpha), 0x0303);
        assert_eq!(convert_blend_factor(Blend::DstColor), 0x0306);
        assert_eq!(convert_blend_factor(Blend::OneMinusDstAlpha), 0x0305);
    }

    /// Renders through a real GL context when SDL is linked (bundled) and
    /// an offscreen EGL driver is available; skipped otherwise.
    #[cfg(feature = "sdl-bundled")]
    #[test]
    fn renders_through_an_offscreen_context() {
        use crate::core::backend::sdl::tests::{SDL_LOCK, test_config};
        // the window icon is read through ResourceManager (global state)
        let _lock = crate::core::test_lock::lock();
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        sdl2::hint::set_with_priority("SDL_VIDEODRIVER", "offscreen", &sdl2::hint::Hint::Override);
        let mut config = test_config(crate::core::backend::RendererKind::OpenGl);
        config.window_width = 64;
        config.window_height = 48;
        let display = match SdlDisplay::open(&config, true, setup_window) {
            Ok(d) => d,
            Err(e) => {
                crate::test_support::skip("gl", format_args!("no offscreen SDL display ({e})"));
                return;
            }
        };
        let mut backend = match GlBackend::new(display, false, false) {
            Ok(b) => b,
            Err(e) => {
                crate::test_support::skip("gl", format_args!("no offscreen GL context ({e})"));
                return;
            }
        };
        // SAFETY: the backend's context is current.
        let (renderer, version) = unsafe {
            (
                backend.gl.get_parameter_string(glow::RENDERER),
                backend.gl.get_parameter_string(glow::VERSION),
            )
        };
        eprintln!(
            "offscreen GL: {renderer} / {version} / {:?}",
            backend.rgba_upload
        );

        // A red quad over the left half, a 2x1 alpha texture (white glyph
        // tinted green) at (40, 10)-(48, 18), clipped to x < 44.
        let quad = |x0: f32, y0: f32, x1: f32, y1: f32, col: u32| {
            vec![
                Vertex::new(Vec2::new(x0, y0), Vec2::new(0.0, 0.0), col),
                Vertex::new(Vec2::new(x0, y1), Vec2::new(0.0, 1.0), col),
                Vertex::new(Vec2::new(x1, y0), Vec2::new(1.0, 0.0), col),
                Vertex::new(Vec2::new(x1, y1), Vec2::new(1.0, 1.0), col),
            ]
        };
        let full = Rect::new(0, 0, 64, 48);
        let glyph = Texture::new(TextureType::Alpha, false, false, 2, 1, Some(&[255, 0]));
        let mut red = cmd(Primitive::TriangleStrip, 0, None, full);
        red.verts = quad(0.0, 0.0, 32.0, 48.0, 0xFF00_00FF);
        let mut green = cmd(
            Primitive::TriangleStrip,
            0,
            Some(glyph.clone()),
            Rect::new(0, 0, 44, 48),
        );
        green.verts = quad(40.0, 10.0, 48.0, 18.0, 0x00FF_00FF);
        backend.draw(&DisplayList::from_cmds(&[red.clone(), green.clone()]));

        let px = backend.read_pixels();
        let at = |x: usize, y: usize| {
            let i = ((47 - y) * 64 + x) * 4; // bottom-up rows
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        assert_eq!(at(5, 5)[..3], [255, 0, 0]);
        assert_eq!(at(50, 5)[..3], [0, 0, 0]);
        assert_eq!(at(41, 12)[..3], [0, 255, 0], "alpha texel 255 -> tint");
        assert_eq!(at(45, 12)[..3], [0, 0, 0], "clipped by the scissor");
        assert!(glyph.gpu_handle().is_some());

        // Growing the atlas uploads the changed texel: the right texel
        // becomes opaque, the left one is kept.
        glyph.update(1, 0, 1, 1, &[255]);
        assert_eq!(glyph.dirty_rect(), Rect::new(1, 0, 1, 1));
        backend.draw(&DisplayList::from_cmds(&[red.clone(), green.clone()]));
        assert!(glyph.dirty_rect().is_empty());
        let px = backend.read_pixels();
        let i = ((47 - 12) * 64 + 43) * 4;
        assert_eq!(px[i..i + 3], [0, 255, 0]);
        let i = ((47 - 12) * 64 + 41) * 4;
        assert_eq!(px[i..i + 3], [0, 255, 0]);
        // and only it
        glyph.update(0, 0, 1, 1, &[0]);
        backend.draw(&DisplayList::from_cmds(&[red, green]));
        let px = backend.read_pixels();
        let i = ((47 - 12) * 64 + 41) * 4;
        assert_eq!(px[i..i + 3], [0, 0, 0]);
        let i = ((47 - 12) * 64 + 43) * 4;
        assert_eq!(px[i..i + 3], [0, 255, 0]);

        // RGBA textures, through the context's upload path and through the
        // plain GLES 2.0 conversion.
        for (upload, rgba, expected) in [
            (backend.rgba_upload, [0u8, 0, 255, 255], [0u8, 0, 255]),
            (RgbaUpload::Convert, [255, 255, 0, 255], [255, 255, 0]),
        ] {
            backend.rgba_upload = upload;
            let tex = Texture::new(TextureType::Rgba, false, false, 1, 1, Some(&rgba));
            let mut c = cmd(Primitive::TriangleStrip, 0, Some(tex), full);
            c.verts = quad(50.0, 30.0, 60.0, 40.0, 0xFFFF_FFFF);
            backend.draw(&DisplayList::from_cmds(&[c]));
            let px = backend.read_pixels();
            let i = ((47 - 35) * 64 + 55) * 4;
            assert_eq!(px[i..i + 3], expected, "{upload:?}");
        }

        // Dropping the texture queues its name; the next frame deletes it.
        backend.draw(&DisplayList::from_cmds(&[]));
        backend.graveyard.borrow_mut().clear();
        drop(glyph);
        assert_eq!(backend.graveyard.borrow().len(), 1);
        backend.draw(&DisplayList::from_cmds(&[]));
        assert!(backend.graveyard.borrow().is_empty());

        // Without VSync a swap presents without waiting; a frame equal to
        // the one on display is neither drawn nor swapped, unless forced.
        let mut c = cmd(Primitive::TriangleStrip, 0, None, full);
        c.verts = quad(1.0, 1.0, 9.0, 9.0, 0xFFFF_FFFF);
        let first = DisplayList::from_cmds(std::slice::from_ref(&c));
        backend.render_list(&first, &DisplayList::new(), true);
        assert_eq!(backend.last_swap(), Swap::Presented);
        let same = DisplayList::from_cmds(std::slice::from_ref(&c));
        backend.render_list(&same, &first, false);
        assert_eq!(backend.last_swap(), Swap::Unchanged);
        backend.render_list(&same, &first, true);
        assert_eq!(backend.last_swap(), Swap::Presented);
        c.verts = quad(2.0, 1.0, 9.0, 9.0, 0xFFFF_FFFF);
        let moved = DisplayList::from_cmds(std::slice::from_ref(&c));
        backend.render_list(&moved, &same, false);
        assert_eq!(backend.last_swap(), Swap::Presented);
    }
}
