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
//! re-uploaded when [`Texture::version`] changed (glyphs added to a font
//! atlas). Dropping a [`Texture`] doesn't touch GL: its name is queued and
//! deleted at the start of the next frame.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use glow::HasContext;
use log::{error, info, warn};
use sdl2::VideoSubsystem;
use sdl2::video::{GLContext, GLProfile, SwapInterval};

use super::sdl::{SdlDisplay, screen_rect_to_window};
use crate::core::renderer::{
    Backend, Blend, DisplayList, DrawCmd, Geometry, GpuHandle, ListCmd, Pixels, Primitive, Rect,
    Swap, Texture, TextureType, Vertex, same_texture,
};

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
// Pure helpers (unit tested)

/// `Renderer::convertColor`: ES `0xRRGGBBAA` to the bytes `r, g, b, a` that
/// `glVertexAttribPointer(..., 4, GL_UNSIGNED_BYTE, GL_TRUE, ...)` reads
/// (ES builds the `0xAABBGGRR` word, which is these bytes on little-endian
/// machines; this is endian-independent).
pub fn convert_color(color: u32) -> [u8; 4] {
    color.to_be_bytes()
}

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

/// `Renderer::init`'s projection, column-major: `orthoProjection` followed
/// by the `ScreenRotate` rotation and translation. Display-list vertices are
/// already in screen space, so this is the whole MVP (ES multiplies it with
/// the model-view matrix that our renderer applied on the CPU). Rotations
/// use exact quarter-turn coefficients where ES's `sinf`/`cosf` leave
/// ~1e-8 residues.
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

/// The GL scissor box (bottom-left origin) for a command's clip rectangle,
/// or `None` when it covers the whole screen (ES disables the scissor test
/// when the clip stack is empty; the viewport bounds drawing anyway).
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

/// ES's `Renderer::Vertex` as laid out in the vertex buffer: position,
/// texture coordinates, color bytes `r, g, b, a`. 20 bytes, no padding.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuVertex {
    pub pos: [f32; 2],
    pub tex: [f32; 2],
    pub col: [u8; 4],
}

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
/// dropped, as `GL_LINES` ignores it.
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

/// `0xAARRGGBB` texels to `r, g, b, a` bytes (GLES without BGRA uploads).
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

/// `setSwapInterval`. Returns whether the swaps wait for the vertical
/// blank (`VSync` asked for and accepted by the driver).
fn set_swap_interval(video: &VideoSubsystem, vsync: bool) -> bool {
    if vsync {
        // SDL_GL_SetSwapInterval(0) for immediate updates (no vsync, default),
        // 1 for updates synchronized with the vertical retrace,
        // or -1 for late swap tearing.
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
unsafe fn build_program(
    gl: &glow::Context,
    fragment_body: &str,
    mvp: &[f32; 16],
) -> Result<glow::Program, String> {
    // SAFETY (whole body): the caller guarantees a current GL context.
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

// ---------------------------------------------------------------------------
// Textures

static NEXT_CONTEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A GL texture name. Dropping it only queues the name: the GL context may
/// not be current (or may be gone) when a [`Texture`] is dropped.
struct GlName {
    name: glow::Texture,
    /// The backend (GL context) the name belongs to.
    context: u64,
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
    gl: glow::Context,
    programs: [glow::Program; 3],
    buffer: glow::Buffer,
    id: u64,
    graveyard: Rc<RefCell<Vec<glow::Texture>>>,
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
    _context: GLContext,
    display: SdlDisplay,
}

impl GlBackend {
    /// `createContext` + `setIcon` + `setSwapInterval`, then `Renderer::init`
    /// (viewport, projection, first `swapBuffers`).
    pub fn new(mut display: SdlDisplay, vsync: bool) -> Result<Self, String> {
        let context = display.window.gl_create_context().map_err(|e| {
            error!("Error creating GL context!\n\t{e}");
            format!("Error creating GL context: {e}")
        })?;
        display.window.gl_make_current(&context)?;

        // SAFETY: the context created above is current on this thread.
        let gl = unsafe {
            glow::Context::from_loader_function(|s| {
                display.video.gl_get_proc_address(s) as *const _
            })
        };

        // SAFETY (all GL calls below): the context is current.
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
            let stride = std::mem::size_of::<GpuVertex>() as i32;
            gl.enable_vertex_attrib_array(ATTRIB_POS);
            gl.enable_vertex_attrib_array(ATTRIB_TEX);
            gl.enable_vertex_attrib_array(ATTRIB_COL);
            gl.vertex_attrib_pointer_f32(ATTRIB_POS, 2, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(ATTRIB_TEX, 2, glow::FLOAT, false, stride, 8);
            gl.vertex_attrib_pointer_f32(ATTRIB_COL, 4, glow::UNSIGNED_BYTE, true, stride, 16);

            gl.clear_color(0.0, 0.0, 0.0, 1.0);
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
            cache: StateCache::default(),
            swap: if synced {
                Swap::Synced
            } else {
                Swap::Presented
            },
            last_swap: Swap::Unchanged,
            shown: false,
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

    /// `bindTexture`, creating (`createTexture`) or refreshing
    /// (`updateTexture`) the GL texture when needed.
    fn bind_texture(&mut self, tex: &Texture) {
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
                if version != tex.version() {
                    self.upload(tex, true);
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
                let min = if tex.linear() {
                    glow::LINEAR
                } else {
                    glow::NEAREST
                } as i32;
                // SAFETY: the context is current and `name` is bound.
                unsafe {
                    let gl = &self.gl;
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap);
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap);
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, min);
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_MAG_FILTER,
                        glow::NEAREST as i32,
                    );
                }
                self.upload(tex, false);
                tex.set_gpu_handle(Some(Box::new(GlTexture(Rc::new(GlName {
                    name,
                    context: self.id,
                    graveyard: self.graveyard.clone(),
                })))));
            }
        }
    }

    /// `glTexImage2D` (`sub == false`) or a whole-texture `glTexSubImage2D`
    /// of the bound texture.
    fn upload(&mut self, tex: &Texture, sub: bool) {
        let (w, h) = (tex.width() as i32, tex.height() as i32);
        let pixels = tex.pixels();
        let (internal, format, ty, data): (u32, u32, u32, &[u8]) = match &*pixels {
            Pixels::Alpha(p) => (glow::ALPHA, glow::ALPHA, glow::UNSIGNED_BYTE, p),
            Pixels::Rgba(p) => match self.rgba_upload {
                RgbaUpload::BgraRev => (
                    glow::RGBA,
                    glow::BGRA,
                    glow::UNSIGNED_INT_8_8_8_8_REV,
                    words_as_bytes(p),
                ),
                RgbaUpload::BgraExt => (
                    glow::BGRA,
                    glow::BGRA,
                    glow::UNSIGNED_BYTE,
                    words_as_bytes(p),
                ),
                RgbaUpload::Convert => {
                    argb_to_rgba(p, &mut self.scratch);
                    (glow::RGBA, glow::RGBA, glow::UNSIGNED_BYTE, &self.scratch)
                }
            },
        };
        let data = glow::PixelUnpackData::Slice(Some(data));
        // SAFETY: the context is current, the texture is bound and `data`
        // holds exactly `w * h` texels of the declared format.
        unsafe {
            if sub {
                self.gl
                    .tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w, h, format, ty, data);
            } else {
                self.gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    internal as i32,
                    w,
                    h,
                    0,
                    format,
                    ty,
                    data,
                );
            }
        }
        drop(pixels);
        if self.scratch.capacity() > SCRATCH_KEEP {
            self.scratch = Vec::new();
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
            // SAFETY: the context is current.
            unsafe {
                self.gl
                    .blend_func(convert_blend_factor(src), convert_blend_factor(dst))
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
                    self.bind_texture(tex);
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

    /// Reads back the window's back buffer as bottom-up RGBA rows (tests).
    #[cfg(all(test, feature = "sdl-bundled"))]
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
    /// Draws the frame and swaps (`swapBuffers`), repainting everything
    /// like ES; but a frame drawing exactly what the window shows (the same
    /// display list as the previous frame, which was swapped in, and
    /// nothing invalidated the window since: `force`) is neither drawn nor
    /// swapped. Every frame is a whole repaint, so the back buffer's stale
    /// contents (the frame before last, after a swap) never show.
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        if !force && self.shown && list == prev {
            // textures dropped meanwhile are still deleted
            self.collect_garbage();
            self.last_swap = Swap::Unchanged;
            return;
        }
        self.draw(list);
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

impl Drop for GlBackend {
    fn drop(&mut self) {
        // Names still referenced by live `Texture`s become stale with the
        // context; those handles are recognized by their context id and
        // re-created by the next backend.
        // Another backend may have made its own context current meanwhile:
        // never delete names in someone else's context.
        if self.display.window.gl_make_current(&self._context).is_err() {
            return;
        }
        self.collect_garbage();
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
        let c = 0x1122_3344;
        let es = {
            let (r, g, b, a) = (c >> 24, (c >> 16) & 255, (c >> 8) & 255, c & 255);
            (a << 24) | (b << 16) | (g << 8) | r
        };
        assert_eq!(convert_color(c), es.to_le_bytes());
        assert_eq!(convert_color(c), [0x11, 0x22, 0x33, 0x44]);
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

    /// Screen point -> window point (top-left origin) through the MVP and
    /// the viewport, as the GPU does.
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
                let w = screen_rect_to_window(Rect::new(x, y, 1, 1), &g);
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
    fn scissor_follows_set_scissor() {
        let g = geometry(0);
        assert_eq!(scissor(Rect::new(0, 0, 640, 480), &g), None);
        // window y = 20 + 40 = 60 -> GL y = 800 - 60 - 50
        assert_eq!(
            scissor(Rect::new(30, 40, 100, 50), &g),
            Some(Rect::new(40, 690, 100, 50))
        );
        let g = geometry(1);
        let w = screen_rect_to_window(Rect::new(30, 40, 100, 50), &g);
        assert_eq!(
            scissor(Rect::new(30, 40, 100, 50), &g),
            Some(Rect::new(w.x, 800 - w.y - w.h, 50, 100))
        );
    }

    #[test]
    fn gpu_vertex_has_es_layout() {
        assert_eq!(std::mem::size_of::<GpuVertex>(), 20);
        let v = GpuVertex::from(&Vertex::new(
            Vec2::new(1.0, 2.0),
            Vec2::new(0.5, 0.25),
            0xAABB_CCDD,
        ));
        let bytes = vertex_bytes(std::slice::from_ref(&v));
        assert_eq!(&bytes[0..4], &1.0f32.to_ne_bytes());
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
            cmd(Primitive::TriangleStrip, 4, Some(tex.clone()), clip),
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

    /// Renders through a real GL context when SDL is linked (bundled) and
    /// an offscreen EGL driver is available; skipped otherwise.
    #[cfg(feature = "sdl-bundled")]
    #[test]
    fn renders_through_an_offscreen_context() {
        use crate::core::backend::sdl::tests::{SDL_LOCK, test_config};
        let _guard = SDL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        sdl2::hint::set_with_priority("SDL_VIDEODRIVER", "offscreen", &sdl2::hint::Hint::Override);
        let mut config = test_config(crate::core::backend::RendererKind::OpenGl);
        config.window_width = 64;
        config.window_height = 48;
        let display = match SdlDisplay::open(&config, true, setup_window) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skipped: no offscreen SDL display ({e})");
                return;
            }
        };
        let mut backend = match GlBackend::new(display, false) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("skipped: no offscreen GL context ({e})");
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

        // Growing the atlas re-uploads it: the right texel becomes opaque.
        glyph.update(1, 0, 1, 1, &[255]);
        backend.draw(&DisplayList::from_cmds(&[red, green]));
        let px = backend.read_pixels();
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
