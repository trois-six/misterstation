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
//!
//! With a `batocera` theme the renderer draws as Batocera's renderers do
//! ([`set_batocera_rendering`], decided once per theme load): the matrix
//! and `drawRect` are not rounded to whole pixels, and textures bound as
//! linear ([`set_texture_linear`]: font atlases, the images Batocera
//! creates with `linear`) are minified and magnified with `GL_LINEAR`
//! ([`DrawCmd::smooth`]). RetroPie themes keep ES's exact rendering.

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
    /// Every texel is opaque (RGBA, alpha 255): drawn with an opaque color
    /// and `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, it hides what is under it.
    /// Computed when the texels are set (false when unknown).
    opaque: Cell<bool>,
    /// `OptimizeVRAM`: the image's own size and the 2x box steps these
    /// texels were reduced by (see [`Texture::set_reduction`]); the
    /// texture's size and no step otherwise.
    full: Cell<(u32, u32, u32)>,
    /// Texels changed by [`update`](Self::update) since the GPU handle was
    /// last set: what a GPU backend uploads again (`glTexSubImage2D` of the
    /// changed rectangle, as ES's `updateTexture`).
    dirty: Cell<Rect>,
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
        let mut opaque = false;
        let pixels = match kind {
            TextureType::Rgba => {
                let mut p = vec![0u32; n];
                if let Some(d) = data {
                    // texels the data leaves out stay transparent
                    opaque = rgba_into(d, &mut p) && n > 0 && d.len() / 4 >= n;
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
            opaque: Cell::new(opaque),
            full: Cell::new((width, height, 0)),
            dirty: Cell::new(Rect::default()),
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

    /// Every texel is opaque (an RGBA texture whose texels all have alpha
    /// 255, and their mip levels too); false when unknown.
    pub fn is_opaque(&self) -> bool {
        self.opaque.get()
    }

    /// `OptimizeVRAM`: these texels are the image of `full_width` x
    /// `full_height` texels reduced by `steps` 2x box steps (level `steps`
    /// of its mip chain). The software renderer computes a draw's
    /// footprint from the image's size and [`Texture::mip_for`] picks the
    /// level of the whole image's chain, so the reduced texture draws the
    /// texels the whole one would, whatever the parity of its sides.
    pub fn set_reduction(&self, full_width: u32, full_height: u32, steps: u32) {
        debug_assert!(steps == 0 || (full_width >> steps).max(1) == self.width);
        debug_assert!(steps == 0 || (full_height >> steps).max(1) == self.height);
        self.full.set((full_width, full_height, steps));
    }

    /// The width a draw's footprint is computed from: the image's, before
    /// `OptimizeVRAM` reduced it.
    pub fn full_width(&self) -> u32 {
        self.full.get().0
    }

    /// The height a draw's footprint is computed from.
    pub fn full_height(&self) -> u32 {
        self.full.get().1
    }

    /// The 2x box steps these texels were reduced by (`OptimizeVRAM`).
    pub fn reduction(&self) -> u32 {
        self.full.get().2
    }

    /// Bytes of texel storage held by this texture, the mip levels built
    /// by the software renderer included (they live as long as the
    /// texture, until its next update).
    pub fn mem_usage(&self) -> usize {
        let bpp = if self.kind == TextureType::Rgba { 4 } else { 1 };
        let mips: usize = self.mips.borrow().iter().map(|m| m.pixels.len() * 4).sum();
        self.width as usize * self.height as usize * bpp + mips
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
                let mut opaque = self.opaque.get();
                for row in 0..rows {
                    let src = &data[row * w * 4..row * w * 4 + len * 4];
                    let start = (y + row) * tw + x;
                    opaque &= rgba_into(src, &mut p[start..start + len]);
                }
                // (a texture that was not opaque is not scanned again:
                // it stays "unknown")
                self.opaque.set(opaque);
            }
            Pixels::Alpha(p) => {
                for row in 0..rows {
                    let start = (y + row) * tw + x;
                    p[start..start + len].copy_from_slice(&data[row * w..row * w + len]);
                }
            }
        }
        self.version.set(self.version.get().wrapping_add(1));
        let changed = Rect::new(x as i32, y as i32, len as i32, rows as i32);
        self.dirty.set(self.dirty.get().union(&changed));
        self.clear_mips();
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
        let opaque = match &pixels {
            Pixels::Rgba(p) => all_opaque(p),
            Pixels::Alpha(_) => false,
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
            opaque: Cell::new(opaque),
            full: Cell::new((width, height, 0)),
            dirty: Cell::new(Rect::default()),
        };
        TEXTURE_BYTES.fetch_add(tex.mem_usage(), Ordering::Relaxed);
        Rc::new(tex)
    }

    /// GPU handle cached by a backend, with the texture version it holds.
    pub fn gpu_handle(&self) -> Ref<'_, Option<(u32, Box<dyn GpuHandle>)>> {
        self.gpu.borrow()
    }

    /// Stores a backend's handle; it holds the texels as they are now, so
    /// the changed area ([`dirty_rect`](Self::dirty_rect)) is reset.
    pub fn set_gpu_handle(&self, handle: Option<Box<dyn GpuHandle>>) {
        *self.gpu.borrow_mut() = handle.map(|h| (self.version.get(), h));
        self.dirty.set(Rect::default());
    }

    /// The bounding rectangle of the texels changed by
    /// [`update`](Self::update) since the GPU handle was last set (empty
    /// when none changed): when its version is behind, a GPU backend
    /// uploads this area again instead of the whole texture.
    pub fn dirty_rect(&self) -> Rect {
        self.dirty.get()
    }

    /// Smallest mip level still at least as large as the on-screen footprint
    /// (`texels_per_pixel` > 2), or `None` to sample the base level.
    /// `texels_per_pixel` counts texels of the image's own size
    /// ([`Texture::full_width`]): a texture reduced by `k` steps
    /// (`OptimizeVRAM`) is level `k` of that image's chain, and returns
    /// level `l - k` of its own chain where the whole image takes level
    /// `l`: the same texels, whatever the parity of the image's sides.
    ///
    /// The level is `floor(log2(texels_per_pixel))`, taken exactly from the
    /// float's exponent: `log2().floor()` rounds up to the next level for
    /// footprints a few ulps below a power of two from 8 up (see
    /// `texture_data::reduce`).
    pub fn mip_for(&self, texels_per_pixel: f32) -> Option<Rc<MipLevel>> {
        // also NaN (a degenerate quad): the base level
        let minified = texels_per_pixel >= 2.0;
        if !self.linear || self.kind != TextureType::Rgba || !minified {
            return None;
        }
        let reduction = self.full.get().2 as usize;
        let wanted = (mip_exponent(texels_per_pixel) as usize)
            .min(12)
            .saturating_sub(reduction);
        if wanted == 0 {
            // the texels held are the level wanted
            return None;
        }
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
            TEXTURE_BYTES.fetch_add(next.pixels.len() * 4, Ordering::Relaxed);
            mips.push(Rc::new(next));
        }
        // Bug fixed (MiSTerStation's own renderer): the deepest level built
        // so far was returned, so an image drawn small once was then drawn
        // blurred at larger sizes. The wanted level is returned, the
        // smallest one when the chain ends before it.
        mips.get(wanted - 1).or(mips.last()).cloned()
    }

    /// Drops the mip levels (the texels changed), uncounting them.
    fn clear_mips(&self) {
        let mut mips = self.mips.borrow_mut();
        let bytes: usize = mips.iter().map(|m| m.pixels.len() * 4).sum();
        TEXTURE_BYTES.fetch_sub(bytes, Ordering::Relaxed);
        mips.clear();
    }
}

/// `floor(log2(x))` of a finite `x >= 1`, from its exponent bits (128 for
/// infinity).
fn mip_exponent(x: f32) -> u32 {
    ((x.to_bits() >> 23) & 0xFF).saturating_sub(127)
}

/// Converts RGBA bytes to `0xAARRGGBB` texels; returns whether every
/// texel written is opaque (folded into the copy: one AND per texel).
fn rgba_into(data: &[u8], out: &mut [u32]) -> bool {
    let mut alpha = 0xFF;
    for (dst, s) in out.iter_mut().zip(data.as_chunks::<4>().0) {
        alpha &= s[3];
        *dst =
            u32::from(s[3]) << 24 | u32::from(s[0]) << 16 | u32::from(s[1]) << 8 | u32::from(s[2]);
    }
    alpha == 0xFF
}

/// Every `0xAARRGGBB` texel is opaque.
fn all_opaque(texels: &[u32]) -> bool {
    texels.iter().fold(0xFF00_0000, |acc, t| acc & t) == 0xFF00_0000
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
///
/// `V` holds the vertices: their own `Vec` (the default: commands handed
/// around on their own, by [`DisplayList::to_draw_cmds`] and test
/// backends), or a [`VertexSpan`] of a [`DisplayList`]'s vertex arena
/// ([`ListCmd`], what the renderer records and the backends draw).
#[derive(Clone)]
pub struct DrawCmd<V = Vec<Vertex>> {
    pub kind: Primitive,
    pub verts: V,
    pub texture: Option<TextureRef>,
    pub tex_version: u32,
    pub src: Blend,
    pub dst: Blend,
    /// Scissor rectangle in screen pixels.
    pub clip: Rect,
    /// Conservative pixel bounds, already clipped.
    pub bounds: Rect,
    /// Batocera's rendering: the texture is sampled with `GL_LINEAR`
    /// both ways (Batocera's `createTexture(..., linear = true, ...)`,
    /// see [`set_texture_linear`]). Always false with ES's rendering: the
    /// texture's own filters apply (`GL_LINEAR` minification of images,
    /// `GL_NEAREST` otherwise).
    pub smooth: bool,
}

impl<V> DrawCmd<V> {
    /// Same primitive, blend factors, clip rectangle and texture (the same
    /// texture object at the same version): everything but the vertices
    /// and the bounds (which follow from the vertices and the clip).
    pub fn same_setup(&self, o: &DrawCmd<impl Sized>) -> bool {
        self.kind == o.kind
            && self.src == o.src
            && self.dst == o.dst
            && self.clip == o.clip
            && self.smooth == o.smooth
            && self.tex_version == o.tex_version
            && same_texture(self.texture.as_ref(), o.texture.as_ref())
    }

    /// The command with its vertices replaced by `verts`.
    fn with_verts<W>(&self, verts: W) -> DrawCmd<W> {
        DrawCmd {
            kind: self.kind,
            verts,
            texture: self.texture.clone(),
            tex_version: self.tex_version,
            src: self.src,
            dst: self.dst,
            clip: self.clip,
            bounds: self.bounds,
            smooth: self.smooth,
        }
    }
}

/// The same texture object, or both untextured.
pub fn same_texture(a: Option<&TextureRef>, b: Option<&TextureRef>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

impl PartialEq for DrawCmd {
    fn eq(&self, o: &Self) -> bool {
        self.same_setup(o) && self.verts == o.verts
    }
}

/// The vertices of a [`ListCmd`]: `start..end` in its [`DisplayList`]'s
/// vertex arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VertexSpan {
    pub start: u32,
    pub end: u32,
}

impl VertexSpan {
    pub fn range(self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }

    pub fn len(self) -> usize {
        (self.end - self.start) as usize
    }

    pub fn is_empty(self) -> bool {
        self.end == self.start
    }
}

/// A command of a [`DisplayList`].
pub type ListCmd = DrawCmd<VertexSpan>;

/// Vertex arena capacity a display list keeps however small its frames
/// get (20 bytes each: 320 KiB); above it, the capacity follows the
/// frames down (see [`DisplayList::clear`]).
const LIST_KEEP_VERTS: usize = 16 * 1024;
/// Same for the commands (56 bytes each on 64-bit targets, 52 on 32-bit
/// ones: 56 KiB).
const LIST_KEEP_CMDS: usize = 1024;

/// A frame's display list: its commands, in order, and one arena holding
/// the vertices of all of them (each command keeps a [`VertexSpan`]).
///
/// The renderer keeps two, the one being recorded and the previous frame's
/// (handed to [`Backend::render_list`] along with the new one), and swaps
/// them at every [`swap_buffers`]: once their capacity covers a screen,
/// recording, comparing and drawing a frame allocates nothing.
#[derive(Default)]
pub struct DisplayList {
    cmds: Vec<ListCmd>,
    verts: Vec<Vertex>,
}

impl DisplayList {
    pub const fn new() -> Self {
        Self {
            cmds: Vec::new(),
            verts: Vec::new(),
        }
    }

    /// The commands, in drawing order.
    pub fn cmds(&self) -> &[ListCmd] {
        &self.cmds
    }

    /// The vertex arena: every command's vertices, in command order.
    pub fn vertices(&self) -> &[Vertex] {
        &self.verts
    }

    /// The vertices of `cmd`, one of this list's commands.
    pub fn verts(&self, cmd: &ListCmd) -> &[Vertex] {
        &self.verts[cmd.verts.range()]
    }

    pub fn len(&self) -> usize {
        self.cmds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    /// The commands with their vertices.
    pub fn iter(&self) -> impl Iterator<Item = (&ListCmd, &[Vertex])> {
        self.cmds.iter().map(|c| (c, &self.verts[c.verts.range()]))
    }

    /// Whether `a` (a command of this list) draws exactly what `b` (a
    /// command of `other`) draws: [`DrawCmd`]'s `==`.
    pub fn same_cmd(&self, a: &ListCmd, other: &DisplayList, b: &ListCmd) -> bool {
        a.same_setup(b) && a.verts.len() == b.verts.len() && self.verts(a) == other.verts(b)
    }

    /// Empties the list. The capacity stays for the next frame unless it is
    /// more than four times what this frame used and above
    /// [`LIST_KEEP_VERTS`] / [`LIST_KEEP_CMDS`]: a frame of a very long
    /// text does not pin its memory for good.
    pub fn clear(&mut self) {
        fn trim<T>(v: &mut Vec<T>, keep: usize) {
            let used = v.len();
            v.clear();
            if v.capacity() > keep && v.capacity() / 4 > used {
                v.shrink_to(keep.max(used * 2));
            }
        }
        trim(&mut self.cmds, LIST_KEEP_CMDS);
        trim(&mut self.verts, LIST_KEEP_VERTS);
    }

    /// Appends a command with its own vertices.
    pub fn push(&mut self, cmd: &DrawCmd) {
        let start = self.verts.len() as u32;
        self.verts.extend_from_slice(&cmd.verts);
        let span = VertexSpan {
            start,
            end: self.verts.len() as u32,
        };
        self.cmds.push(cmd.with_verts(span));
    }

    /// A list of `cmds`.
    pub fn from_cmds(cmds: &[DrawCmd]) -> Self {
        let mut list = Self::new();
        for cmd in cmds {
            list.push(cmd);
        }
        list
    }

    /// The commands with their own vertices.
    pub fn to_draw_cmds(&self) -> Vec<DrawCmd> {
        self.iter().map(|(c, v)| c.with_verts(v.to_vec())).collect()
    }

    /// The measurement harness's raster counters for this list drawn by a
    /// GPU backend: the whole window cleared and presented, the commands'
    /// bounds drawn.
    #[cfg(feature = "perf-stats")]
    pub fn gpu_frame_stats(&self, geometry: &Geometry) {
        let area = geometry.window_width.max(0) as u64 * geometry.window_height.max(0) as u64;
        let drawn = self
            .cmds
            .iter()
            .map(|c| c.bounds.w.max(0) as u64 * c.bounds.h.max(0) as u64)
            .sum();
        crate::core::perf_stats::software_frame(area, drawn, area);
    }
}

impl PartialEq for DisplayList {
    /// The same commands drawing the same vertices: the same frame.
    fn eq(&self, o: &Self) -> bool {
        self.cmds.len() == o.cmds.len()
            && self
                .cmds
                .iter()
                .zip(&o.cmds)
                .all(|(a, b)| a.same_setup(b) && a.verts == b.verts)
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
    /// Draws `list` (in order, over a black clear) and shows it. `prev` is
    /// the list handed to the previous call (empty after [`init`]), so a
    /// backend can tell what changed without keeping a copy; `force` means
    /// the previous contents of the display can't be trusted (`prev` then
    /// says nothing about them).
    ///
    /// The display backends implement this. The default hands owned
    /// copies of the commands to [`render`](Self::render), for backends
    /// that only look at them (test recorders).
    fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
        let _ = prev;
        self.render(&list.to_draw_cmds(), force);
    }

    /// Draws `cmds` (in order, over a black clear). `force` means the
    /// previous contents of the display can't be trusted. The display
    /// backends draw them as a whole frame through
    /// [`render_list`](Self::render_list), with nothing to compare them
    /// with.
    fn render(&mut self, cmds: &[DrawCmd], force: bool);

    /// What the last [`render_list`](Self::render_list) did. The default is the GPU
    /// backends': they redraw and swap every frame, and the swap waits for
    /// the vertical blank when `VSync` is on (with `VSync` off ES's swap
    /// does not wait either).
    fn last_swap(&self) -> Swap {
        Swap::Synced
    }

    /// The screen effects of the next frame ([`push_screen_effect`]),
    /// called before [`render_list`](Self::render_list) when there are some or when
    /// the previous frame had some. Backends that can't apply them ignore
    /// them (the frame is drawn without the effects).
    fn set_screen_effects(&mut self, _effects: &[effects::ScreenEffectRegion]) {}

    /// Calls `f` with the frame on display (`0xFFRRGGBB`, top-down rows,
    /// width, height) and returns true, or returns false when the backend
    /// can't read its frame back.
    fn capture_frame(&mut self, _f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        false
    }

    /// [`capture_frame`](Self::capture_frame), given `shown`: the display
    /// list on display (the last one handed to
    /// [`render_list`](Self::render_list)), for backends that draw it again
    /// to read it back (the GPU backends). The default reads the display.
    fn capture_shown(&mut self, shown: &DisplayList, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
        let _ = shown;
        self.capture_frame(f)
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
    /// The frame being recorded.
    list: DisplayList,
    /// The previous frame's list, as handed to the backend.
    prev: DisplayList,
    force: bool,
    backend: Option<Box<dyn Backend>>,
    /// Screen effects of the frame being recorded (batocera themes).
    screen_effects: Vec<effects::ScreenEffectRegion>,
    /// The previous frame had screen effects.
    had_screen_effects: bool,
    /// Recording into an offscreen list ([`record_offscreen`]).
    offscreen: bool,
    /// The bound texture is sampled with `GL_LINEAR` both ways (only with
    /// Batocera's rendering, see [`set_texture_linear`]).
    smooth: bool,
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
        list: DisplayList::new(),
        prev: DisplayList::new(),
        force: true,
        backend: None,
        screen_effects: Vec::new(),
        had_screen_effects: false,
        offscreen: false,
        smooth: false,
    });
    /// Batocera's rendering ([`set_batocera_rendering`]): a `Cell` of its
    /// own, read without borrowing the state (one load where ES's
    /// rendering is kept).
    static BATOCERA: Cell<bool> = const { Cell::new(false) };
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
        s.list.clear();
        s.prev.clear();
        s.force = true;
        s.backend = Some(backend);
        s.screen_effects.clear();
        s.had_screen_effects = false;
    });
}

/// `Renderer::deinit`: drops the backend (and with it the window/display).
pub fn deinit() -> Option<Box<dyn Backend>> {
    with(|s| {
        s.list.clear();
        s.prev.clear();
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

/// Draws as Batocera's renderers do (`on`, a `batocera` theme is the
/// UI's theme) or as ES's (RetroPie themes): decided once per theme load
/// (`ViewController::onThemeChanged`). Batocera's `setMatrix` and
/// `drawRect` keep sub-pixel positions (their `round()` calls are
/// commented out in Batocera's `Renderer_GL21`, `Renderer_GLES10`,
/// `Renderer_GLES20` and `Renderer.cpp`), and the textures it creates
/// with `linear` are filtered both ways ([`set_texture_linear`]).
/// Components read it when they lay out their vertices
/// ([`batocera_rendering`]).
pub fn set_batocera_rendering(on: bool) {
    BATOCERA.with(|b| b.set(on));
    with(|s| s.smooth = false);
}

/// Whether Batocera's rendering is on ([`set_batocera_rendering`]).
pub fn batocera_rendering() -> bool {
    BATOCERA.with(Cell::get)
}

/// `Renderer::setMatrix`: the translation is rounded like the GL backends
/// (ES; not with Batocera's rendering, see [`set_batocera_rendering`]).
pub fn set_matrix(m: &Transform) {
    let mut m = *m;
    if !batocera_rendering() {
        m.round();
    }
    with(|s| s.matrix = m);
}

/// `Renderer::bindTexture`; `None` binds the implicit white texture
/// (`bindTexture(0)`). The texture is sampled with its own filters until
/// [`set_texture_linear`].
pub fn bind_texture(tex: Option<&TextureRef>) {
    let tex = tex.cloned();
    with(|s| {
        s.texture = tex;
        s.smooth = false;
    });
}

/// Batocera's `linear` texture flag (`createTexture(type, linear, ...)`:
/// `GL_LINEAR` minification and magnification) for the texture bound
/// last: font atlases, and the images Batocera creates linear (carousel
/// logos, nine-patches, ratings, `linearSmooth`...). Only with Batocera's
/// rendering ([`set_batocera_rendering`]); ES's renderers ignore it.
pub fn set_texture_linear(linear: bool) {
    // nothing more than this test with ES's rendering
    if batocera_rendering() {
        with(|s| s.smooth = linear && s.texture.is_some());
    }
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
    // ES rounds the vertices; Batocera's `drawRect` does not
    let round = if batocera_rendering() {
        |v: Vec2| v
    } else {
        Vec2::round
    };
    let v = [
        Vertex::new(round(Vec2::new(x, y)), Vec2::ZERO, color),
        Vertex::new(
            round(Vec2::new(x, y + h)),
            Vec2::ZERO,
            if horizontal_gradient {
                color_end
            } else {
                color
            },
        ),
        Vertex::new(
            round(Vec2::new(x + w, y)),
            Vec2::ZERO,
            if horizontal_gradient {
                color
            } else {
                color_end
            },
        ),
        Vertex::new(round(Vec2::new(x + w, y + h)), Vec2::ZERO, color_end),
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
        // the vertices go straight to the frame's arena, in screen space
        let arena = &mut s.list.verts;
        let start = arena.len();
        arena.extend(verts.iter().map(|v| Vertex {
            pos: m.apply2(v.pos),
            ..*v
        }));
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for v in &arena[start..] {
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
            arena.truncate(start);
            return;
        }
        let span = VertexSpan {
            start: start as u32,
            end: arena.len() as u32,
        };
        let texture = s.texture.clone();
        let tex_version = texture.as_ref().map_or(0, |t| t.version());
        s.list.cmds.push(DrawCmd {
            kind,
            verts: span,
            texture,
            tex_version,
            src,
            dst,
            clip: s.scissor,
            bounds,
            smooth: s.smooth,
        });
    });
}

/// `Renderer::swapBuffers`: hands the frame to the backend. Returns what
/// the backend did with it ([`Swap`]), so the main loop can wait when the
/// swap did not; [`Swap::Unchanged`] without a backend.
pub fn swap_buffers() -> Swap {
    // Take the backend (and the lists, without their allocations moving)
    // out while it renders so it may call back into this module (e.g. to
    // read the geometry) without a re-entrant borrow.
    let (mut list, prev, force, backend, screen_effects) = with(|s| {
        // one test per frame for themes without screen effects
        let screen_effects = if s.screen_effects.is_empty() && !s.had_screen_effects {
            None
        } else {
            s.had_screen_effects = !s.screen_effects.is_empty();
            Some(std::mem::take(&mut s.screen_effects))
        };
        (
            std::mem::take(&mut s.list),
            std::mem::take(&mut s.prev),
            std::mem::take(&mut s.force),
            s.backend.take(),
            screen_effects,
        )
    });
    let Some(mut backend) = backend else {
        list.clear();
        with(|s| {
            s.list = list;
            s.prev = prev;
        });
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
    if !(0..=3).contains(&rotate) {
        list.clear();
    }
    backend.render_list(&list, &prev, force);
    let swap = backend.last_swap();
    #[cfg(feature = "perf-stats")]
    crate::core::perf_stats::frame_end(list.len(), list.vertices().len());
    // this frame's list becomes the previous one; the previous one, emptied,
    // records the next frame
    let mut next = prev;
    next.clear();
    with(|s| {
        s.list = next;
        s.prev = list;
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
    let shown = with(|s| std::mem::take(&mut s.prev));
    let done = backend.capture_shown(&shown, f);
    with(|s| {
        s.backend = Some(backend);
        s.prev = shown;
    });
    done
}

/// Rasterizes, over `area` (screen pixels, clipped to the screen), what the
/// frame being recorded has drawn so far, on black (Batocera's post-process
/// shaders read back the frame buffer at that point: a menu frame's
/// `menuShader`). The display list is rasterized on the CPU from the
/// textures' pixels, so every backend gets the same pixels without
/// reading its frame back. `None` without a backend, while recording
/// offscreen, or when `area` is off screen.
pub fn rasterize_recorded(area: Rect) -> Option<Vec<u32>> {
    with(|s| {
        if s.backend.is_none() || s.offscreen {
            return None;
        }
        let area = area.intersect(&Rect::new(0, 0, screen_width(), screen_height()));
        if area.is_empty() {
            return None;
        }
        Some(software::rasterize_area(&s.list, area))
    })
}

/// Runs `f` and returns the commands it drew instead of adding them to the
/// frame (to rasterize them offscreen, e.g. to bake a text glow). The
/// matrix starts as the identity and nothing is clipped; the frame's state
/// is restored afterwards.
pub fn record_offscreen(f: impl FnOnce()) -> DisplayList {
    let mut list = DisplayList::new();
    record_offscreen_into(&mut list, f);
    list
}

/// [`record_offscreen`] into `list` (emptied first), reusing its
/// allocations: for commands recorded again at every frame.
pub fn record_offscreen_into(list: &mut DisplayList, f: impl FnOnce()) {
    list.clear();
    let into = std::mem::take(list);
    let saved = with(|s| {
        let saved = (
            std::mem::replace(&mut s.list, into),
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
    *list = with(|s| {
        let cmds = std::mem::replace(&mut s.list, saved.0);
        s.matrix = saved.1;
        s.texture = saved.2;
        s.clip_stack = saved.3;
        s.scissor = saved.4;
        s.offscreen = saved.5;
        cmds
    });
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

    fn gradient(w: u32, h: u32) -> TextureRef {
        let data: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                [
                    (x * 7) as u8,
                    (y * 5) as u8,
                    (x ^ y) as u8,
                    (128 + x % 128) as u8,
                ]
            })
            .collect();
        Texture::new(TextureType::Rgba, true, false, w, h, Some(&data))
    }

    #[test]
    fn mip_level_is_the_exact_floor_of_log2() {
        let tex = gradient(512, 512);
        let width = |f: f32| tex.mip_for(f).map(|m| m.width);
        assert_eq!(width(1.999_999_9), None);
        assert_eq!(width(2.0), Some(256));
        assert_eq!(width(f32::from_bits(4.0f32.to_bits() - 1)), Some(256));
        assert_eq!(width(4.0), Some(128));
        // log2() rounds these up to 3.0 and 4.0
        let below_8 = f32::from_bits(8.0f32.to_bits() - 1);
        assert_eq!(below_8.log2().floor(), 3.0);
        assert_eq!(width(below_8), Some(128));
        let below_16 = f32::from_bits(16.0f32.to_bits() - 1);
        assert_eq!(width(below_16), Some(64));
        assert_eq!(width(16.0), Some(32));
        // the chain ends at 1x1; NaN and infinity
        assert_eq!(width(1.0e9), Some(1));
        assert_eq!(width(f32::INFINITY), Some(1));
        assert_eq!(width(f32::NAN), None);
        assert_eq!(mip_exponent(2.0), 1);
        assert_eq!(mip_exponent(3.999), 1);
        assert_eq!(mip_exponent(4096.0), 12);
    }

    #[test]
    fn mip_level_does_not_depend_on_the_levels_built_before() {
        let tex = gradient(64, 32);
        assert_eq!(tex.mip_for(16.0).map(|m| m.width), Some(4));
        // a larger draw afterwards samples its own level, not the deepest
        assert_eq!(tex.mip_for(2.5).map(|m| m.width), Some(32));
        assert_eq!(tex.mip_for(4.0).map(|m| m.width), Some(16));
        assert!(tex.mip_for(1.5).is_none());
    }

    #[test]
    fn mip_levels_are_counted_until_the_texture_changes() {
        let tex = gradient(64, 32);
        assert_eq!(tex.mem_usage(), 64 * 32 * 4);
        tex.mip_for(4.0);
        assert_eq!(tex.mem_usage(), (64 * 32 + 32 * 16 + 16 * 8) * 4);
        tex.mip_for(2.0);
        assert_eq!(tex.mem_usage(), (64 * 32 + 32 * 16 + 16 * 8) * 4);
        tex.update(0, 0, 1, 1, &[1, 2, 3, 4]);
        assert_eq!(tex.mem_usage(), 64 * 32 * 4);
        // alpha textures and nearest sampling never build levels
        let alpha = Texture::from_alpha(16, 16, vec![0; 256], true);
        assert!(alpha.mip_for(4.0).is_none());
        assert_eq!(alpha.mem_usage(), 256);
        let nearest = Texture::new(TextureType::Rgba, false, false, 16, 16, None);
        assert!(nearest.mip_for(4.0).is_none());
        assert_eq!(nearest.mem_usage(), 16 * 16 * 4);
    }

    #[test]
    fn updates_are_tracked_until_a_gpu_handle_is_set() {
        struct Handle;
        impl GpuHandle for Handle {
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
        let tex = Texture::new(TextureType::Alpha, false, false, 8, 4, None);
        assert!(tex.dirty_rect().is_empty());
        tex.update(1, 1, 2, 1, &[1, 2]);
        assert_eq!(tex.dirty_rect(), Rect::new(1, 1, 2, 1));
        // the bounding rectangle of the updates, clipped to the texture
        tex.update(6, 2, 4, 3, &[3; 12]);
        assert_eq!(tex.dirty_rect(), Rect::new(1, 1, 7, 3));
        let version = tex.version();
        tex.set_gpu_handle(Some(Box::new(Handle)));
        assert!(tex.dirty_rect().is_empty());
        assert_eq!(tex.gpu_handle().as_ref().map(|h| h.0), Some(version));
        // outside the texture: a new version, nothing to upload
        tex.update(8, 0, 1, 1, &[9]);
        assert_ne!(tex.version(), version);
        assert!(tex.dirty_rect().is_empty());
        // the texels written are the ones the rectangle names
        tex.update(0, 3, 8, 1, &[7; 8]);
        assert_eq!(tex.dirty_rect(), Rect::new(0, 3, 8, 1));
        let Pixels::Alpha(p) = &*tex.pixels() else {
            unreachable!()
        };
        assert_eq!(&p[24..], &[7; 8]);
        assert_eq!(p[23], 3);
    }

    #[test]
    fn invalid_screen_rotate_draws_nothing_like_es() {
        for rotate in 0..4 {
            assert_eq!(frame_with_rotation(rotate), Some(1), "rotate {rotate}");
        }
        assert_eq!(frame_with_rotation(4), Some(0));
        assert_eq!(frame_with_rotation(-1), Some(0));
    }

    fn geometry(w: i32, h: i32) -> Geometry {
        Geometry {
            window_width: w,
            window_height: h,
            screen_width: w,
            screen_height: h,
            ..Geometry::default()
        }
    }

    /// What a display backend sees of each frame: the commands, the
    /// previous list's commands, `force`, and where the vertex arena is.
    #[derive(Default)]
    struct Frame {
        cmds: Vec<DrawCmd>,
        prev: Vec<DrawCmd>,
        force: bool,
        arena: usize,
        same_as_prev: bool,
    }

    struct Lists(Rc<RefCell<Vec<Frame>>>);

    impl Backend for Lists {
        fn render_list(&mut self, list: &DisplayList, prev: &DisplayList, force: bool) {
            self.0.borrow_mut().push(Frame {
                cmds: list.to_draw_cmds(),
                prev: prev.to_draw_cmds(),
                force,
                arena: list.vertices().as_ptr() as usize,
                same_as_prev: list == prev,
            });
        }

        fn render(&mut self, _cmds: &[DrawCmd], _force: bool) {
            unreachable!("the renderer hands display lists");
        }
    }

    #[test]
    fn backends_get_the_previous_list_and_the_lists_alternate() {
        let frames = Rc::new(RefCell::new(Vec::new()));
        init(geometry(64, 48), Box::new(Lists(frames.clone())));
        let scene = |x: f32| {
            draw_rect(x, 0.0, 10.0, 10.0, 0xFF00_00FF, 0xFF00_00FF);
            let mut m = Transform::IDENTITY;
            m.translate(crate::core::math::Vec3::new(5.0, 6.0, 0.0));
            set_matrix(&m);
            draw_rect(0.0, 0.0, 4.0, 4.0, 0x00FF_00FF, 0x0000_FFFF);
            set_matrix(&Transform::IDENTITY);
        };
        for x in [0.0, 0.0, 3.0, 3.0] {
            scene(x);
            swap_buffers();
        }
        invalidate();
        scene(3.0);
        swap_buffers();
        drop(deinit());
        let frames = frames.borrow();
        assert_eq!(frames.len(), 5);
        // the first frame after init is forced and has no previous list
        assert!(frames[0].force && frames[0].prev.is_empty());
        for i in 1..5 {
            assert!(frames[i].prev == frames[i - 1].cmds, "frame {i}");
            assert_eq!(frames[i].force, i == 4);
        }
        assert_eq!(
            frames.iter().map(|f| f.same_as_prev).collect::<Vec<_>>(),
            [false, true, false, true, true]
        );
        // vertices in screen space, in the command's span
        assert_eq!(frames[0].cmds.len(), 2);
        assert_eq!(frames[0].cmds[1].verts[0].pos, Vec2::new(5.0, 6.0));
        assert_eq!(frames[0].cmds[1].verts[3].col, 0x0000_FFFF);
        // two arenas, swapped every frame and reused
        assert_ne!(frames[0].arena, frames[1].arena);
        assert_eq!(frames[0].arena, frames[2].arena);
        assert_eq!(frames[1].arena, frames[3].arena);
    }

    #[test]
    fn commands_outside_the_scissor_leave_nothing_in_the_arena() {
        let frames = Rc::new(RefCell::new(Vec::new()));
        init(geometry(64, 48), Box::new(Lists(frames.clone())));
        push_clip_rect(Vec2i::new(0, 0), Vec2i::new(10, 10));
        draw_rect(30.0, 30.0, 4.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        pop_clip_rect();
        draw_rect(1.0, 1.0, 4.0, 4.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        let list = with(|s| (s.list.len(), s.list.vertices().len()));
        assert_eq!(list, (1, 4));
        swap_buffers();
        drop(deinit());
        assert_eq!(frames.borrow()[0].cmds[0].verts[0].pos, Vec2::new(1.0, 1.0));
    }

    /// ES's rendering rounds the matrix's translation and `drawRect`'s
    /// corners and never filters a draw; Batocera's keeps sub-pixel
    /// positions and filters the textures bound as linear.
    #[test]
    fn batocera_rendering_keeps_sub_pixel_positions_and_linear_textures() {
        let frames = Rc::new(RefCell::new(Vec::new()));
        init(geometry(64, 48), Box::new(Lists(frames.clone())));
        let tex = Texture::new(TextureType::Rgba, true, false, 2, 2, None);
        let scene = || {
            let mut m = Transform::IDENTITY;
            m.translate(crate::core::math::Vec3::new(5.5, 6.25, 0.0));
            set_matrix(&m);
            draw_rect(0.0, 0.0, 4.5, 4.0, 0xFF00_00FF, 0xFF00_00FF);
            bind_texture(Some(&tex));
            set_texture_linear(true);
            let v = [Vertex::new(Vec2::new(0.0, 0.0), Vec2::ZERO, 0xFFFF_FFFF); 4];
            draw_triangle_strips(&v);
            // a new binding is sampled with the texture's own filters
            bind_texture(Some(&tex));
            draw_triangle_strips(&v);
            set_matrix(&Transform::IDENTITY);
        };
        assert!(!batocera_rendering());
        scene();
        swap_buffers();
        set_batocera_rendering(true);
        scene();
        swap_buffers();
        set_batocera_rendering(false);
        drop(deinit());
        let frames = frames.borrow();
        let es = &frames[0].cmds;
        // drawRect's corners and the matrix rounded, nothing filtered
        assert_eq!(es[0].verts[0].pos, Vec2::new(6.0, 6.0));
        assert_eq!(es[0].verts[3].pos, Vec2::new(11.0, 10.0));
        assert_eq!(es[1].verts[0].pos, Vec2::new(6.0, 6.0));
        assert!(es.iter().all(|c| !c.smooth));
        let bato = &frames[1].cmds;
        assert_eq!(bato[0].verts[0].pos, Vec2::new(5.5, 6.25));
        assert_eq!(bato[0].verts[3].pos, Vec2::new(10.0, 10.25));
        assert_eq!(bato[1].verts[0].pos, Vec2::new(5.5, 6.25));
        assert_eq!(
            bato.iter().map(|c| c.smooth).collect::<Vec<_>>(),
            [false, true, false]
        );
        // a filtered draw is a different command from the same one unfiltered
        assert!(!bato[1].same_setup(&bato[2]));
    }

    fn quad_cmd(x: f32, col: u32, texture: Option<&TextureRef>) -> DrawCmd {
        let v = |px: f32, py: f32, u: f32| Vertex::new(Vec2::new(px, py), Vec2::new(u, u), col);
        DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: vec![
                v(x, 0.0, 0.0),
                v(x, 4.0, 0.0),
                v(x + 4.0, 0.0, 1.0),
                v(x + 4.0, 4.0, 1.0),
            ],
            texture: texture.cloned(),
            tex_version: texture.map_or(0, |t| t.version()),
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, 64, 48),
            bounds: Rect::new(0, 0, 8, 8),
            smooth: false,
        }
    }

    /// Commands differing from `quad_cmd(0.0, ..)` in every way the
    /// comparison looks at, and in ways it treats as equal.
    fn variants(tex: &TextureRef, other: &TextureRef) -> Vec<DrawCmd> {
        let base = quad_cmd(0.0, 0xFFFF_FFFF, Some(tex));
        let mut out = vec![base.clone()];
        let mut c = base.clone();
        c.kind = Primitive::Lines;
        out.push(c);
        let mut c = base.clone();
        c.src = Blend::One;
        out.push(c);
        let mut c = base.clone();
        c.dst = Blend::Zero;
        out.push(c);
        let mut c = base.clone();
        c.clip = Rect::new(0, 0, 10, 10);
        out.push(c);
        let mut c = base.clone();
        c.tex_version += 1;
        out.push(c);
        let mut c = base.clone();
        c.smooth = true;
        out.push(c);
        out.push(quad_cmd(0.0, 0xFFFF_FFFF, Some(other)));
        out.push(quad_cmd(0.0, 0xFFFF_FFFF, None));
        out.push(quad_cmd(0.0, 0xFFFF_FFFE, Some(tex)));
        out.push(quad_cmd(0.5, 0xFFFF_FFFF, Some(tex)));
        // -0.0 == 0.0 and NaN != NaN, as `f32`'s `==`
        out.push(quad_cmd(-0.0, 0xFFFF_FFFF, Some(tex)));
        out.push(quad_cmd(f32::NAN, 0xFFFF_FFFF, Some(tex)));
        let mut c = base.clone();
        c.verts.pop();
        out.push(c);
        // the bounds follow from the vertices: not compared
        let mut c = base;
        c.bounds = Rect::new(1, 1, 1, 1);
        out.push(c);
        out
    }

    #[test]
    fn list_commands_compare_like_draw_commands() {
        let tex = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let other = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let cmds = variants(&tex, &other);
        // shifted by a first command so the spans differ between lists
        let mut a = DisplayList::from_cmds(&[quad_cmd(9.0, 1, None)]);
        for c in &cmds {
            a.push(c);
        }
        let b = DisplayList::from_cmds(&cmds);
        for (i, x) in cmds.iter().enumerate() {
            for (j, y) in cmds.iter().enumerate() {
                assert_eq!(
                    a.same_cmd(&a.cmds()[i + 1], &b, &b.cmds()[j]),
                    x == y,
                    "{i} vs {j}"
                );
            }
        }
        assert!(!b.same_cmd(&b.cmds()[12], &b, &b.cmds()[12]), "NaN");
        assert!(b.same_cmd(&b.cmds()[0], &b, &b.cmds()[11]), "-0.0");
    }

    #[test]
    fn whole_lists_compare_like_their_commands() {
        let tex = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let other = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let cmds = variants(&tex, &other);
        let list = |cmds: &[DrawCmd]| DisplayList::from_cmds(cmds);
        // a NaN vertex makes its list unequal to itself, as its command
        assert!(list(&cmds) != list(&cmds));
        let finite: Vec<DrawCmd> = cmds.iter().filter(|c| c == c).cloned().collect();
        assert!(list(&finite) == list(&finite));
        assert!(list(&finite[1..]) != list(&finite));
        assert!(list(&finite[..1]) != list(&finite[1..2]));
        assert!(DisplayList::new() == DisplayList::new());
        let mut swapped = finite.clone();
        swapped.swap(0, 1);
        assert!(list(&swapped) != list(&finite));
        // round trip
        assert!(list(&finite).to_draw_cmds() == finite);
    }

    #[test]
    fn list_entries_have_the_documented_sizes() {
        assert_eq!(std::mem::size_of::<Vertex>(), 20);
        let cmd = if cfg!(target_pointer_width = "64") {
            56
        } else {
            52
        };
        assert_eq!(std::mem::size_of::<ListCmd>(), cmd);
    }

    #[test]
    fn cleared_lists_keep_a_bounded_capacity() {
        let mut list = DisplayList::new();
        let one = quad_cmd(0.0, 0xFFFF_FFFF, None);
        for _ in 0..10 {
            list.push(&one);
        }
        list.clear();
        assert!(list.is_empty() && list.vertices().is_empty());
        // small frames keep their capacity
        assert!(list.verts.capacity() >= 40 && list.cmds.capacity() >= 10);
        // a huge frame followed by a small one gives most of it back
        let big = DrawCmd {
            verts: vec![Vertex::default(); LIST_KEEP_VERTS * 8],
            ..one.clone()
        };
        list.push(&big);
        list.clear();
        list.push(&one);
        list.clear();
        assert!(list.verts.capacity() <= LIST_KEEP_VERTS * 2);
        // a frame above the floor keeps what it used
        let large = DrawCmd {
            verts: vec![Vertex::default(); LIST_KEEP_VERTS * 2],
            ..one
        };
        list.push(&large);
        let cap = list.verts.capacity();
        list.clear();
        assert_eq!(list.verts.capacity(), cap);
    }
}
