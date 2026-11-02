//! Port of `es-core/src/renderers`.
//!
//! ES talks to an immediate-mode GL API (`bindTexture`, `setMatrix`,
//! `drawTriangleStrips`, `pushClipRect`, ...). [`Renderer`] keeps that API but
//! records the calls into a display list; at [`Renderer::swap_buffers`] a
//! [`Backend`] turns the list into pixels:
//!
//! * [`software::SoftwareBackend`] rasterizes on the CPU and only repaints the
//!   area that changed since the previous frame. This is the backend for the
//!   DE10-Nano (MiSTer) and any board without a usable GPU.
//! * an OpenGL / GLES backend (feature `gl`) for machines with a GPU, the
//!   equivalent of ES's `Renderer_GL21` / `Renderer_GLES20`.
//!
//! Conventions kept from GL so component code ports unchanged:
//! * vertex colors are ES colors (`0xRRGGBBAA`); backends convert;
//! * texture row 0 is the first row uploaded and `v = 0` samples it;
//! * magnification is nearest (`GL_TEXTURE_MAG_FILTER` is `GL_NEAREST` in ES).

pub mod effects;
pub mod software;

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

use super::math::{Transform, Vec2, Vec2i};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Blend {
    Zero,
    One,
    SrcColor,
    OneMinusSrcColor,
    SrcAlpha,
    OneMinusSrcAlpha,
    DstColor,
    OneMinusDstColor,
    DstAlpha,
    OneMinusDstAlpha,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureType {
    Rgba,
    Alpha,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    #[must_use]
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    #[must_use]
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        let x1 = (self.x + self.w).max(o.x + o.w);
        let y1 = (self.y + self.h).max(o.y + o.h);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vertex {
    pub pos: Vec2,
    pub tex: Vec2,
    /// ES color, `0xRRGGBBAA`.
    pub col: u32,
}

impl Vertex {
    pub const fn new(pos: Vec2, tex: Vec2, col: u32) -> Self {
        Self { pos, tex, col }
    }
}

/// Texel storage. Alpha textures (font atlases) keep one byte per texel.
pub enum Pixels {
    /// `0xAARRGGBB` per texel.
    Rgba(Vec<u32>),
    Alpha(Vec<u8>),
}

/// Backend-private data attached to a texture (e.g. a GL texture name).
pub trait GpuHandle {
    fn as_any(&self) -> &dyn std::any::Any;
}

static TEXTURE_BYTES: AtomicUsize = AtomicUsize::new(0);

/// A texture: the equivalent of a GL texture object. Pixels live in system
/// RAM; a GPU backend uploads them on first use and caches its handle.
pub struct Texture {
    kind: TextureType,
    linear: bool,
    repeat: bool,
    width: u32,
    height: u32,
    pixels: RefCell<Pixels>,
    /// Bumped on every update so backends notice glyphs added to an atlas.
    version: Cell<u32>,
    /// Box-filtered half-size levels used by the software backend to
    /// minify without aliasing.
    mips: RefCell<Vec<Rc<MipLevel>>>,
    gpu: RefCell<Option<(u32, Box<dyn GpuHandle>)>>,
}

pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

pub type TextureRef = Rc<Texture>;

impl std::fmt::Debug for Texture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Texture")
            .field("kind", &self.kind)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        TEXTURE_BYTES.fetch_sub(self.mem_usage(), Ordering::Relaxed);
    }
}

impl Texture {
    /// `Renderer::createTexture`. `data` holds RGBA or alpha bytes depending
    /// on `kind`; `None` creates a transparent texture.
    pub fn new(
        kind: TextureType,
        linear: bool,
        repeat: bool,
        width: u32,
        height: u32,
        data: Option<&[u8]>,
    ) -> TextureRef {
        let n = width as usize * height as usize;
        let pixels = match kind {
            TextureType::Rgba => {
                let mut p = vec![0u32; n];
                if let Some(d) = data {
                    rgba_into(d, &mut p);
                }
                Pixels::Rgba(p)
            }
            TextureType::Alpha => {
                let mut p = vec![0u8; n];
                if let Some(d) = data {
                    let len = d.len().min(n);
                    p[..len].copy_from_slice(&d[..len]);
                }
                Pixels::Alpha(p)
            }
        };
        let tex = Texture {
            kind,
            linear,
            repeat,
            width,
            height,
            pixels: RefCell::new(pixels),
            version: Cell::new(0),
            mips: RefCell::new(Vec::new()),
            gpu: RefCell::new(None),
        };
        TEXTURE_BYTES.fetch_add(tex.mem_usage(), Ordering::Relaxed);
        Rc::new(tex)
    }

    pub fn kind(&self) -> TextureType {
        self.kind
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn linear(&self) -> bool {
        self.linear
    }

    pub fn repeat(&self) -> bool {
        self.repeat
    }

    pub fn version(&self) -> u32 {
        self.version.get()
    }

    pub fn pixels(&self) -> Ref<'_, Pixels> {
        self.pixels.borrow()
    }

    /// Bytes of texel storage held by this texture.
    pub fn mem_usage(&self) -> usize {
        let bpp = if self.kind == TextureType::Rgba { 4 } else { 1 };
        self.width as usize * self.height as usize * bpp
    }

    /// Total texel storage of all live textures.
    pub fn total_mem_usage() -> usize {
        TEXTURE_BYTES.load(Ordering::Relaxed)
    }

    /// `Renderer::updateTexture`.
    pub fn update(&self, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        let tw = self.width as usize;
        let rows = h.min(self.height.saturating_sub(y)) as usize;
        let len = w.min(self.width.saturating_sub(x)) as usize;
        let (x, y, w) = (x as usize, y as usize, w as usize);
        match &mut *self.pixels.borrow_mut() {
            Pixels::Rgba(p) => {
                for row in 0..rows {
                    let src = &data[row * w * 4..row * w * 4 + len * 4];
                    let start = (y + row) * tw + x;
                    rgba_into(src, &mut p[start..start + len]);
                }
            }
            Pixels::Alpha(p) => {
                for row in 0..rows {
                    let start = (y + row) * tw + x;
                    p[start..start + len].copy_from_slice(&data[row * w..row * w + len]);
                }
            }
        }
        self.version.set(self.version.get().wrapping_add(1));
        self.mips.borrow_mut().clear();
    }

    /// A texture of `0xAARRGGBB` texels (baked effects, captured frames).
    pub fn from_argb(
        width: u32,
        height: u32,
        pixels: Vec<u32>,
        linear: bool,
        repeat: bool,
    ) -> TextureRef {
        debug_assert_eq!(pixels.len(), width as usize * height as usize);
        Self::from_pixels(
            TextureType::Rgba,
            width,
            height,
            Pixels::Rgba(pixels),
            linear,
            repeat,
        )
    }

    /// An alpha texture of `alpha` texels (baked glows).
    pub fn from_alpha(width: u32, height: u32, alpha: Vec<u8>, linear: bool) -> TextureRef {
        debug_assert_eq!(alpha.len(), width as usize * height as usize);
        Self::from_pixels(
            TextureType::Alpha,
            width,
            height,
            Pixels::Alpha(alpha),
            linear,
            false,
        )
    }

    fn from_pixels(
        kind: TextureType,
        width: u32,
        height: u32,
        pixels: Pixels,
        linear: bool,
        repeat: bool,
    ) -> TextureRef {
        let tex = Texture {
            kind,
            linear,
            repeat,
            width,
            height,
            pixels: RefCell::new(pixels),
            version: Cell::new(0),
            mips: RefCell::new(Vec::new()),
            gpu: RefCell::new(None),
        };
        TEXTURE_BYTES.fetch_add(tex.mem_usage(), Ordering::Relaxed);
        Rc::new(tex)
    }

    /// GPU handle cached by a backend, with the texture version it holds.
    pub fn gpu_handle(&self) -> Ref<'_, Option<(u32, Box<dyn GpuHandle>)>> {
        self.gpu.borrow()
    }

    pub fn set_gpu_handle(&self, handle: Option<Box<dyn GpuHandle>>) {
        *self.gpu.borrow_mut() = handle.map(|h| (self.version.get(), h));
    }

    /// Smallest mip level still at least as large as the on-screen footprint
    /// (`texels_per_pixel` > 2), or `None` to sample the base level.
    pub fn mip_for(&self, texels_per_pixel: f32) -> Option<Rc<MipLevel>> {
        if !self.linear || self.kind != TextureType::Rgba || texels_per_pixel < 2.0 {
            return None;
        }
        let wanted = (texels_per_pixel.log2().floor() as usize).min(12);
        let mut mips = self.mips.borrow_mut();
        while mips.len() < wanted {
            let next = {
                let pixels = self.pixels.borrow();
                let Pixels::Rgba(base) = &*pixels else {
                    return None;
                };
                let (sw, sh, src): (u32, u32, &[u32]) = match mips.last() {
                    Some(m) => (m.width, m.height, &m.pixels),
                    None => (self.width, self.height, base),
                };
                if sw <= 1 && sh <= 1 {
                    break;
                }
                let (w, h) = ((sw / 2).max(1), (sh / 2).max(1));
                MipLevel {
                    width: w,
                    height: h,
                    pixels: downsample(src, sw, sh, w, h),
                }
            };
            mips.push(Rc::new(next));
        }
        mips.last().cloned()
    }
}

fn rgba_into(data: &[u8], out: &mut [u32]) {
    for (dst, s) in out.iter_mut().zip(data.chunks_exact(4)) {
        *dst =
            u32::from(s[3]) << 24 | u32::from(s[0]) << 16 | u32::from(s[1]) << 8 | u32::from(s[2]);
    }
}

fn downsample(src: &[u32], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u32> {
    let sw_us = sw as usize;
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let y0 = (y * 2).min(sh - 1) as usize;
        let y1 = (y * 2 + 1).min(sh - 1) as usize;
        for x in 0..w {
            let x0 = (x * 2).min(sw - 1) as usize;
            let x1 = (x * 2 + 1).min(sw - 1) as usize;
            // Average with premultiplied alpha so fully transparent texels
            // don't bleed their meaningless color into the edges.
            let mut acc = [0u32; 4];
            for c in [
                src[y0 * sw_us + x0],
                src[y0 * sw_us + x1],
                src[y1 * sw_us + x0],
                src[y1 * sw_us + x1],
            ] {
                let a = c >> 24;
                acc[0] += a;
                acc[1] += ((c >> 16) & 0xFF) * a;
                acc[2] += ((c >> 8) & 0xFF) * a;
                acc[3] += (c & 0xFF) * a;
            }
            let a = acc[0];
            out.push(if a == 0 {
                0
            } else {
                ((a / 4) << 24) | ((acc[1] / a) << 16) | ((acc[2] / a) << 8) | (acc[3] / a)
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Screen geometry: `Renderer::getScreenWidth()` and friends. Global because ES
// layout code queries it from everywhere. The thread that installed the
// renderer sees its own value (each test thread runs its own renderer);
// other threads see the last value set by any thread.

static SCREEN_WIDTH: AtomicI32 = AtomicI32::new(1280);
static SCREEN_HEIGHT: AtomicI32 = AtomicI32::new(720);

thread_local! {
    static THREAD_SCREEN_SIZE: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

pub fn screen_width() -> i32 {
    THREAD_SCREEN_SIZE
        .with(Cell::get)
        .map_or_else(|| SCREEN_WIDTH.load(Ordering::Relaxed), |s| s.0)
}

pub fn screen_height() -> i32 {
    THREAD_SCREEN_SIZE
        .with(Cell::get)
        .map_or_else(|| SCREEN_HEIGHT.load(Ordering::Relaxed), |s| s.1)
}

pub fn set_screen_size(w: i32, h: i32) {
    THREAD_SCREEN_SIZE.with(|s| s.set(Some((w, h))));
    SCREEN_WIDTH.store(w, Ordering::Relaxed);
    SCREEN_HEIGHT.store(h, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    TriangleStrip,
    Lines,
}

/// One recorded draw call, with vertices already in screen space.
#[derive(Clone)]
pub struct DrawCmd {
    pub kind: Primitive,
    pub verts: Vec<Vertex>,
    pub texture: Option<TextureRef>,
    pub tex_version: u32,
    pub src: Blend,
    pub dst: Blend,
    /// Scissor rectangle in screen pixels.
    pub clip: Rect,
    /// Conservative pixel bounds, already clipped.
    pub bounds: Rect,
}

impl PartialEq for DrawCmd {
    fn eq(&self, o: &Self) -> bool {
        self.kind == o.kind
            && self.src == o.src
            && self.dst == o.dst
            && self.clip == o.clip
            && self.tex_version == o.tex_version
            && match (&self.texture, &o.texture) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                _ => false,
            }
            && self.verts == o.verts
    }
}

/// What a frame's [`swap_buffers`] did, for the main loop's pacing (not in
/// ES, whose `SDL_GL_SwapWindow` always shows a frame and, with `VSync`,
/// blocks until the vertical blank).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swap {
    /// Nothing reached the display (the frame did not change it), and
    /// nothing waited.
    Unchanged,
    /// The frame was shown without waiting for the vertical blank.
    Presented,
    /// The frame was shown after a wait for the vertical blank: the swap
    /// paced the loop, like ES's with `VSync`.
    Synced,
}

/// Turns a frame's display list into pixels on a display.
pub trait Backend {
    /// Draws `cmds` (in order, over a black clear). `force` means the
    /// previous contents of the display can't be trusted.
    fn render(&mut self, cmds: &[DrawCmd], force: bool);

    /// What the last [`render`](Self::render) did. The default is the GPU
    /// backends': they redraw and swap every frame, and the swap waits for
    /// the vertical blank when `VSync` is on (with `VSync` off ES's swap
    /// does not wait either).
    fn last_swap(&self) -> Swap {
        Swap::Synced
    }

    /// The screen effects of the next frame ([`push_screen_effect`]),
    /// called before [`render`](Self::render) when there are some or when
    /// the previous frame had some. Backends that can't apply them ignore
    /// them (the frame is drawn without the effects).
    fn set_screen_effects(&mut self, _effects: &[effects::ScreenEffectRegion]) {}

    /// Calls `f` with the frame on display (`0xFFRRGGBB`, top-down rows,
    /// width, height) and returns true, or returns false when the backend
    /// can't read its frame back.
    fn capture_frame(&mut self, _f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        false
    }
}

/// The state ES keeps in `namespace Renderer` statics.
struct State {
    window_width: i32,
    window_height: i32,
    screen_offset_x: i32,
    screen_offset_y: i32,
    screen_rotate: i32,
    matrix: Transform,
    texture: Option<TextureRef>,
    clip_stack: Vec<Rect>,
    scissor: Rect,
    cmds: Vec<DrawCmd>,
    force: bool,
    backend: Option<Box<dyn Backend>>,
    /// Screen effects of the frame being recorded (batocera themes).
    screen_effects: Vec<effects::ScreenEffectRegion>,
    /// The previous frame had screen effects.
    had_screen_effects: bool,
    /// Recording into an offscreen list ([`record_offscreen`]).
    offscreen: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        window_width: 0,
        window_height: 0,
        screen_offset_x: 0,
        screen_offset_y: 0,
        screen_rotate: 0,
        matrix: Transform::IDENTITY,
        texture: None,
        clip_stack: Vec::new(),
        scissor: Rect::default(),
        cmds: Vec::new(),
        force: true,
        backend: None,
        screen_effects: Vec::new(),
        had_screen_effects: false,
        offscreen: false,
    });
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Geometry decided by the platform layer from the `WindowWidth`,
/// `ScreenWidth`, `ScreenOffsetX`, `ScreenRotate`... settings, as in
/// `Renderer::createWindow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Geometry {
    pub window_width: i32,
    pub window_height: i32,
    pub screen_width: i32,
    pub screen_height: i32,
    pub screen_offset_x: i32,
    pub screen_offset_y: i32,
    pub screen_rotate: i32,
}

/// `Renderer::init`: installs the backend that will receive frames.
pub fn init(geometry: Geometry, backend: Box<dyn Backend>) {
    set_screen_size(geometry.screen_width, geometry.screen_height);
    with(|s| {
        s.window_width = geometry.window_width;
        s.window_height = geometry.window_height;
        s.screen_offset_x = geometry.screen_offset_x;
        s.screen_offset_y = geometry.screen_offset_y;
        s.screen_rotate = geometry.screen_rotate;
        s.scissor = Rect::new(0, 0, geometry.screen_width, geometry.screen_height);
        s.clip_stack.clear();
        s.cmds.clear();
        s.force = true;
        s.backend = Some(backend);
        s.screen_effects.clear();
        s.had_screen_effects = false;
    });
}

/// `Renderer::deinit`: drops the backend (and with it the window/display).
pub fn deinit() -> Option<Box<dyn Backend>> {
    with(|s| {
        s.cmds.clear();
        s.texture = None;
        s.backend.take()
    })
}

pub fn get_window_width() -> i32 {
    with(|s| s.window_width)
}

pub fn get_window_height() -> i32 {
    with(|s| s.window_height)
}

pub fn get_screen_width() -> i32 {
    screen_width()
}

pub fn get_screen_height() -> i32 {
    screen_height()
}

pub fn get_screen_offset_x() -> i32 {
    with(|s| s.screen_offset_x)
}

pub fn get_screen_offset_y() -> i32 {
    with(|s| s.screen_offset_y)
}

pub fn get_screen_rotate() -> i32 {
    with(|s| s.screen_rotate)
}

/// Forces the next frame to be fully repainted (e.g. after a MiSTer core or
/// an emulator had the screen).
pub fn invalidate() {
    with(|s| s.force = true);
}

/// Runs `f` on the installed backend (to downcast it, query it...).
pub fn with_backend<R>(f: impl FnOnce(Option<&mut (dyn Backend + 'static)>) -> R) -> R {
    with(|s| f(s.backend.as_deref_mut()))
}

/// `Renderer::createTexture`.
pub fn create_texture(
    kind: TextureType,
    linear: bool,
    repeat: bool,
    width: u32,
    height: u32,
    data: Option<&[u8]>,
) -> TextureRef {
    Texture::new(kind, linear, repeat, width, height, data)
}

/// `Renderer::updateTexture`.
pub fn update_texture(texture: &TextureRef, x: u32, y: u32, width: u32, height: u32, data: &[u8]) {
    texture.update(x, y, width, height, data);
}

/// `Renderer::setMatrix`: the translation is rounded like the GL backends.
pub fn set_matrix(m: &Transform) {
    let mut m = *m;
    m.round();
    with(|s| s.matrix = m);
}

/// `Renderer::bindTexture`; `None` binds the implicit white texture
/// (`bindTexture(0)`).
pub fn bind_texture(tex: Option<&TextureRef>) {
    let tex = tex.cloned();
    with(|s| s.texture = tex);
}

/// `Renderer::pushClipRect`. Coordinates are in screen space; the backend
/// applies `ScreenOffset`/`ScreenRotate` when presenting.
pub fn push_clip_rect(pos: Vec2i, size: Vec2i) {
    with(|s| {
        let (sw, sh) = (screen_width(), screen_height());
        let mut b = Rect::new(pos.x, pos.y, size.x, size.y);
        if b.w == 0 {
            b.w = sw - b.x;
        }
        if b.h == 0 {
            b.h = sh - b.y;
        }
        if let Some(top) = s.clip_stack.last() {
            if top.x > b.x {
                b.x = top.x;
            }
            if top.y > b.y {
                b.y = top.y;
            }
            if top.x + top.w < b.x + b.w {
                b.w = top.x + top.w - b.x;
            }
            if top.y + top.h < b.y + b.h {
                b.h = top.y + top.h - b.y;
            }
        }
        b.w = b.w.max(0);
        b.h = b.h.max(0);
        s.clip_stack.push(b);
        s.scissor = b;
    });
}

/// `Renderer::popClipRect`.
pub fn pop_clip_rect() {
    with(|s| {
        if s.clip_stack.pop().is_none() {
            log::error!("Tried to popClipRect while the stack was empty!");
        }
        s.scissor = s.clip_stack.last().copied().unwrap_or(Rect::new(
            0,
            0,
            screen_width(),
            screen_height(),
        ));
    });
}

/// `Renderer::drawRect` with its default arguments (no gradient flag,
/// alpha blending).
pub fn draw_rect(x: f32, y: f32, w: f32, h: f32, color: u32, color_end: u32) {
    draw_rect_ex(
        x,
        y,
        w,
        h,
        color,
        color_end,
        false,
        Blend::SrcAlpha,
        Blend::OneMinusSrcAlpha,
    );
}

/// `Renderer::drawRect`. ES quirk kept: `horizontal_gradient == true`
/// produces a top-to-bottom gradient, `false` a left-to-right one.
#[allow(clippy::too_many_arguments)]
pub fn draw_rect_ex(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: u32,
    color_end: u32,
    horizontal_gradient: bool,
    src: Blend,
    dst: Blend,
) {
    let v = [
        Vertex::new(Vec2::new(x, y).round(), Vec2::ZERO, color),
        Vertex::new(
            Vec2::new(x, y + h).round(),
            Vec2::ZERO,
            if horizontal_gradient {
                color_end
            } else {
                color
            },
        ),
        Vertex::new(
            Vec2::new(x + w, y).round(),
            Vec2::ZERO,
            if horizontal_gradient {
                color
            } else {
                color_end
            },
        ),
        Vertex::new(Vec2::new(x + w, y + h).round(), Vec2::ZERO, color_end),
    ];
    bind_texture(None);
    draw_triangle_strips_ex(&v, src, dst);
}

/// `Renderer::drawTriangleStrips` with the default alpha blending.
pub fn draw_triangle_strips(verts: &[Vertex]) {
    record(
        Primitive::TriangleStrip,
        verts,
        Blend::SrcAlpha,
        Blend::OneMinusSrcAlpha,
    );
}

pub fn draw_triangle_strips_ex(verts: &[Vertex], src: Blend, dst: Blend) {
    record(Primitive::TriangleStrip, verts, src, dst);
}

/// `Renderer::drawLines` with the default alpha blending.
pub fn draw_lines(verts: &[Vertex]) {
    record(
        Primitive::Lines,
        verts,
        Blend::SrcAlpha,
        Blend::OneMinusSrcAlpha,
    );
}

fn record(kind: Primitive, verts: &[Vertex], src: Blend, dst: Blend) {
    with(|s| {
        if verts.len() < 2 || s.scissor.is_empty() || (s.backend.is_none() && !s.offscreen) {
            return;
        }
        let m = s.matrix;
        let verts: Vec<Vertex> = verts
            .iter()
            .map(|v| Vertex {
                pos: m.apply2(v.pos),
                ..*v
            })
            .collect();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for v in &verts {
            x0 = x0.min(v.pos.x);
            y0 = y0.min(v.pos.y);
            x1 = x1.max(v.pos.x);
            y1 = y1.max(v.pos.y);
        }
        let bx = x0.floor() as i32 - 1;
        let by = y0.floor() as i32 - 1;
        let bounds = Rect::new(bx, by, x1.ceil() as i32 + 1 - bx, y1.ceil() as i32 + 1 - by)
            .intersect(&s.scissor);
        if bounds.is_empty() {
            return;
        }
        let texture = s.texture.clone();
        let tex_version = texture.as_ref().map_or(0, |t| t.version());
        s.cmds.push(DrawCmd {
            kind,
            verts,
            texture,
            tex_version,
            src,
            dst,
            clip: s.scissor,
            bounds,
        });
    });
}

/// `Renderer::swapBuffers`: hands the frame to the backend. Returns what
/// the backend did with it ([`Swap`]), so the main loop can wait when the
/// swap did not; [`Swap::Unchanged`] without a backend.
pub fn swap_buffers() -> Swap {
    // Take the backend out while it renders so it may call back into this
    // module (e.g. to read the geometry) without a re-entrant borrow.
    let (cmds, force, backend, screen_effects) = with(|s| {
        // one test per frame for themes without screen effects
        let screen_effects = if s.screen_effects.is_empty() && !s.had_screen_effects {
            None
        } else {
            s.had_screen_effects = !s.screen_effects.is_empty();
            Some(std::mem::take(&mut s.screen_effects))
        };
        (
            std::mem::take(&mut s.cmds),
            std::mem::take(&mut s.force),
            s.backend.take(),
            screen_effects,
        )
    });
    let Some(mut backend) = backend else {
        return Swap::Unchanged;
    };
    if let Some(mut screen_effects) = screen_effects {
        backend.set_screen_effects(&screen_effects);
        // keep the allocation for the next frame
        screen_effects.clear();
        with(|s| s.screen_effects = screen_effects);
    }
    // ES quirk: `Renderer::init` only sets a viewport and a projection for
    // a `ScreenRotate` of 0 to 3; any other value leaves a 0x0 viewport, so
    // every frame is just the cleared (black) window.
    let rotate = with(|s| s.screen_rotate);
    let visible = if (0..=3).contains(&rotate) {
        &cmds[..]
    } else {
        &[]
    };
    backend.render(visible, force);
    let swap = backend.last_swap();
    #[cfg(feature = "perf-stats")]
    crate::core::perf_stats::frame_end(visible.len(), visible.iter().map(|c| c.verts.len()).sum());
    with(|s| {
        s.backend = Some(backend);
        s.clip_stack.clear();
        s.scissor = Rect::new(0, 0, screen_width(), screen_height());
        s.matrix = Transform::IDENTITY;
        s.texture = None;
    });
    swap
}

/// Adds a pointwise effect over `rect` (screen pixels, clipped to the
/// current clip rectangle) to the frame being recorded: the backend applies
/// it when the frame is shown (`screenshader` elements of batocera
/// themes). Effects are per frame, like draw commands.
pub fn push_screen_effect(rect: Rect, effect: effects::ScreenEffect) {
    with(|s| {
        if s.backend.is_none() {
            return;
        }
        let rect = rect.intersect(&s.scissor);
        if rect.is_empty() {
            return;
        }
        s.screen_effects.push(effects::ScreenEffectRegion {
            rect,
            effect,
            screen_height: screen_height(),
        });
    });
}

/// Calls `f` with the frame on display (see [`Backend::capture_frame`]);
/// false when the backend can't read it back.
pub fn capture_frame(f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
    let backend = with(|s| s.backend.take());
    let Some(mut backend) = backend else {
        return false;
    };
    let done = backend.capture_frame(f);
    with(|s| s.backend = Some(backend));
    done
}

/// Runs `f` and returns the commands it drew instead of adding them to the
/// frame (to rasterize them offscreen, e.g. to bake a text glow). The
/// matrix starts as the identity and nothing is clipped; the frame's state
/// is restored afterwards.
pub fn record_offscreen(f: impl FnOnce()) -> Vec<DrawCmd> {
    let saved = with(|s| {
        let saved = (
            std::mem::take(&mut s.cmds),
            s.matrix,
            s.texture.take(),
            std::mem::take(&mut s.clip_stack),
            s.scissor,
            s.offscreen,
        );
        s.matrix = Transform::IDENTITY;
        s.scissor = Rect::new(i32::MIN / 4, i32::MIN / 4, i32::MAX / 2, i32::MAX / 2);
        s.offscreen = true;
        saved
    });
    f();
    with(|s| {
        let cmds = std::mem::replace(&mut s.cmds, saved.0);
        s.matrix = saved.1;
        s.texture = saved.2;
        s.clip_stack = saved.3;
        s.scissor = saved.4;
        s.offscreen = saved.5;
        cmds
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records how many commands each frame had.
    struct Counting(Rc<Cell<Option<usize>>>);

    impl Backend for Counting {
        fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
            self.0.set(Some(cmds.len()));
        }
    }

    fn frame_with_rotation(rotate: i32) -> Option<usize> {
        let seen = Rc::new(Cell::new(None));
        init(
            Geometry {
                window_width: 64,
                window_height: 48,
                screen_width: 64,
                screen_height: 48,
                screen_offset_x: 0,
                screen_offset_y: 0,
                screen_rotate: rotate,
            },
            Box::new(Counting(seen.clone())),
        );
        draw_rect(0.0, 0.0, 10.0, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        // a backend without `last_swap` swaps like a GPU backend
        assert_eq!(swap_buffers(), Swap::Synced);
        drop(deinit());
        seen.get()
    }

    #[test]
    fn invalid_screen_rotate_draws_nothing_like_es() {
        for rotate in 0..4 {
            assert_eq!(frame_with_rotation(rotate), Some(1), "rotate {rotate}");
        }
        assert_eq!(frame_with_rotation(4), Some(0));
        assert_eq!(frame_with_rotation(-1), Some(0));
    }
}
