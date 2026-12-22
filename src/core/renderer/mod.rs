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
pub mod margin;
pub mod pages;
pub mod raster;
pub mod software;
pub mod sprites;

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering};

use super::math::{Transform, Vec2, Vec2i};
pub use pages::{PageFrame, PageLayout, PageSpec};
pub use sprites::{SpriteFrame, SpriteSpec};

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

/// The next [`Texture::id`].
static NEXT_TEXTURE_ID: AtomicU64 = AtomicU64::new(1);

/// A texture: the equivalent of a GL texture object. Pixels live in system
/// RAM; a GPU backend uploads them on first use and caches its handle.
///
/// With a GPU backend, a texture its owner rebuilds after an unload
/// ([`Texture::set_release_after_upload`]: file images, font atlases)
/// drops its RAM copy once uploaded ([`Texture::on_uploaded`]), as
/// Batocera's `TextureData::uploadAndBind` and ES's font atlases keep
/// none: the GPU holds the texels. Updates of a released texture are kept
/// until the backend uploads them ([`Texture::take_pending`]). The
/// software renderer never releases: its RAM copy is the texture.
pub struct Texture {
    /// No other texture of the process has it ([`Texture::id`]).
    id: u64,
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
    /// The number of levels in `mips` and, of them, the first ones a
    /// full-size frame sampled ([`mip_for`](Self::mip_for)), kept until
    /// the texels change; the others were built for the half-size frames
    /// of a motion ([`build_motion_mips`](Self::build_motion_mips)) and
    /// go with it ([`drop_motion_mips`](Self::drop_motion_mips)). Read
    /// while a frame is drawn, without borrowing `mips`.
    mip_count: Cell<(usize, usize)>,
    /// The alpha of the texels' rows in runs, for the software renderer
    /// ([`prepare_alpha_runs`](Self::prepare_alpha_runs)); dropped with
    /// the mip levels when the texels change.
    alpha_runs: RefCell<Option<AlphaRuns>>,
    /// The version and the software frame that last prepared it: the
    /// runs are built by the second frame drawing the same texels
    /// ([`RUNS_FAILED`] in place of the frame: these texels do not
    /// qualify).
    runs_seen: Cell<(u32, u64)>,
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
    /// The owner rebuilds this texture after an unload: a GPU backend may
    /// drop the RAM copy once it holds the texels.
    release_after_upload: Cell<bool>,
    /// The RAM copy was dropped ([`on_uploaded`](Self::on_uploaded)):
    /// `pixels` is empty, only the GPU holds the texels.
    released: Cell<bool>,
    /// Updates of a released texture not uploaded yet: each rectangle
    /// with its texels, packed (`rect.w` per row).
    pending: RefCell<Vec<(Rect, Pixels)>>,
    /// The texel buffer of an uploaded update of a released RGBA texture,
    /// handed back by the GPU backend ([`recycle`](Self::recycle)) for
    /// the next update: a video updating its texture on every frame
    /// allocates (and page-faults) no new buffer per frame.
    spare: RefCell<Vec<u32>>,
    /// Gives the texels of a released texture again (the file read and
    /// decoded again, the glyphs rendered again), for the CPU readers.
    restorer: RefCell<Option<Restorer>>,
    /// The file these texels are the decode of, unchanged ([`picture_source`]
    /// of its path; 0: none, or changed): MiSTer's menu core matches the
    /// pictures it uploaded ahead from the files with it.
    source: Cell<u64>,
    /// The decode these texels are, unchanged ([`decode_name`]: the file
    /// as it was read; 0: none, or changed): what MiSTer's menu core keys
    /// the textures its rasterizer reads with.
    decode: Cell<u64>,
}

/// The number naming a picture file's decode (`path`'s 64-bit FNV-1a,
/// never 0): what a texture made from that file unchanged carries
/// ([`Texture::source`]), and what MiSTer's menu core keys the pictures it
/// uploads ahead with.
#[must_use]
pub fn picture_source(path: &str) -> u64 {
    let h = path.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    });
    h.max(1)
}

/// The name of a decode of the file at `path` read as `stamp`
/// (`ResourceData::stamp`, 0 when unknown: the path alone), never 0: what a
/// texture made from that decode unchanged carries ([`Texture::decode`]),
/// and what MiSTer's menu core keys the textures it holds with, so that a
/// file written again is never taken for the one read before.
#[must_use]
pub fn decode_name(path: &str, stamp: u64) -> u64 {
    let h = picture_source(path) ^ stamp;
    h.wrapping_mul(0x0100_0000_01B3).max(1)
}

/// Gives the texels of a released texture again, as [`Texture::new`]'s
/// data (RGBA or alpha bytes); `None` when it can't.
pub type Restorer = Box<dyn Fn() -> Option<Vec<u8>>>;

pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
    /// The alpha of its rows in runs ([`AlphaRuns`]), for a level built
    /// for a motion's half-size frames of a texture that is not opaque
    /// ([`Texture::build_motion_mips`]); `None` otherwise.
    pub runs: Option<AlphaRuns>,
}

impl MipLevel {
    /// Bytes held: the texels and the runs.
    fn bytes(&self) -> usize {
        self.pixels.len() * 4 + self.runs.as_ref().map_or(0, AlphaRuns::bytes)
    }
}

/// The alpha of an RGBA texture's rows as runs of texels (software
/// renderer, see [`Texture::prepare_alpha_runs`]): in each row, runs of
/// whole groups of [`AlphaRuns::GROUP`] texels (the last group of a row may
/// be shorter) that are all transparent, all opaque, or anything else.
/// A draw skips what a transparent run covers and copies what an opaque
/// one covers, without looking at the texels.
pub struct AlphaRuns {
    /// The runs of row `y` are `runs[rows[y]..rows[y + 1]]`.
    rows: Vec<u32>,
    /// A run: its first texel `<< 2 | ` its kind ([`AlphaRuns::CLEAR`],
    /// [`AlphaRuns::OPAQUE`] or [`AlphaRuns::MIXED`]); it ends where the
    /// next one starts (the row's end for the last).
    runs: Vec<u32>,
}

impl AlphaRuns {
    /// Texels classified together.
    pub const GROUP: usize = 8;
    pub const CLEAR: u32 = 0;
    pub const OPAQUE: u32 = 1;
    pub const MIXED: u32 = 2;

    /// The runs of `w` x `h` texels, or `None` when the alpha changes too
    /// often for runs to help (more than one run per 16 texels on
    /// average: noise, dithered shadows); at most a sixteenth of the
    /// texels' memory.
    fn build(texels: &[u32], w: usize, h: usize) -> Option<Self> {
        let mut rows = Vec::with_capacity(h + 1);
        let mut runs = Vec::new();
        let limit = (w * h / 16).max(h);
        for row in texels.chunks_exact(w.max(1)).take(h) {
            rows.push(runs.len() as u32);
            let mut last = u32::MAX;
            for (i, group) in row.chunks(Self::GROUP).enumerate() {
                let all = group.iter().fold(!0u32, |acc, &t| acc & t) >> 24;
                let any = group.iter().fold(0u32, |acc, &t| acc | t) >> 24;
                let kind = if any == 0 {
                    Self::CLEAR
                } else if all == 255 {
                    Self::OPAQUE
                } else {
                    Self::MIXED
                };
                if kind != last {
                    runs.push(((i * Self::GROUP) as u32) << 2 | kind);
                    last = kind;
                }
            }
            if runs.len() > limit {
                return None;
            }
        }
        rows.push(runs.len() as u32);
        runs.shrink_to_fit();
        Some(Self { rows, runs })
    }

    /// The runs of row `y`: `(first texel, kind)` each, in order.
    pub fn row(&self, y: usize) -> impl Iterator<Item = (u32, u32)> + '_ {
        let (a, b) = (self.rows[y] as usize, self.rows[y + 1] as usize);
        self.runs[a..b].iter().map(|&r| (r >> 2, r & 3))
    }

    /// Bytes held.
    fn bytes(&self) -> usize {
        (self.rows.capacity() + self.runs.capacity()) * 4
    }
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
        TEXTURE_BYTES.fetch_sub(self.ram_bytes(), Ordering::Relaxed);
    }
}

impl Pixels {
    /// An empty storage of `kind`.
    fn empty(kind: TextureType) -> Self {
        match kind {
            TextureType::Rgba => Pixels::Rgba(Vec::new()),
            TextureType::Alpha => Pixels::Alpha(Vec::new()),
        }
    }

    /// Bytes of texel storage.
    fn bytes(&self) -> usize {
        match self {
            Pixels::Rgba(p) => p.len() * 4,
            Pixels::Alpha(p) => p.len(),
        }
    }
}

/// The texels of an RGBA texture of `width` x `height`, as
/// [`Texture::new`] makes them from RGBA bytes, made ahead (on the thread
/// that decoded the image): [`create_texture_from`] takes them without a
/// copy.
#[derive(Debug)]
pub struct ArgbTexels {
    pixels: Vec<u32>,
    opaque: bool,
    width: u32,
    height: u32,
}

impl ArgbTexels {
    /// The texels of RGBA bytes `data` for a texture of `width` x `height`
    /// (texels the data leaves out stay transparent), as [`Texture::new`]
    /// converts them.
    ///
    /// # Panics
    ///
    /// When `width * height` overflows the address space, as
    /// [`Texture::new`].
    #[must_use]
    pub fn from_rgba(data: &[u8], width: u32, height: u32) -> Self {
        let n = (width as usize)
            .checked_mul(height as usize)
            .expect("texture size overflows the address space");
        let mut pixels = vec![0u32; n];
        let opaque = rgba_into(data, &mut pixels) && n > 0 && data.len() / 4 >= n;
        Self {
            pixels,
            opaque,
            width,
            height,
        }
    }

    /// The texels as RGBA bytes again.
    #[must_use]
    pub fn to_rgba(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|&t| {
                let [b, g, r, a] = t.to_le_bytes();
                [r, g, b, a]
            })
            .collect()
    }

    /// The texture's size.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The texels, rows top first, as [`Texture::pixels`] will hold them.
    #[must_use]
    pub fn texels(&self) -> &[u32] {
        &self.pixels
    }
}

impl Texture {
    /// `Renderer::createTexture`. `data` holds RGBA or alpha bytes depending
    /// on `kind`; `None` creates a transparent texture.
    #[must_use]
    pub fn new(
        kind: TextureType,
        linear: bool,
        repeat: bool,
        width: u32,
        height: u32,
        data: Option<&[u8]>,
    ) -> TextureRef {
        // a count that wraps (32-bit targets) would give fewer texels than
        // the size the backends read: a panic instead
        let n = (width as usize)
            .checked_mul(height as usize)
            .expect("texture size overflows the address space");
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
        Self::with_pixels(kind, (linear, repeat), (width, height), pixels, opaque)
    }

    /// [`new`](Self::new) of an RGBA texture from its texels made ahead.
    #[must_use]
    pub fn from_texels(linear: bool, repeat: bool, texels: ArgbTexels) -> TextureRef {
        let ArgbTexels {
            pixels,
            opaque,
            width,
            height,
        } = texels;
        Self::with_pixels(
            TextureType::Rgba,
            (linear, repeat),
            (width, height),
            Pixels::Rgba(pixels),
            opaque,
        )
    }

    fn with_pixels(
        kind: TextureType,
        (linear, repeat): (bool, bool),
        (width, height): (u32, u32),
        pixels: Pixels,
        opaque: bool,
    ) -> TextureRef {
        let tex = Texture {
            id: NEXT_TEXTURE_ID.fetch_add(1, Ordering::Relaxed),
            kind,
            linear,
            repeat,
            width,
            height,
            pixels: RefCell::new(pixels),
            version: Cell::new(0),
            mips: RefCell::new(Vec::new()),
            mip_count: Cell::new((0, 0)),
            gpu: RefCell::new(None),
            opaque: Cell::new(opaque),
            full: Cell::new((width, height, 0)),
            dirty: Cell::new(Rect::default()),
            release_after_upload: Cell::new(false),
            released: Cell::new(false),
            pending: RefCell::new(Vec::new()),
            spare: RefCell::new(Vec::new()),
            restorer: RefCell::new(None),
            source: Cell::new(0),
            decode: Cell::new(0),
            alpha_runs: RefCell::new(None),
            runs_seen: Cell::new((0, 0)),
        };
        TEXTURE_BYTES.fetch_add(tex.ram_bytes(), Ordering::Relaxed);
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

    /// The file these texels are the decode of, unchanged
    /// ([`picture_source`]), or 0.
    #[must_use]
    pub fn source(&self) -> u64 {
        self.source.get()
    }

    /// Names the file these texels are the decode of, unchanged
    /// ([`picture_source`] of its path).
    pub fn set_source(&self, source: u64) {
        self.source.set(source);
    }

    /// The decode these texels are, unchanged: its file as it was read
    /// ([`decode_name`]), or 0.
    #[must_use]
    pub fn decode(&self) -> u64 {
        self.decode.get()
    }

    /// Names the decode these texels are ([`decode_name`]).
    pub fn set_decode(&self, decode: u64) {
        self.decode.set(decode);
    }

    /// A number no other texture of the process has had or will have:
    /// what tells two textures apart across frames where an address can
    /// be reused once a texture is dropped (the software renderer's source
    /// cache keeps what it drew from a texture with it and the
    /// [`version`](Self::version)).
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The texels in RAM: empty once released ([`is_released`](Self::is_released)).
    pub fn pixels(&self) -> Ref<'_, Pixels> {
        self.pixels.borrow()
    }

    /// The texels a GPU backend uploads to create its copy: the RAM copy,
    /// or, for a released texture that lost its GPU copy (which its owner
    /// prevents: it rebuilds the texture after an unload), the texels its
    /// restorer gives, else transparent texels (logged as an error); the
    /// updates not uploaded yet are applied. Released again once uploaded.
    pub fn upload_source(&self) -> Ref<'_, Pixels> {
        if self.released.get() && !self.restore_from_restorer() {
            log::error!(
                "{}x{} texture uploaded again after its texels were released",
                self.width,
                self.height
            );
            self.restore_transparent();
        }
        self.pixels.borrow()
    }

    /// [`restore`](Self::restore) with the texels of the restorer; false
    /// without one or when it fails.
    fn restore_from_restorer(&self) -> bool {
        let data = self.restorer.borrow().as_ref().and_then(|r| r());
        data.is_some_and(|d| self.restore(&d))
    }

    /// [`restore`](Self::restore) with transparent texels.
    fn restore_transparent(&self) {
        let bpp = if self.kind == TextureType::Rgba { 4 } else { 1 };
        let zeros = vec![0u8; self.width as usize * self.height as usize * bpp];
        self.restore(&zeros);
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
    #[cfg(test)]
    pub fn reduction(&self) -> u32 {
        self.full.get().2
    }

    /// Bytes of texel storage this texture stands for, the mip levels
    /// built by the software renderer included (they live as long as the
    /// texture, until its next update): ES's `MaxVRAM` accounting, the
    /// GPU's copy with a GPU backend, whether the RAM copy was released
    /// or not.
    pub fn mem_usage(&self) -> usize {
        let bpp = if self.kind == TextureType::Rgba { 4 } else { 1 };
        let mips: usize = self.mips.borrow().iter().map(|m| m.bytes()).sum();
        let runs = self
            .alpha_runs
            .borrow()
            .as_ref()
            .map_or(0, AlphaRuns::bytes);
        self.width as usize * self.height as usize * bpp + mips + runs
    }

    /// Bytes of texels held in RAM: the texels and their mip levels unless
    /// released, and the updates not uploaded yet.
    fn ram_bytes(&self) -> usize {
        let held = if self.released.get() {
            0
        } else {
            self.mem_usage()
        };
        let pending: usize = self.pending.borrow().iter().map(|(_, p)| p.bytes()).sum();
        held + pending
    }

    /// Total texel storage held in RAM by all live textures.
    #[cfg(feature = "perf-stats")]
    pub fn total_mem_usage() -> usize {
        TEXTURE_BYTES.load(Ordering::Relaxed)
    }

    /// The owner rebuilds this texture after an unload (`Window::deinit`
    /// releases it; the file is read again or the glyphs rendered again
    /// on reload): a GPU backend may drop the RAM copy once it holds the
    /// texels ([`on_uploaded`](Self::on_uploaded)). False by default and
    /// for a texture whose texels are read back (baked effects).
    pub fn set_release_after_upload(&self, release: bool) {
        self.release_after_upload.set(release);
    }

    /// Allows the release ([`set_release_after_upload`](Self::set_release_after_upload))
    /// with `restorer` giving the texels again to a CPU reader
    /// ([`ensure_texels`](Self::ensure_texels)).
    pub fn release_after_upload_with(&self, restorer: Restorer) {
        self.release_after_upload.set(true);
        *self.restorer.borrow_mut() = Some(restorer);
    }

    /// Makes sure the texels are in RAM for a CPU reader (the offscreen
    /// rasterizer of glows and of `menuShader`, baked effects): a released
    /// texture gets them back from its restorer once, and keeps them from
    /// then on ([`restore`](Self::restore)). Without a restorer, or when it
    /// fails, the texels read are transparent (logged as an error).
    /// Nothing to do for a texture holding its texels: always so with the
    /// software renderer.
    pub fn ensure_texels(&self) {
        if !self.released.get() {
            return;
        }
        if !self.restore_from_restorer() {
            log::error!(
                "{}x{} texture read after its texels were released",
                self.width,
                self.height
            );
            self.restore_transparent();
        }
        self.release_after_upload.set(false);
    }

    /// Whether the RAM copy was released: [`pixels`](Self::pixels) is
    /// empty and only the GPU holds the texels.
    pub fn is_released(&self) -> bool {
        self.released.get()
    }

    /// Called by a GPU backend once it holds every texel (a whole
    /// upload): drops the RAM copy when the owner allows it
    /// ([`set_release_after_upload`](Self::set_release_after_upload)).
    /// The software renderer never calls it.
    pub fn on_uploaded(&self) {
        if !self.release_after_upload.get() || self.released.get() {
            return;
        }
        let bytes = self.mem_usage();
        *self.pixels.borrow_mut() = Pixels::empty(self.kind);
        // (none with a GPU backend; uncounted with the texels)
        self.mips.borrow_mut().clear();
        self.mip_count.set((0, 0));
        self.released.set(true);
        TEXTURE_BYTES.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// The updates of a released texture not uploaded yet, oldest first,
    /// for the GPU backend to upload (`glTexSubImage2D` of each, as ES's
    /// `updateTexture`); none for a texture that holds its texels (the
    /// backend uploads [`dirty_rect`](Self::dirty_rect) from them).
    pub fn take_pending(&self) -> Vec<(Rect, Pixels)> {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        let bytes: usize = pending.iter().map(|(_, p)| p.bytes()).sum();
        TEXTURE_BYTES.fetch_sub(bytes, Ordering::Relaxed);
        pending
    }

    /// Hands back the texels of an update [`take_pending`](Self::take_pending)
    /// gave, once uploaded: the next update of this texture reuses the
    /// buffer (one is kept, the largest).
    pub fn recycle(&self, piece: Pixels) {
        if let Pixels::Rgba(p) = piece {
            let mut spare = self.spare.borrow_mut();
            if p.capacity() > spare.capacity() {
                *spare = p;
            }
        }
    }

    /// Gives a released texture its RAM copy back (`data`: the same
    /// texels, RGBA or alpha bytes as [`Texture::new`]'s, read again from
    /// the file); the updates not uploaded yet are applied to it (and
    /// uploaded from it). It is released again after a whole upload unless
    /// the caller keeps it ([`set_release_after_upload`](Self::set_release_after_upload)).
    /// Returns false (and changes nothing) when the texture holds its
    /// texels or `data` is too short.
    pub fn restore(&self, data: &[u8]) -> bool {
        let n = self.width as usize * self.height as usize;
        let bpp = if self.kind == TextureType::Rgba { 4 } else { 1 };
        if !self.released.get() || data.len() < n * bpp {
            return false;
        }
        let pixels = match self.kind {
            TextureType::Rgba => {
                let mut p = vec![0u32; n];
                self.opaque.set(rgba_into(data, &mut p) && n > 0);
                Pixels::Rgba(p)
            }
            TextureType::Alpha => Pixels::Alpha(data[..n].to_vec()),
        };
        *self.pixels.borrow_mut() = pixels;
        self.released.set(false);
        TEXTURE_BYTES.fetch_add(n * bpp, Ordering::Relaxed);
        let pending = self.take_pending();
        let mut pixels = self.pixels.borrow_mut();
        for (r, piece) in &pending {
            copy_piece(&mut pixels, self.width as usize, *r, piece);
            // uploaded from the texels now
            self.dirty.set(self.dirty.get().union(r));
        }
        true
    }

    /// Whether an update of `len` texels by `rows` rows at (`x`, `y`)
    /// rewrites every texel.
    fn covers(&self, x: usize, y: usize, len: usize, rows: usize) -> bool {
        x == 0
            && y == 0
            && len == self.width as usize
            && rows == self.height as usize
            && len * rows > 0
    }

    /// `Renderer::updateTexture`.
    pub fn update(&self, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        self.update_from(x, y, w, h, data, rgba_into);
    }

    /// [`update`](Self::update) of an RGBA texture from texels already in
    /// its format: `data` holds native-endian `0xAARRGGBB` texels (what
    /// FFmpeg's `AV_PIX_FMT_RGB32` writes), copied without reordering
    /// their bytes.
    pub fn update_argb(&self, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        debug_assert_eq!(self.kind, TextureType::Rgba);
        self.update_from(x, y, w, h, data, argb_into);
    }

    /// [`update_argb`](Self::update_argb) of all of an RGBA texture held
    /// in RAM from `texels`, its `0xAARRGGBB` texels, without copying them:
    /// the texture takes `texels` and gives its previous texels back in it
    /// (a video's decoder converts its next picture there). `opaque`:
    /// every texel is opaque, as the caller knows (false when unknown).
    /// False, nothing changed, when the texture cannot take them (another
    /// size or kind, its RAM copy released to a GPU backend): copy them
    /// then.
    pub fn swap_argb(&self, texels: &mut Vec<u32>, opaque: bool) -> bool {
        if self.kind != TextureType::Rgba || self.released.get() {
            return false;
        }
        {
            let mut pixels = self.pixels.borrow_mut();
            let Pixels::Rgba(p) = &mut *pixels else {
                return false;
            };
            if p.len() != texels.len() || p.len() != self.width as usize * self.height as usize {
                return false;
            }
            std::mem::swap(p, texels);
        }
        // the texels drawn next frame changed
        crate::core::frame_elision::request();
        self.opaque.set(opaque);
        self.version.set(self.version.get().wrapping_add(1));
        // (no longer a file's decode)
        self.source.set(0);
        self.decode.set(0);
        let side = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        let whole = Rect::new(0, 0, side(self.width), side(self.height));
        self.dirty.set(self.dirty.get().union(&whole));
        self.clear_mips();
        true
    }

    /// [`update`](Self::update) with RGBA texels converted by `convert`
    /// ([`rgba_into`] or [`argb_into`]).
    fn update_from(
        &self,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        data: &[u8],
        convert: fn(&[u8], &mut [u32]) -> bool,
    ) {
        // the texels drawn next frame changed
        crate::core::frame_elision::request();
        let tw = self.width as usize;
        let rows = h.min(self.height.saturating_sub(y)) as usize;
        let len = w.min(self.width.saturating_sub(x)) as usize;
        let (x, y, w) = (x as usize, y as usize, w as usize);
        if self.released.get() {
            self.update_released(
                Rect::new(x as i32, y as i32, len as i32, rows as i32),
                w,
                data,
                convert,
            );
            return;
        }
        // an update of every texel (a video picture) decides alone
        let whole = self.covers(x, y, len, rows);
        match &mut *self.pixels.borrow_mut() {
            Pixels::Rgba(p) => {
                let mut opaque = whole || self.opaque.get();
                for row in 0..rows {
                    let src = &data[row * w * 4..row * w * 4 + len * 4];
                    let start = (y + row) * tw + x;
                    opaque &= convert(src, &mut p[start..start + len]);
                }
                // (a texture that was not opaque is not scanned again until
                // an update rewrites all of it: it stays "unknown")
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
        // (no longer a file's decode)
        self.source.set(0);
        self.decode.set(0);
        let changed = Rect::new(x as i32, y as i32, len as i32, rows as i32);
        self.dirty.set(self.dirty.get().union(&changed));
        self.clear_mips();
    }

    /// `update` of a released texture: the texels of `rect` (`data`, `w`
    /// texels per row) are kept for the GPU backend. An earlier update
    /// the new one covers is dropped (a video or animation frame replaces
    /// the previous one), so a texture updated without being drawn keeps
    /// at most one frame; glyphs added to an atlas never overlap.
    fn update_released(
        &self,
        rect: Rect,
        w: usize,
        data: &[u8],
        convert: fn(&[u8], &mut [u32]) -> bool,
    ) {
        let (len, rows) = (rect.w as usize, rect.h as usize);
        let piece = match self.kind {
            TextureType::Rgba => {
                // the buffer of the last update uploaded, if any: its
                // texels are all overwritten
                let mut p = std::mem::take(&mut *self.spare.borrow_mut());
                p.resize(len * rows, 0);
                let whole = self.covers(rect.x as usize, rect.y as usize, len, rows);
                let mut opaque = whole || self.opaque.get();
                for (row, dst) in p.chunks_exact_mut(len.max(1)).take(rows).enumerate() {
                    opaque &= convert(&data[row * w * 4..row * w * 4 + len * 4], dst);
                }
                // (a texture that was not opaque stays "unknown")
                self.opaque.set(opaque);
                Pixels::Rgba(p)
            }
            TextureType::Alpha => {
                let mut p = Vec::with_capacity(len * rows);
                for row in 0..rows {
                    p.extend_from_slice(&data[row * w..row * w + len]);
                }
                Pixels::Alpha(p)
            }
        };
        self.version.set(self.version.get().wrapping_add(1));
        self.source.set(0);
        self.decode.set(0);
        if rect.is_empty() {
            return;
        }
        let mut pending = self.pending.borrow_mut();
        let mut dropped = 0;
        pending.retain(|(r, p)| {
            let covered = r.intersect(&rect) == *r;
            if covered {
                dropped += p.bytes();
            }
            !covered
        });
        TEXTURE_BYTES.fetch_sub(dropped, Ordering::Relaxed);
        TEXTURE_BYTES.fetch_add(piece.bytes(), Ordering::Relaxed);
        pending.push((rect, piece));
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
        Self::with_pixels(kind, (linear, repeat), (width, height), pixels, opaque)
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
        let wanted = self.mip_wanted(texels_per_pixel);
        if wanted == 0 {
            return None;
        }
        let mut mips = self.mips.borrow_mut();
        self.build_mips(&mut mips, wanted, false);
        // (sampled by a full-size frame: no longer a motion's level)
        let (built, kept) = self.mip_count.get();
        self.mip_count.set((built, kept.max(built.min(wanted))));
        // Bug fixed (MiSTerStation's own renderer): the deepest level built
        // so far was returned, so an image drawn small once was then drawn
        // blurred at larger sizes. The wanted level is returned, the
        // smallest one when the chain ends before it.
        mips.get(wanted - 1).or(mips.last()).cloned()
    }

    /// Builds the levels of `mips` (this texture's) up to `wanted`, or to
    /// the end of the chain (1x1), counting them; with `runs`, the alpha
    /// runs of each level built, unless the texture is opaque.
    fn build_mips(&self, mips: &mut Vec<Rc<MipLevel>>, wanted: usize, runs: bool) {
        while mips.len() < wanted {
            let next = {
                let pixels = self.pixels.borrow();
                let Pixels::Rgba(base) = &*pixels else {
                    return;
                };
                let (sw, sh, src): (u32, u32, &[u32]) = match mips.last() {
                    Some(m) => (m.width, m.height, &m.pixels),
                    None => (self.width, self.height, base),
                };
                if sw <= 1 && sh <= 1 {
                    break;
                }
                let (w, h) = ((sw / 2).max(1), (sh / 2).max(1));
                let pixels = downsample(src, sw, sh, w, h);
                let runs = (runs && !self.opaque.get())
                    .then(|| AlphaRuns::build(&pixels, w as usize, h as usize))
                    .flatten();
                MipLevel {
                    width: w,
                    height: h,
                    pixels,
                    runs,
                }
            };
            TEXTURE_BYTES.fetch_add(next.bytes(), Ordering::Relaxed);
            mips.push(Rc::new(next));
        }
        let kept = self.mip_count.get().1;
        self.mip_count.set((mips.len(), kept));
    }

    /// The level a half-size motion frame samples this texture at when an
    /// image is drawn at `texels_per_pixel` (its image's texels, as
    /// [`mip_for`](Self::mip_for), along its less minified axis; `None`:
    /// not an RGBA texture sampled with `GL_LINEAR` that holds its
    /// texels): level 1 below two texels per pixel, the level
    /// [`mip_for`](Self::mip_for) samples from two on, of this texture's
    /// own chain (0: the texels held are that level, `OptimizeVRAM`
    /// reduced them).
    pub(crate) fn motion_mip_wanted(&self, texels_per_pixel: f32) -> Option<usize> {
        if !self.linear || self.kind != TextureType::Rgba || self.released.get() {
            return None;
        }
        Some(self.mip_wanted(texels_per_pixel.max(2.0)))
    }

    /// The mip levels built: a half-size motion frame samples level `n`
    /// only when this is `n` or more.
    pub(crate) fn mips_built(&self) -> usize {
        self.mip_count.get().0
    }

    /// Bytes the levels up to `level` not built yet would take.
    pub(crate) fn mip_bytes_to(&self, level: usize) -> usize {
        let (mut w, mut h) = (self.width, self.height);
        let mut bytes = 0;
        for l in 1..=level.min(12) {
            if w <= 1 && h <= 1 {
                break;
            }
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
            if l > self.mips_built() {
                bytes += w as usize * h as usize * 4;
            }
        }
        bytes
    }

    /// Builds the levels up to `level` for the half-size frames of a
    /// motion (the owner's decision of 2026-12-05, see the software
    /// renderer's `motion_mips`), with their alpha runs: counted with the
    /// texture's memory (`MaxVRAM`) like any level, but only those a
    /// full-size frame then samples stay after
    /// [`drop_motion_mips`](Self::drop_motion_mips).
    pub(crate) fn build_motion_mips(&self, level: usize) {
        self.build_mips(&mut self.mips.borrow_mut(), level, true);
    }

    /// Bytes of the levels built for a motion
    /// ([`build_motion_mips`](Self::build_motion_mips)) and not sampled
    /// by a full-size frame since.
    pub(crate) fn motion_mip_bytes(&self) -> usize {
        let kept = self.mip_count.get().1;
        self.mips.borrow()[kept.min(self.mips_built())..]
            .iter()
            .map(|m| m.bytes())
            .sum()
    }

    /// Drops the levels [`motion_mip_bytes`](Self::motion_mip_bytes)
    /// counts, uncounting them; returns their bytes.
    pub(crate) fn drop_motion_mips(&self) -> usize {
        let bytes = self.motion_mip_bytes();
        let kept = self.mip_count.get().1;
        let mut mips = self.mips.borrow_mut();
        mips.truncate(kept);
        self.mip_count.set((mips.len(), kept));
        TEXTURE_BYTES.fetch_sub(bytes, Ordering::Relaxed);
        bytes
    }

    /// The level of this texture's own chain [`mip_for`](Self::mip_for)
    /// samples at `texels_per_pixel`, 0 for the texels held: the level
    /// returned is the one at this index minus one in the levels built, or
    /// the last one when the chain ends before it.
    pub(crate) fn mip_wanted(&self, texels_per_pixel: f32) -> usize {
        // also NaN (a degenerate quad): the base level
        let minified = texels_per_pixel >= 2.0;
        // (a released texture is only drawn by a GPU backend)
        if !self.linear || self.kind != TextureType::Rgba || !minified || self.released.get() {
            return 0;
        }
        let reduction = self.full.get().2 as usize;
        // (0: the texels held are the level wanted)
        (mip_exponent(texels_per_pixel) as usize)
            .min(12)
            .saturating_sub(reduction)
    }

    /// Drops the mip levels (the texels changed), uncounting them.
    fn clear_mips(&self) {
        let mut mips = self.mips.borrow_mut();
        let bytes: usize = mips.iter().map(|m| m.bytes()).sum();
        TEXTURE_BYTES.fetch_sub(bytes, Ordering::Relaxed);
        mips.clear();
        self.mip_count.set((0, 0));
        if let Some(runs) = self.alpha_runs.borrow_mut().take() {
            TEXTURE_BYTES.fetch_sub(runs.bytes(), Ordering::Relaxed);
        }
    }

    /// Builds the alpha runs of an RGBA texture that is neither opaque nor
    /// released ([`AlphaRuns`]) when a second frame (`frame`: the software
    /// renderer's frame number, from 1) draws the same texels: a texture
    /// updated on every frame (an animation) never pays for them. Counted
    /// with the texture's memory (`MaxVRAM`). Rasterizations outside the
    /// frame's prepare pass (`frame` 0: offscreen, `rasterize_area`, the
    /// MiSTer video key's second pass) neither build them nor count as a
    /// frame that saw the texels.
    pub(crate) fn prepare_alpha_runs(&self, frame: u64) {
        if frame == 0 || self.kind != TextureType::Rgba || self.opaque.get() || self.released.get()
        {
            return;
        }
        if self.alpha_runs.borrow().is_some() {
            return;
        }
        let version = self.version.get();
        match self.runs_seen.get() {
            // these texels have too many runs: not scanned again until
            // they change
            (v, RUNS_FAILED) if v == version => return,
            (v, f) if v == version && f != 0 && f != frame => {}
            (v, f) if v == version && f == frame => return,
            _ => {
                self.runs_seen.set((version, frame));
                return;
            }
        }
        let pixels = self.pixels.borrow();
        let Pixels::Rgba(texels) = &*pixels else {
            return;
        };
        let runs = AlphaRuns::build(texels, self.width as usize, self.height as usize);
        if let Some(runs) = runs {
            TEXTURE_BYTES.fetch_add(runs.bytes(), Ordering::Relaxed);
            *self.alpha_runs.borrow_mut() = Some(runs);
        } else {
            // remembered until the next update (a new version): every
            // frame drawing them would scan and allocate again
            self.runs_seen.set((version, RUNS_FAILED));
        }
    }
}

/// [`Texture::prepare_alpha_runs`]'s mark (in place of a frame number) of
/// texels that do not qualify for [`AlphaRuns`].
const RUNS_FAILED: u64 = u64::MAX;

/// Copies `piece` (the packed texels of `r`) into `pixels`, a texture
/// `width` texels wide.
fn copy_piece(pixels: &mut Pixels, width: usize, r: Rect, piece: &Pixels) {
    let (rx, ry, rw) = (r.x as usize, r.y as usize, r.w as usize);
    if rw == 0 {
        return;
    }
    match (pixels, piece) {
        (Pixels::Rgba(dst), Pixels::Rgba(src)) => {
            for (row, s) in src.chunks_exact(rw).enumerate() {
                let start = (ry + row) * width + rx;
                dst[start..start + rw].copy_from_slice(s);
            }
        }
        (Pixels::Alpha(dst), Pixels::Alpha(src)) => {
            for (row, s) in src.chunks_exact(rw).enumerate() {
                let start = (ry + row) * width + rx;
                dst[start..start + rw].copy_from_slice(s);
            }
        }
        _ => {}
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

/// Copies native-endian `0xAARRGGBB` texels (as bytes) to `out`; returns
/// whether every texel written is opaque, as [`rgba_into`].
fn argb_into(data: &[u8], out: &mut [u32]) -> bool {
    let mut alpha = 0xFF00_0000;
    for (dst, s) in out.iter_mut().zip(data.as_chunks::<4>().0) {
        *dst = u32::from_ne_bytes(*s);
        alpha &= *dst;
    }
    alpha == 0xFF00_0000
}

/// Every `0xAARRGGBB` texel is opaque.
fn all_opaque(texels: &[u32]) -> bool {
    texels.iter().fold(0xFF00_0000, |acc, t| acc & t) == 0xFF00_0000
}

/// `ceil(2^31 / a)` at index `a`, for the alpha sums `a` of
/// [`downsample`] (1 to 1020; index 0 unused): see [`div_alpha`].
static RECIPROCALS: [u32; 1021] = reciprocals();

#[allow(clippy::cast_possible_truncation, reason = "below 2^31")]
const fn reciprocals() -> [u32; 1021] {
    let mut r = [0u32; 1021];
    let mut a = 1;
    while a < r.len() {
        r[a] = (1u64 << 31).div_ceil(a as u64) as u32;
        a += 1;
    }
    r
}

/// `n / a` (floor) for `n` below `2^18` and `a` in `1..=1020`: a
/// multiplication by [`RECIPROCALS`]. The Cortex-A9 has no division
/// instruction (a call of about 50 cycles); building a 1920x1080 image's
/// first level divides 1.5 million times. Exact: with `m = ceil(2^31 / a)
/// = (2^31 + e) / a`, `0 <= e < a`, `n * m / 2^31 = n / a + n * e / (a *
/// 2^31)`, whose second term is below `1 / a` (`n * e < 2^28`): it never
/// reaches the next integer, `n / a` being at most `1 - 1 / a` past one.
#[inline]
#[allow(clippy::cast_possible_truncation, reason = "below 2^18")]
fn div_alpha(n: u32, a: u32) -> u32 {
    debug_assert!(n < 1 << 18 && (1..=1020).contains(&a));
    ((u64::from(n) * u64::from(RECIPROCALS[a as usize])) >> 31) as u32
}

/// [`downsample`]'s average of four texels of the same alpha `a` (not
/// 0): each channel's sum over four, floored, what the premultiplied
/// average gives (`a s / 4a`), two channels at a time; the alpha kept.
#[inline]
fn even_average(block: [u32; 4]) -> u32 {
    let sum = |mask: u32| block.iter().map(|c| c & mask).sum::<u32>();
    (block[0] & 0xFF00_0000)
        | (sum(0x00FF_00FF) >> 2 & 0x00FF_00FF)
        | (sum(0x0000_FF00) >> 2 & 0x0000_FF00)
}

fn downsample(src: &[u32], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u32> {
    let sw_us = sw as usize;
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let y0 = (y * 2).min(sh - 1) as usize;
        let y1 = (y * 2 + 1).min(sh - 1) as usize;
        let (r0, r1) = (&src[y0 * sw_us..][..sw_us], &src[y1 * sw_us..][..sw_us]);
        if sw == 1 {
            // (the one column twice)
            out.push(average_block([r0[0], r0[0], r1[0], r1[0]]));
            continue;
        }
        // (`w` is `sw / 2`: the pairs of columns, an odd last one left out)
        for (a, b) in r0.as_chunks::<2>().0.iter().zip(r1.as_chunks::<2>().0) {
            out.push(average_block([a[0], a[1], b[0], b[1]]));
        }
    }
    out
}

/// The average of a 2x2 block of texels (a level's texel, [`downsample`]).
#[inline]
fn average_block(block: [u32; 4]) -> u32 {
    // (four equal alphas: the premultiplied average is the straight one,
    // a transparent block 0)
    let alpha = block[0] & 0xFF00_0000;
    if block.iter().all(|c| c & 0xFF00_0000 == alpha) {
        return if alpha == 0 { 0 } else { even_average(block) };
    }
    // Average with premultiplied alpha so fully transparent texels
    // don't bleed their meaningless color into the edges.
    let mut acc = [0u32; 4];
    for c in block {
        let a = c >> 24;
        acc[0] += a;
        acc[1] += ((c >> 16) & 0xFF) * a;
        acc[2] += ((c >> 8) & 0xFF) * a;
        acc[3] += (c & 0xFF) * a;
    }
    let a = acc[0];
    if a == 0 {
        0
    } else {
        ((a / 4) << 24)
            | (div_alpha(acc[1], a) << 16)
            | (div_alpha(acc[2], a) << 8)
            | div_alpha(acc[3], a)
    }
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
    /// The same setup and the same vertices, bit for bit (see
    /// [`same_vertices`]).
    fn eq(&self, o: &Self) -> bool {
        self.same_setup(o) && same_vertices(&self.verts, &o.verts)
    }
}

/// The bits of a vertex, field by field.
#[inline(always)]
fn vertex_bits(v: &Vertex) -> [u32; 5] {
    [
        v.pos.x.to_bits(),
        v.pos.y.to_bits(),
        v.tex.x.to_bits(),
        v.tex.y.to_bits(),
        v.col,
    ]
}

/// Whether two vertex slices hold the same vertices, bit for bit: what
/// tells two frames' commands apart. Equal bits draw the same pixels; the
/// only floats equal with different bits, `0.0` and `-0.0`, then compare
/// unequal, which at most repaints an area with the same pixels (a NaN
/// position is never recorded). Compared four vertices at a time, as an OR
/// of XORs without a branch per field (vectorized), where `f32`'s `==`
/// costs a compare and a branch per field.
fn same_vertices(a: &[Vertex], b: &[Vertex]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let (ca, ra) = a.as_chunks::<4>();
    let (cb, rb) = b.as_chunks::<4>();
    let differ = |x: &[Vertex], y: &[Vertex]| {
        x.iter().zip(y).fold(0, |acc, (x, y)| {
            let (x, y) = (vertex_bits(x), vertex_bits(y));
            acc | (x[0] ^ y[0]) | (x[1] ^ y[1]) | (x[2] ^ y[2]) | (x[3] ^ y[3]) | (x[4] ^ y[4])
        })
    };
    ca.iter().zip(cb).all(|(x, y)| differ(x, y) == 0) && differ(ra, rb) == 0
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
    /// The solid frame the commands draw around the screen, when they
    /// draw one ([`set_frame_border`]).
    frame_border: Option<FrameBorder>,
    /// The video drawn by MiSTer's FPGA compositor ([`draw_video_key`]).
    video_key: Option<VideoKey>,
    /// Inside Batocera's screen margin, on MiSTer's menu core: the frame
    /// on the layout screen too ([`margin::Layout`], recorded while the
    /// backend asks for it, [`set_layout_wanted`]); `None` otherwise.
    layout: Option<Box<margin::Layout>>,
    /// The last frame's layout, emptied, kept for the next frame recorded
    /// in this list (no allocation per frame); dropped after a frame
    /// without one.
    spare_layout: Option<Box<margin::Layout>>,
}

/// A solid frame of one opaque color around the screen, drawn by the
/// frame's last commands (the Sinden light gun's border, Batocera's
/// `renderSindenBorders`): `left`, `top`, `right` and `bottom` pixels wide
/// on each side. Not part of ES. A display that shows half-size motion
/// frames (MiSTer's menu core, see the software renderer's `half`) can
/// leave these pixels out of the frame it draws and show them itself, at
/// the full size, so that the frame stays sharp and exact while the screen
/// moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameBorder {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    /// `0xRRGGBB`.
    pub color: u32,
}

/// The axes along which a motion frame of the software renderer is drawn
/// at half the size, and which the display scales 2x (MiSTer's menu core;
/// not part of ES, see the software renderer's `half` and `ladder`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Halved {
    /// Both ways: 960x540 at 1080p (P1080-6).
    #[default]
    Both,
    /// The columns only: 960x1080 (Q1, a horizontal motion).
    Columns,
    /// The rows only: 1920x540 (Q1, a vertical motion).
    Rows,
}

impl Halved {
    /// Whether the columns are halved (the frame is half as wide).
    #[must_use]
    pub fn x(self) -> bool {
        self != Self::Rows
    }

    /// Whether the rows are halved (the frame is half as high).
    #[must_use]
    pub fn y(self) -> bool {
        self != Self::Columns
    }
}

/// Where the display shows a half-size motion frame (MiSTer's menu core,
/// see the software renderer's `half`): scaled 2x along the axes
/// `halved` names, on the whole screen or inside `border`; or, with a
/// `window`, a frame of the whole layout screen inside Batocera's screen
/// margin ([`margin::Layout`]) scaled into that window, the margin's
/// inside, `border` around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HalfPlace {
    /// The frame around the screen the display shows at the full size.
    pub border: Option<FrameBorder>,
    pub halved: Halved,
    /// The rectangle of the screen the frame is scaled into (the screen
    /// margin's inside); `None`: 2x, inside `border` or on the whole
    /// screen.
    pub window: Option<Rect>,
}

/// A video the FPGA compositor of MiSTerStation's menu core shows under
/// the UI (MiSTer only, see `app::mister::compositor`): its quad is
/// command `cmd` of the list, drawn untextured in black (the vertex
/// colors' alpha kept); the software renderer draws the area a second
/// time with the quad in `white` (the picture's vertex color) and keeps,
/// in each pixel's top byte, how much of the video shows through (255
/// minus the difference), so that the core's premultiplied blending of
/// the frame over the video gives the picture drawn in software.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoKey {
    pub cmd: usize,
    /// `0xRRGGBBAA`, the same on the quad's four vertices.
    pub white: u32,
}

impl DisplayList {
    pub const fn new() -> Self {
        Self {
            cmds: Vec::new(),
            verts: Vec::new(),
            frame_border: None,
            video_key: None,
            layout: None,
            spare_layout: None,
        }
    }

    /// Inside Batocera's screen margin (MiSTer's menu core): the frame on
    /// the layout screen too, one command for each of the list's (see
    /// [`margin::Layout`]).
    #[must_use]
    pub fn layout(&self) -> Option<&margin::Layout> {
        self.layout.as_deref()
    }

    /// The frame the commands draw around the screen, if any
    /// ([`set_frame_border`]).
    #[must_use]
    pub fn frame_border(&self) -> Option<FrameBorder> {
        self.frame_border
    }

    /// The video key of the frame, if any ([`draw_video_key`]).
    pub fn video_key(&self) -> Option<VideoKey> {
        self.video_key
    }

    /// The key's area and color, to tell two frames' keys apart.
    pub fn video_key_area(&self) -> Option<(Rect, u32)> {
        self.video_key
            .and_then(|k| Some((self.cmds.get(k.cmd)?.bounds, k.white)))
    }

    /// The commands, in drawing order.
    pub fn cmds(&self) -> &[ListCmd] {
        &self.cmds
    }

    /// The vertex arena: every command's vertices, in command order.
    #[cfg(any(feature = "perf-stats", test))]
    pub fn vertices(&self) -> &[Vertex] {
        &self.verts
    }

    /// The vertices of `cmd`, one of this list's commands.
    pub fn verts(&self, cmd: &ListCmd) -> &[Vertex] {
        &self.verts[cmd.verts.range()]
    }

    #[cfg(any(feature = "perf-stats", test))]
    pub fn len(&self) -> usize {
        self.cmds.len()
    }

    #[cfg(any(feature = "perf-stats", test))]
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    /// The commands with their vertices.
    pub fn iter(&self) -> impl Iterator<Item = (&ListCmd, &[Vertex])> {
        self.cmds.iter().map(|c| (c, &self.verts[c.verts.range()]))
    }

    /// Whether `a` (a command of this list) draws exactly what `b` (a
    /// command of `other`) draws: [`DrawCmd`]'s `==` (vertices compared
    /// bit for bit).
    pub fn same_cmd(&self, a: &ListCmd, other: &DisplayList, b: &ListCmd) -> bool {
        a.same_setup(b)
            && a.verts.len() == b.verts.len()
            && same_vertices(self.verts(a), other.verts(b))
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
        self.frame_border = None;
        self.video_key = None;
        // (kept for the next frame's layout; freed after a frame without
        // one)
        self.spare_layout = self.layout.take().map(|mut l| {
            l.list.clear();
            l
        });
    }

    /// Drops the first `n` commands and their vertices (in place, no
    /// allocation), unless the video key is one of them (its command is
    /// MiSTer's video, which the key's area keeps): the list then stays
    /// as it is.
    pub fn drop_head(&mut self, n: usize) {
        if n == 0 || n > self.cmds.len() || self.video_key.is_some_and(|k| k.cmd < n) {
            return;
        }
        // (the layout's commands are the list's, one for one)
        if let Some(l) = &mut self.layout {
            l.list.drop_head(n);
        }
        let Some(start) = self.cmds.get(n).map(|c| c.verts.start) else {
            // every command (the video key is not one of them: none)
            self.verts.clear();
            self.cmds.clear();
            return;
        };
        self.verts.drain(..start as usize);
        self.cmds.drain(..n);
        for c in &mut self.cmds {
            c.verts.start -= start;
            c.verts.end -= start;
        }
        if let Some(key) = &mut self.video_key {
            key.cmd -= n;
        }
    }

    /// Leaves command `i` out of the frame in place (MiSTer's menu core:
    /// a part of the bottom image that a layer under the frame shows, see
    /// [`Backend::background_head`]): it draws nothing (its clip and
    /// bounds emptied), the other commands keep their places (and the
    /// layout's, one for one).
    pub fn blank(&mut self, i: usize) {
        if let Some(l) = &mut self.layout {
            l.list.blank(i);
        }
        if let Some(c) = self.cmds.get_mut(i) {
            c.clip = Rect::default();
            c.bounds = Rect::default();
        }
    }

    /// Appends `cmd`, a command of another list, with its vertices
    /// `verts` (no allocation once the capacity is there).
    ///
    /// # Panics
    ///
    /// With more than 4 G vertices.
    pub fn push_cmd(&mut self, cmd: &ListCmd, verts: &[Vertex]) {
        let index = |n: usize| u32::try_from(n).expect("a vertex arena under 4 G vertices");
        let start = index(self.verts.len());
        self.verts.extend_from_slice(verts);
        let span = VertexSpan {
            start,
            end: index(self.verts.len()),
        };
        self.cmds.push(cmd.with_verts(span));
    }

    /// A copy of the first `n` commands of the list (their textures
    /// shared) and their vertices; no frame border, no video key.
    #[must_use]
    pub fn copy_prefix(&self, n: usize) -> Self {
        let cmds = &self.cmds[..n.min(self.cmds.len())];
        let end = cmds.last().map_or(0, |c| c.verts.end as usize);
        Self {
            cmds: cmds.to_vec(),
            verts: self.verts[..end].to_vec(),
            ..Self::new()
        }
    }

    /// A copy of the list: its commands (their textures shared), vertices
    /// and frame border; no video key, no layout.
    #[must_use]
    pub fn copy(&self) -> Self {
        Self {
            cmds: self.cmds.clone(),
            verts: self.verts.clone(),
            frame_border: self.frame_border,
            ..Self::new()
        }
    }

    /// Tests: a copy of the whole list, its video key and layout included.
    #[cfg(test)]
    #[must_use]
    pub fn copy_all(&self) -> Self {
        Self {
            video_key: self.video_key,
            layout: self.layout.as_ref().map(|l| {
                Box::new(margin::Layout {
                    viewport: l.viewport,
                    list: l.list.copy_all(),
                })
            }),
            ..self.copy()
        }
    }

    /// Tests: `layout` as the list's layout, shown inside `viewport`.
    #[cfg(test)]
    pub fn set_layout(&mut self, viewport: margin::Viewport, layout: Self) {
        self.layout = Some(Box::new(margin::Layout {
            viewport,
            list: layout,
        }));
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
            && same_vertices(&self.verts, &o.verts)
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

    /// The window's new size (see [`resize`]). The default: nothing, the
    /// frames keep the size the backend was made for.
    #[cfg(not(feature = "mister-system"))]
    fn resize(&mut self, geometry: Geometry) {
        let _ = geometry;
    }

    /// How many of the first commands of `list` (a complete frame) the
    /// backend's pixels do not depend on: a later command writes every
    /// pixel of the screen with a value that does not depend on what is
    /// under it. [`swap_buffers`] drops them before the frame is drawn,
    /// so that they neither change the frame's diff with the previous one
    /// nor break the common prefix the software renderer's caches rely on.
    /// The default (GPU backends): none, the list as recorded.
    fn hidden_head(&self, list: &DisplayList) -> usize {
        let _ = list;
        0
    }

    /// MiSTer's menu core (not in ES): how many of the first commands of
    /// `list` (a complete frame, its hidden head already dropped) a
    /// hardware layer under the frame shows instead (the bottom image of
    /// the frame while it moves, or under the frames of a motion, see the
    /// software renderer's `background`); [`swap_buffers`] drops them, and
    /// the backend draws the rest over transparent black, keeping each
    /// pixel's alpha. The backend may also blank later commands the layer
    /// shows ([`DisplayList::blank`]: the same image drawn again in
    /// another part of the screen). `allowed`: the frame is the view alone
    /// (no menu, no screensaver hiding it). The default: none.
    fn background_head(&mut self, list: &mut DisplayList, allowed: bool) -> usize {
        let _ = (list, allowed);
        0
    }

    /// MiSTer's menu core (not in ES): how many of the first commands of
    /// `list` (a complete frame, its hidden head already dropped) the
    /// page of the frame's camera group (`page`, see [`pages`]) shows
    /// instead in a hardware layer under the frame; [`swap_buffers`] drops
    /// them, and the backend draws the rest over transparent black,
    /// keeping each pixel's alpha. Called for every frame (`page` is
    /// `None` without a group), before [`background_head`](Self::background_head),
    /// which is asked only when it returns 0. `allowed`: as there. The
    /// default: none.
    fn page_head(
        &mut self,
        list: &DisplayList,
        page: Option<&PageFrame<'_>>,
        allowed: bool,
    ) -> usize {
        let _ = (list, page, allowed);
        0
    }

    /// MiSTer's menu core (not in ES): after the frame (`presented`: it
    /// changed the screen), a step of the page drawn ahead of the
    /// camera's next move (see [`pages`]), if any. The default: none.
    fn page_ahead(&mut self, presented: bool) {
        let _ = presented;
    }

    /// MiSTer's menu core (not in ES): the frame's sprite candidates
    /// (`frame`, see [`sprites`]; `None` without any), after
    /// [`page_head`](Self::page_head) and
    /// [`background_head`](Self::background_head) dropped their commands:
    /// the backend takes those a hardware sprite layer shows out of
    /// `list` and draws the rest. Called for every frame. `allowed`: as
    /// there. The default: none.
    fn sprite_frame(
        &mut self,
        list: &mut DisplayList,
        frame: Option<&SpriteFrame<'_>>,
        allowed: bool,
    ) {
        let _ = (list, frame, allowed);
    }

    /// MiSTer's menu core (not in ES): after a frame (`list` as drawn,
    /// its candidates `frame`; `presented`: it showed something), the
    /// sources of the candidates of a screen at rest may be made ahead (see
    /// [`sprites`]). Called for every frame. The default: nothing.
    fn sprite_ahead(
        &mut self,
        list: &DisplayList,
        frame: Option<&SpriteFrame<'_>>,
        presented: bool,
    ) {
        let _ = (list, frame, presented);
    }

    /// What the last [`render_list`](Self::render_list) did. The default is the GPU
    /// backends': they redraw and swap every frame, and the swap waits for
    /// the vertical blank when `VSync` is on (with `VSync` off ES's swap
    /// does not wait either).
    fn last_swap(&self) -> Swap {
        Swap::Synced
    }

    /// After a frame that changed nothing ([`Swap::Unchanged`]): waits for
    /// the display's next refresh and returns true when the display paces
    /// its frames on its refreshes (MiSTer's menu core with two pages,
    /// P1080-5), so that the main loop's next frame starts on one. False
    /// (nothing waited) by default.
    fn wait_refresh(&mut self) -> bool {
        false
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

    /// Batocera's `Renderer::getDriverInformation`: the graphics API and
    /// what the driver says of itself, as `(label, value)` rows (the VIDEO
    /// DRIVER group of a Batocera installation's INFORMATION). Asked when
    /// that screen opens; empty for backends that say nothing.
    fn driver_information(&mut self) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// The state ES keeps in `namespace Renderer` statics.
struct State {
    /// The window geometry, read only by omxplayer's overlay placement.
    #[cfg(feature = "omxplayer")]
    window_width: i32,
    #[cfg(feature = "omxplayer")]
    window_height: i32,
    #[cfg(feature = "omxplayer")]
    screen_offset_x: i32,
    #[cfg(feature = "omxplayer")]
    screen_offset_y: i32,
    screen_rotate: i32,
    /// The matrix the vertices are recorded with: the last [`set_matrix`],
    /// followed by the screen margin's scale and offset when there is one.
    matrix: Transform,
    /// Batocera's screen margin ([`set_screen_margin`]): `None` without
    /// one, the frames are then exactly ES's.
    viewport: Option<margin::Viewport>,
    /// The last [`set_matrix`] while there is a screen margin (`matrix`
    /// is that matrix without one).
    user_matrix: Transform,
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
    /// MiSTer's menu core: a camera group is recorded in page space
    /// (`pages.recording() && !offscreen`, kept up to date by
    /// [`sync_paging`]: one load where a frame without a group records).
    paging: bool,
    /// [`record`] takes its out-of-the-way path: a camera group
    /// ([`State::paging`]) or the frame's layout (inside a screen margin,
    /// [`margin::Layout`]) records the command too. Kept up to date by
    /// [`sync_paging`]: one load where a frame without either records.
    record_slow: bool,
    /// The bound texture is sampled with `GL_LINEAR` both ways (only with
    /// Batocera's rendering, see [`set_texture_linear`]).
    smooth: bool,
    /// Not in ES (MiSTer's menu core): the frame's camera group, recorded
    /// in page space as well ([`begin_page_group`], see [`pages`]).
    pages: pages::Recorder,
    /// Not in ES (MiSTer's menu core): the frame's sprite candidates
    /// ([`begin_sprite`], see [`sprites`]).
    sprites: sprites::Recorder,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        #[cfg(feature = "omxplayer")]
        window_width: 0,
        #[cfg(feature = "omxplayer")]
        window_height: 0,
        #[cfg(feature = "omxplayer")]
        screen_offset_x: 0,
        #[cfg(feature = "omxplayer")]
        screen_offset_y: 0,
        screen_rotate: 0,
        matrix: Transform::IDENTITY,
        viewport: None,
        user_matrix: Transform::IDENTITY,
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
        paging: false,
        record_slow: false,
        smooth: false,
        pages: pages::Recorder::default(),
        sprites: sprites::Recorder::default(),
    });
    /// Batocera's rendering ([`set_batocera_rendering`]): a `Cell` of its
    /// own, read without borrowing the state (one load where ES's
    /// rendering is kept).
    static BATOCERA: Cell<bool> = const { Cell::new(false) };
    /// The frame being recorded may show its bottom image in a hardware
    /// layer ([`allow_background_layer`]); taken by [`swap_buffers`].
    static BACKGROUND_ALLOWED: Cell<bool> = const { Cell::new(false) };
    /// A held direction waits for its list's next step in the frame being
    /// recorded ([`hold_motion`]); cleared by [`swap_buffers`].
    static MOTION_HELD: Cell<bool> = const { Cell::new(false) };
    /// The backend can show pages of camera groups now
    /// ([`pages_wanted`]); set by the backend at each frame.
    static PAGES_WANTED: Cell<bool> = const { Cell::new(false) };
    /// The backend can show sprites now ([`sprites_wanted`]); set by the
    /// backend at each frame.
    static SPRITES_WANTED: Cell<bool> = const { Cell::new(false) };
    /// The pages drawn ahead ([`pages_ahead`], [`page_ready`]); set by
    /// the backend.
    static PAGES_AHEAD: Cell<PagesAhead> = const { Cell::new(PagesAhead::NONE) };
    /// The backend shows frames inside a screen margin from the layout
    /// screen ([`set_layout_wanted`]); set by the backend at each frame.
    static LAYOUT_WANTED: Cell<bool> = const { Cell::new(false) };
    /// How the last frame shown was drawn ([`frame_halved`]); set by the
    /// backend at each frame it draws.
    static FRAME_HALVED: Cell<Option<Halved>> = const { Cell::new(None) };
}

/// What the backend tells the views of the pages it draws ahead.
#[derive(Clone, Copy)]
struct PagesAhead {
    /// The pages the surface holds at once (0: none drawn ahead).
    slots: u8,
    /// The keys of the pages ready (0: none).
    ready: [u64; 4],
    /// A view asked for one since the backend last looked.
    asked: bool,
}

impl PagesAhead {
    const NONE: Self = Self {
        slots: 0,
        ready: [0; 4],
        asked: false,
    };
}

/// [`State::paging`] and [`State::record_slow`] after a group opened or
/// closed, the offscreen recording started or ended, or the recorded list
/// or its layout changed.
fn sync_paging(s: &mut State) {
    s.paging = s.pages.recording() && !s.offscreen;
    s.record_slow = s.paging || s.list.layout.is_some();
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

impl Geometry {
    /// `Renderer::pushClipRect`'s transform: a rectangle in screen
    /// coordinates to window coordinates (top-left origin), applying
    /// `ScreenOffsetX/Y` and `ScreenRotate` (quarter turns clockwise). The
    /// whole screen gives `Renderer::init`'s viewport.
    pub fn screen_rect_to_window(&self, b: Rect) -> Rect {
        let (ww, wh) = (self.window_width, self.window_height);
        let (ox, oy) = (self.screen_offset_x, self.screen_offset_y);
        match self.screen_rotate {
            1 => Rect::new(ww - oy - b.y - b.h, ox + b.x, b.h, b.w),
            2 => Rect::new(ww - ox - b.x - b.w, wh - oy - b.y - b.h, b.w, b.h),
            3 => Rect::new(oy + b.y, wh - ox - b.x - b.w, b.h, b.w),
            _ => Rect::new(ox + b.x, oy + b.y, b.w, b.h),
        }
    }

    /// Inverse of [`Self::screen_rect_to_window`] for one pixel: the
    /// screen pixel shown at window pixel `(wx, wy)`.
    pub fn window_to_screen(&self, wx: i32, wy: i32) -> (i32, i32) {
        let (ww, wh) = (self.window_width, self.window_height);
        let (ox, oy) = (self.screen_offset_x, self.screen_offset_y);
        match self.screen_rotate {
            1 => (wy - ox, ww - oy - 1 - wx),
            2 => (ww - ox - 1 - wx, wh - oy - 1 - wy),
            3 => (wh - ox - 1 - wy, wx - oy),
            _ => (wx - ox, wy - oy),
        }
    }
}

/// `Renderer::init`: installs the backend that will receive frames.
pub fn init(geometry: Geometry, backend: Box<dyn Backend>) {
    set_screen_size(geometry.screen_width, geometry.screen_height);
    with(|s| {
        #[cfg(feature = "omxplayer")]
        {
            s.window_width = geometry.window_width;
            s.window_height = geometry.window_height;
            s.screen_offset_x = geometry.screen_offset_x;
            s.screen_offset_y = geometry.screen_offset_y;
        }
        s.screen_rotate = geometry.screen_rotate;
        // (a new screen: the window sets the margin again for its size)
        if s.viewport.take().is_some() {
            s.matrix = s.user_matrix;
        }
        s.scissor = Rect::new(0, 0, geometry.screen_width, geometry.screen_height);
        s.clip_stack.clear();
        s.list.clear();
        s.prev.clear();
        s.force = true;
        s.backend = Some(backend);
        s.screen_effects.clear();
        s.had_screen_effects = false;
        s.pages.reset();
        sync_paging(s);
    });
    PAGES_WANTED.set(false);
    PAGES_AHEAD.set(PagesAhead::NONE);
    LAYOUT_WANTED.set(false);
    FRAME_HALVED.set(None);
    MOTION_HELD.set(false);
}

/// The window has another size than the backend was made for (a window
/// placed on another screen by its manager: Batocera's control center):
/// the screen follows it, the next frame is drawn whole.
#[cfg(not(feature = "mister-system"))]
pub fn resize(geometry: Geometry) {
    set_screen_size(geometry.screen_width, geometry.screen_height);
    with(|s| {
        s.scissor = Rect::new(0, 0, geometry.screen_width, geometry.screen_height);
        s.clip_stack.clear();
        s.force = true;
        if let Some(backend) = &mut s.backend {
            backend.resize(geometry);
        }
    });
}

/// `Renderer::getDriverInformation()`: the backend's
/// [`Backend::driver_information`], empty without a backend.
pub fn get_driver_information() -> Vec<(String, String)> {
    with(|s| {
        s.backend
            .as_mut()
            .map(|b| b.driver_information())
            .unwrap_or_default()
    })
}

/// `Renderer::deinit`: drops the backend (and with it the window/display).
pub fn deinit() -> Option<Box<dyn Backend>> {
    with(|s| {
        s.list.clear();
        s.prev.clear();
        s.texture = None;
        s.pages.reset();
        sync_paging(s);
        s.backend.take()
    })
}

#[cfg(feature = "omxplayer")]
pub fn get_window_width() -> i32 {
    with(|s| s.window_width)
}

#[cfg(feature = "omxplayer")]
pub fn get_window_height() -> i32 {
    with(|s| s.window_height)
}

pub fn get_screen_width() -> i32 {
    screen_width()
}

pub fn get_screen_height() -> i32 {
    screen_height()
}

#[cfg(feature = "omxplayer")]
pub fn get_screen_offset_x() -> i32 {
    with(|s| s.screen_offset_x)
}

#[cfg(feature = "omxplayer")]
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

/// After a frame whose [`swap_buffers`] changed nothing: waits for the
/// display's next refresh when the display paces its frames on them
/// ([`Backend::wait_refresh`]); false when nothing waited.
#[must_use]
pub fn wait_refresh() -> bool {
    with(|s| s.backend.as_deref_mut().is_some_and(Backend::wait_refresh))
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

/// [`create_texture`] of an RGBA texture from its texels made ahead
/// ([`ArgbTexels`]): the same texture, without the conversion and copy.
#[must_use]
pub fn create_texture_from(linear: bool, repeat: bool, texels: ArgbTexels) -> TextureRef {
    Texture::from_texels(linear, repeat, texels)
}

/// `Renderer::updateTexture`.
pub fn update_texture(texture: &TextureRef, x: u32, y: u32, width: u32, height: u32, data: &[u8]) {
    texture.update(x, y, width, height, data);
}

/// [`update_texture`] from native-endian `0xAARRGGBB` texels (see
/// [`Texture::update_argb`]).
pub fn update_texture_argb(
    texture: &TextureRef,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    data: &[u8],
) {
    texture.update_argb(x, y, width, height, data);
}

/// [`update_texture_argb`] of a whole picture without copying it
/// ([`Texture::swap_argb`]): false when the texture cannot take `texels`
/// (they are then copied).
pub fn swap_texture_argb(texture: &TextureRef, texels: &mut Vec<u32>, opaque: bool) -> bool {
    texture.swap_argb(texels, opaque)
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
    let mut r = *m;
    if !batocera_rendering() {
        r.round();
    }
    with(|s| {
        match s.viewport {
            None => s.matrix = r,
            // Batocera: the viewport shows the screen inside the margin
            Some(v) => {
                s.user_matrix = r;
                s.matrix = v.map_matrix(&r);
            }
        }
        // MiSTer's menu core: the camera group's page-space matrix
        if s.paging {
            s.pages.set_matrix(m);
        }
    });
}

/// The matrix the next draws are transformed by (the last
/// [`set_matrix`], rounded with ES's rendering), on the screen: without
/// the screen margin's scale ([`screen_transform`] adds it).
pub fn current_matrix() -> Transform {
    with(|s| {
        if s.viewport.is_some() {
            s.user_matrix
        } else {
            s.matrix
        }
    })
}

/// Batocera's `Renderer::setScreenMargin` (not in ES): from now on what is
/// drawn is laid out on the whole screen and shown inside the screen less
/// `x` pixels on the left and right and `y` on the top and bottom (the
/// inside of a Sinden light gun's border), scaled to it as Batocera's GL
/// viewport scales it (see [`margin`]); `(0, 0)`, the default, draws on the
/// whole screen. The matrix, the clip rectangles pushed and the scissor
/// follow; the margin stays until set again (it is the window's, which sets
/// it on every frame: the hit tests between frames see it too). Returns the
/// margin before.
pub fn set_screen_margin(x: i32, y: i32) -> (i32, i32) {
    with(|s| {
        let old = s.viewport.map_or((0, 0), |v| v.margin);
        if old == (x, y) {
            return old;
        }
        let user = if s.viewport.is_some() {
            s.user_matrix
        } else {
            s.matrix
        };
        s.viewport = margin::Viewport::new(x, y, screen_width(), screen_height());
        s.user_matrix = user;
        s.matrix = s.viewport.map_or(user, |v| v.map_matrix(&user));
        s.scissor = scissor_of(s.clip_stack.last().copied(), s.viewport);
        start_layout(s);
        old
    })
}

/// Not in Batocera (MiSTer's menu core, see [`margin::Layout`]): the
/// backend shows the frames inside a screen margin from the layout screen
/// (half-size motion frames scaled into the margin's inside): from the
/// next frame, the frames inside a margin are recorded on the layout
/// screen too ([`DisplayList::layout`]). Set by the backend at each frame
/// (false by default, and for a new backend): nothing is recorded twice
/// otherwise.
pub fn set_layout_wanted(on: bool) {
    LAYOUT_WANTED.set(on);
}

/// Not in ES (MiSTer's menu core): the axes along which the last frame
/// the backend drew was drawn at half the resolution, a frame of a
/// full-screen motion the display scales 2x (the software renderer's
/// `half`, its rasterizer's frames included); `None` for a frame drawn at
/// the full size, and always with the other backends. What a video player
/// converts its pictures for: the size they are drawn at in those frames.
#[must_use]
pub fn frame_halved() -> Option<Halved> {
    FRAME_HALVED.get()
}

/// Sets [`frame_halved`]: by the backend, for each frame it draws.
pub fn set_frame_halved(halved: Option<Halved>) {
    FRAME_HALVED.set(halved);
}

/// Starts the frame's layout ([`margin::Layout`]) when the frame being
/// recorded is inside a screen margin, the backend wants it, and nothing
/// was recorded yet (the window sets the margin before it draws; a frame
/// that started without the layout keeps none: both lists keep one
/// command for each).
fn start_layout(s: &mut State) {
    let Some(v) = s.viewport else {
        return;
    };
    if s.offscreen
        || !LAYOUT_WANTED.get()
        || !s.list.cmds.is_empty()
        || s.list.layout.as_ref().is_some_and(|l| l.viewport == v)
    {
        return;
    }
    let mut layout = s
        .list
        .layout
        .take()
        .or_else(|| s.list.spare_layout.take())
        .unwrap_or_else(|| {
            Box::new(margin::Layout {
                viewport: v,
                list: DisplayList::new(),
            })
        });
    layout.viewport = v;
    layout.list.clear();
    s.list.layout = Some(layout);
    sync_paging(s);
}

/// The screen margin [`set_screen_margin`] set (`(0, 0)` without one).
#[cfg(test)]
#[must_use]
pub fn screen_margin() -> (i32, i32) {
    with(|s| s.viewport.map_or((0, 0), |v| v.margin))
}

/// The screen margin's viewport, `None` without a margin.
#[must_use]
pub fn viewport() -> Option<margin::Viewport> {
    with(|s| s.viewport)
}

/// `Renderer::getScreenRect(..., viewPort = true)`'s `screenToviewport`:
/// a rectangle of the screen (as laid out) to the pixels showing it, `r`
/// itself without a screen margin.
#[must_use]
pub fn to_viewport(r: Rect) -> Rect {
    with(|s| s.viewport.map_or(r, |v| v.map_rect(r)))
}

/// A matrix placing draws on the screen (as laid out) to the matrix placing
/// them in the pixels showing them: `m` itself without a screen margin.
#[must_use]
pub fn screen_transform(m: &Transform) -> Transform {
    with(|s| s.viewport.map_or(*m, |v| v.map_matrix(m)))
}

/// Runs `f` with what it draws placed directly in the screen's pixels,
/// without the screen margin's scale (the matrices it sets, and the one
/// set before it, place its vertices in pixels); the scissor stays the
/// margin's. For pictures computed in pixels (a frame read back, rows of
/// scanlines). `f` pushes no clip rectangle. Without a screen margin, just
/// `f`.
pub fn in_screen_pixels<R>(f: impl FnOnce() -> R) -> R {
    let Some(v) = with(|s| {
        let v = s.viewport.take();
        if v.is_some() {
            s.matrix = s.user_matrix;
        }
        v
    }) else {
        return f();
    };
    let result = f();
    with(|s| {
        s.viewport = Some(v);
        s.matrix = v.map_matrix(&s.user_matrix);
    });
    result
}

/// The scissor of clip rectangle `top` (the whole screen for none), in
/// the screen's pixels: mapped by Batocera's `screenToviewport` and kept
/// inside the viewport, which GL clips every primitive to.
fn scissor_of(top: Option<Rect>, viewport: Option<margin::Viewport>) -> Rect {
    match (top, viewport) {
        (Some(b), None) => b,
        (None, None) => Rect::new(0, 0, screen_width(), screen_height()),
        (Some(b), Some(v)) => v.map_rect(b).intersect(&v.rect),
        (None, Some(v)) => v.rect,
    }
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
    push_clip::<false>(pos, size, None);
}

/// Not in ES (MiSTer's menu core, see [`pages`]): [`push_clip_rect`], the
/// clip moving with the camera from `page`, its corner in screen
/// coordinates before ES's truncation to whole pixels, `page_size` pixels
/// (what the clip of a still screen covers: a view that shrinks its clip
/// at the screen's edge gives the whole size): in the camera group's page
/// space, that corner moved by the camera, rounded, where the clip of a
/// still screen is (a clip pushed with [`push_clip_rect`] moves by the
/// camera rounded, a pixel off where the component truncated a
/// fraction). The frame's clip is [`push_clip_rect`]'s.
pub fn push_clip_rect_at(pos: Vec2i, size: Vec2i, page: Vec2, page_size: Vec2i) {
    push_clip::<true>(pos, size, Some((page, page_size)));
}

/// [`push_clip_rect`] and [`push_clip_rect_at`]: `AT` gives each its own
/// instance, inlined whole there (one shared instance of the state's
/// closure was left out of line: 1.5 k more instructions for a static
/// frame on the DE10-Nano).
#[allow(clippy::inline_always)] // (`push_clip_rect`'s code as ES's, the group's part cold)
#[inline(always)]
fn push_clip<const AT: bool>(pos: Vec2i, size: Vec2i, page: Option<(Vec2, Vec2i)>) {
    with(|s| {
        let (sw, sh) = (screen_width(), screen_height());
        let mut b = Rect::new(pos.x, pos.y, size.x, size.y);
        if b.w == 0 {
            b.w = sw - b.x;
        }
        if b.h == 0 {
            b.h = sh - b.y;
        }
        // MiSTer's menu core: the clip in the camera group's page space
        if s.paging {
            page_clip(s, b, page);
        }
        if let Some(top) = s.clip_stack.last() {
            // (as ES: the width and height are not cut with the corner)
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
        s.scissor = match s.viewport {
            None => b,
            Some(v) => v.map_rect(b).intersect(&v.rect),
        };
    });
}

/// [`push_clip`]'s part for the camera group (see [`pages`]): the clip
/// `b` (the frame's, before the stack cuts it) in page space, or at
/// `page`. Out of the way of the frames without a group.
#[cold]
#[inline(never)]
fn page_clip(s: &mut State, b: Rect, page: Option<(Vec2, Vec2i)>) {
    /// Past any page's end.
    const END: i32 = 1 << 20;
    #[allow(clippy::cast_possible_truncation)] // (page coordinates)
    let mut r = if let Some((p, size)) = page {
        let c = s.pages.camera();
        Rect::new(
            super::math::round(p.x + c.x) as i32,
            super::math::round(p.y + c.y) as i32,
            size.x,
            size.y,
        )
    } else {
        let (cx, cy) = s.pages.camera_px();
        Rect::new(b.x + cx, b.y + cy, b.w, b.h)
    };
    // as ES's `pushClipRect` (below), a clip starting left of
    // (above) the one under it starts where that one does with its
    // width (height) kept, so it reaches further right (down) by what it was cut:
    // the frame draws what lies past its right edge, as far as the
    // screen goes. The screen moves over the page: in the page,
    // such a clip reaches the page's end. A clip the view places in the
    // page always does: where it does not start left of (above) the
    // screen, its end lies past the screen's (it is a system's or a
    // view's whole screen), so the page is the same with the camera at
    // rest or moving (a page drawn ahead, see `pages`).
    let explicit = page.is_some();
    let top = s.clip_stack.last();
    if explicit || top.is_some_and(|t| t.x > b.x) {
        r.w = END - r.x;
    }
    if explicit || top.is_some_and(|t| t.y > b.y) {
        r.h = END - r.y;
    }
    s.pages.push_clip(r);
}

/// `Renderer::popClipRect`.
pub fn pop_clip_rect() {
    with(|s| {
        if s.clip_stack.pop().is_none() {
            log::error!("Tried to popClipRect while the stack was empty!");
        }
        if s.paging {
            s.pages.pop_clip();
        }
        s.scissor = scissor_of(s.clip_stack.last().copied(), s.viewport);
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

/// MiSTer, FPGA compositor (not in ES): draws a video's quad (`verts`, a
/// triangle strip of four vertices of one color) as the frame's
/// [`VideoKey`] instead of its picture, which the core composes under the
/// UI. Only the first key of a frame counts; the quad is drawn black
/// either way. With a `mask` (an alpha texture, sampled smoothly with its
/// `bool`), the quad is drawn through it as the picture would be: the
/// video shows where the picture's alpha would draw it (Batocera's
/// `roundCorners`).
pub fn draw_video_key(verts: &[Vertex; 4], mask: Option<(&TextureRef, bool)>) {
    let mut black = *verts;
    for v in &mut black {
        v.col &= 0xFF;
    }
    match mask {
        Some((texture, linear)) => {
            bind_texture(Some(texture));
            set_texture_linear(linear);
        }
        None => bind_texture(None),
    }
    let before = with(|s| s.list.cmds.len());
    draw_triangle_strips(&black);
    with(|s| {
        if s.list.cmds.len() > before && s.list.video_key.is_none() {
            let key = VideoKey {
                cmd: before,
                white: verts[0].col,
            };
            s.list.video_key = Some(key);
            // (the layout's command `before` is the same quad)
            if let Some(l) = &mut s.list.layout {
                l.list.video_key = Some(key);
            }
        }
        // (a video under a page is over the core's bandwidth)
        s.pages.spoil();
    });
}

/// Not in ES (the Sinden border of Batocera's `renderSindenBorders`):
/// says that the commands of this frame draw `border` around the screen
/// (see [`FrameBorder`]). The frame's pixels are the same without it.
pub fn set_frame_border(border: FrameBorder) {
    with(|s| s.list.frame_border = Some(border));
}

/// Not in ES (MiSTer's menu core): the frame being recorded is the view
/// alone, with no menu or screensaver over it, so its bottom image may be
/// shown by a hardware layer under the frame while it moves
/// ([`Backend::background_head`]). The window says it for each frame it
/// draws; any other frame (a loading screen, a splash) keeps it in the
/// frame.
pub fn allow_background_layer(allowed: bool) {
    BACKGROUND_ALLOWED.set(allowed);
}

/// Not in ES (MiSTer's menu core, the software renderer's half-size motion
/// frames, see `software::half`): a list's held direction waits for its
/// next step in this frame (ES's scroll tiers step the cursor on their own
/// while a direction is held, every 500 ms at first). A full-screen motion
/// going on does not end in the pause between two steps: the next step
/// would start it again, and the frames ending and starting it are the
/// most expensive ones. Said by the list at each update; cleared once the
/// frame is swapped.
pub fn hold_motion() {
    MOTION_HELD.set(true);
}

/// Whether a held direction waits for its list's next step in the frame
/// being swapped ([`hold_motion`]), taken: read once a frame by the
/// backend.
pub(crate) fn take_motion_held() -> bool {
    MOTION_HELD.replace(false)
}

/// Not in ES (MiSTer's menu core, see [`pages`]): whether the backend can
/// show the page of a camera group now. A view opens a group
/// ([`begin_page_group`]) only then: without a page layer, nothing is
/// recorded twice.
#[must_use]
pub fn pages_wanted() -> bool {
    PAGES_WANTED.get()
}

/// Not in ES (the views' assets loaded visible first, owner's decisions of
/// 2026-12-14 and 2026-12-15): whether something drawn within `lo`..`hi`
/// (its own coordinates) under the matrix `m` can put a pixel in this
/// frame: it meets the current clip rectangle (the screen without one).
/// Always true while a camera group records its page (a page reaches past
/// the screen) or the draws go to an offscreen list.
#[must_use]
pub fn may_show(m: &Transform, lo: Vec2, hi: Vec2) -> bool {
    use super::math::Vec3;
    with(|s| {
        if s.offscreen || s.pages.recording() {
            return true;
        }
        let screen = Rect::new(0, 0, screen_width(), screen_height());
        let clip = s
            .clip_stack
            .last()
            .map_or(screen, |top| top.intersect(&screen));
        if clip.w <= 0 || clip.h <= 0 {
            return false;
        }
        let (mut min, mut max) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
        for (x, y) in [(lo.x, lo.y), (hi.x, lo.y), (lo.x, hi.y), (hi.x, hi.y)] {
            let p = *m * Vec3::new(x, y, 0.0);
            min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
            max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
        }
        #[allow(clippy::cast_precision_loss)] // (screen coordinates)
        let (cx, cy, cw, ch) = (clip.x as f32, clip.y as f32, clip.w as f32, clip.h as f32);
        // (a pixel more on each side: rounding)
        max.x + 1.0 > cx && max.y + 1.0 > cy && min.x - 1.0 < cx + cw && min.y - 1.0 < cy + ch
    })
}

/// The backend says, at each frame, whether it can show pages
/// ([`pages_wanted`]) for the next one.
pub fn set_pages_wanted(on: bool) {
    PAGES_WANTED.set(on);
}

/// Not in ES (MiSTer's menu core, see [`sprites`]): whether the backend
/// can show sprites now. A view marks a candidate ([`begin_sprite`]) only
/// then: without a sprite layer, nothing is recorded twice.
#[must_use]
pub fn sprites_wanted() -> bool {
    SPRITES_WANTED.get()
}

/// The backend says, at each frame, whether it can show sprites
/// ([`sprites_wanted`]) for the next one.
pub fn set_sprites_wanted(on: bool) {
    SPRITES_WANTED.set(on);
}

/// Not in ES (MiSTer's menu core, see [`sprites`]): the commands drawn
/// until [`end_sprite`] are an element the sprite layer may show, placed
/// by `spec`; `source` draws the same element at the scale and opacity of
/// its source, its corner at the origin (recorded apart, as
/// [`record_offscreen`] records). Nothing while recording offscreen,
/// inside another candidate or a screen margin.
pub fn begin_sprite(spec: SpriteSpec, source: impl FnOnce()) {
    let ok =
        with(|s| s.backend.is_some() && !s.offscreen && !s.sprites.open() && s.viewport.is_none());
    if !ok {
        return;
    }
    let mut list = with(|s| std::mem::take(&mut s.sprites.lists[s.sprites.cur]));
    let start = list.cmds.len();
    record_offscreen_append(&mut list, source);
    let end = list.cmds.len();
    with(|s| {
        let cur = s.sprites.cur;
        s.sprites.lists[cur] = list;
        let at = s.list.cmds.len();
        let clip = s.scissor;
        s.sprites.begin(spec, at, start..end, clip);
    });
}

/// Closes the candidate [`begin_sprite`] opened.
pub fn end_sprite() {
    with(|s| {
        let end = s.list.cmds.len();
        s.sprites.end(end);
    });
}

/// Not in ES (MiSTer's menu core, see [`pages`]): how many pages the
/// backend keeps drawn ahead at once while the camera is at rest (0:
/// none). A view at rest then opens a group ([`PageSpec::ahead`]) for a
/// page of its next move that is not [`page_ready`].
#[must_use]
pub fn pages_ahead() -> usize {
    usize::from(PAGES_AHEAD.get().slots)
}

/// Not in ES (MiSTer's menu core): whether the page `key` is drawn and
/// held (see [`pages_ahead`]). Asking keeps the pages held: those no view
/// asks for while no group is recorded are let go.
#[must_use]
pub fn page_ready(key: u64) -> bool {
    let mut a = PAGES_AHEAD.get();
    a.asked = true;
    PAGES_AHEAD.set(a);
    key != 0 && a.ready.contains(&key)
}

/// The backend: how many pages it holds at once, and those ready
/// ([`pages_ahead`], [`page_ready`]).
pub fn set_pages_ahead(slots: usize, ready: impl IntoIterator<Item = u64>) {
    let mut a = PAGES_AHEAD.get();
    a.slots = u8::try_from(slots.min(4)).unwrap_or(4);
    a.ready = [0; 4];
    for (r, key) in a.ready.iter_mut().zip(ready) {
        *r = key;
    }
    PAGES_AHEAD.set(a);
}

/// The backend: whether a view asked for a page ([`page_ready`]) since
/// the last call.
#[must_use]
pub fn take_pages_asked() -> bool {
    let mut a = PAGES_AHEAD.get();
    let asked = std::mem::replace(&mut a.asked, false);
    PAGES_AHEAD.set(a);
    asked
}

/// Not in ES (MiSTer's menu core): what is drawn until `false` goes to
/// the open camera group's page only, not to the frame (a view at rest
/// drawing ahead what its next move brings on the screen, see
/// [`PageSpec::ahead`]); false when no group is open (nothing then to
/// draw).
#[must_use]
pub fn set_page_only(on: bool) -> bool {
    with(|s| {
        s.pages.page_only = on && s.pages.recording();
        s.pages.page_only
    })
}

/// Not in ES (MiSTer's menu core, see [`pages`]): what the view draws
/// until [`end_page_group`] moves with the camera `spec` describes; it is
/// recorded in the frame as before and in the page's space too. A group
/// opened inside another is part of it; only the frame's first group is
/// kept. Nothing is recorded when [`pages_wanted`] is false.
pub fn begin_page_group(spec: PageSpec) {
    let wanted = PAGES_WANTED.get();
    with(|s| {
        // (not inside Batocera's screen margin: the page is the screen's)
        let ok = wanted && !s.offscreen && s.backend.is_some() && s.viewport.is_none();
        let start = s.list.cmds.len();
        let m = s.matrix;
        s.pages
            .begin(spec, &m, start, (screen_width(), screen_height()), ok);
        sync_paging(s);
    });
}

/// Ends the group [`begin_page_group`] opened.
pub fn end_page_group() {
    with(|s| {
        let end = s.list.cmds.len();
        s.pages.end(end);
        sync_paging(s);
    });
}

/// The bottom image of a frame, which a hardware layer under the frame
/// shows ([`Backend::background_head`]; MiSTer's menu core): an
/// axis-aligned, opaque texture, of one color (its tint and alpha), or
/// one color with color layers over it ([`ColorStack`]).
#[derive(Clone, Copy)]
pub struct BackgroundQuad<'a> {
    pub texture: &'a TextureRef,
    /// The texels' rows are stored bottom row first (an image's: ES flips
    /// them at load), the picture shown is their top row first.
    pub flipped: bool,
    /// Left, top, right, bottom, in screen pixels.
    pub rect: [f32; 4],
    /// `u0, v0, u1, v1` of the picture shown (top row first).
    pub tex: [f32; 4],
    /// What it is clipped to (its scissor, inside a frame around the
    /// screen, [`FrameBorder`]).
    pub clip: Rect,
    /// The vertex colors' alpha.
    pub alpha: u8,
    /// The vertex colors' `0xRRGGBB` (`0xFFFFFF`: not tinted), which
    /// modulates the texels as the renderer does (ES's `GL_MODULATE`).
    pub tint: u32,
    /// A tiled texture drawn one texel per pixel: the picture is the
    /// tile repeated ([`Tile`]), shown 1:1 over `rect` (`tex` the whole
    /// picture).
    pub tile: Option<Tile>,
    /// A bottom image of one color with color layers over it (knulli's
    /// `hide`, `colorTop`, `colorBottom`, `colorMask`): the picture is
    /// what the frame draws there ([`ColorStack`]), shown over `rect`
    /// (`tex` the whole picture); `texture` and `tint` are its first
    /// command's, not the picture's.
    pub stack: Option<ColorStack>,
}

/// The most color layers of a [`ColorStack`].
const STACK_LAYERS: usize = 4;

/// The picture of a bottom image of one color (an opaque texture of one
/// texel value, tinted) and of the color layers drawn right over it, each
/// an axis-aligned quad inside it, of one color or a gradient along one
/// axis, untextured or of one texel value, blended source-over: `width`
/// x `height` pixels, each the pixel the renderer draws there with the
/// bottom image's top-left corner at (0, 0) (`row`, in the software
/// renderer's `background` module). Compared whole: the same numbers,
/// the same picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorStack {
    width: u32,
    height: u32,
    /// The bottom image's pixels, `0xFFRRGGBB`.
    base: u32,
    layers: [ColorLayer; STACK_LAYERS],
    n: usize,
}

/// A color layer of a [`ColorStack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct ColorLayer {
    /// Its vertices' left, top, right, bottom (the first vertex's `x` and
    /// `y`, the third's `x`, the second's `y`), from the bottom image's
    /// top-left corner: the bits of the `f32`s.
    rect: [u32; 4],
    /// The vertices' colors (`0xRRGGBBAA`), in their order: top-left,
    /// bottom-left, top-right, bottom-right.
    colors: [u32; 4],
    /// The texel every pixel samples (`0xAARRGGBB`), untextured: none.
    texel: Option<u32>,
}

impl ColorStack {
    /// The picture's width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The picture's height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Tests: `base` (`0xFFRRGGBB`) under one untextured vertical gradient
    /// over the whole picture, from `top` to `bottom` (`0xRRGGBBAA`).
    #[cfg(test)]
    #[allow(clippy::cast_precision_loss)] // (small pictures)
    pub(crate) fn vertical(width: u32, height: u32, base: u32, top: u32, bottom: u32) -> Self {
        let mut layers = [ColorLayer::default(); STACK_LAYERS];
        layers[0] = ColorLayer {
            rect: [0.0, 0.0, width as f32, height as f32].map(f32::to_bits),
            colors: [top, bottom, top, bottom],
            texel: None,
        };
        Self {
            width,
            height,
            base,
            layers,
            n: 1,
        }
    }
}

/// The picture of a tiled [`BackgroundQuad`]: `width` x `height` pixels,
/// its pixel (`x`, `y`) the texel at column `(col + x) % tile width` and
/// row `(row ± y) % tile height` of the texture's stored rows (`+` when
/// `down`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub width: u32,
    pub height: u32,
    pub col: u32,
    pub row: u32,
    pub down: bool,
}

/// The scissor rectangle commands are clipped to now (screen pixels).
pub fn scissor() -> Rect {
    with(|s| s.scissor)
}

/// Whether the frame being recorded, or the last one, has screen effects
/// (batocera themes' `screenshader`s).
pub fn has_screen_effects() -> bool {
    with(|s| s.had_screen_effects || !s.screen_effects.is_empty())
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
        if verts.len() < 2 || (s.backend.is_none() && !s.offscreen) {
            return;
        }
        // MiSTer's menu core: a camera group or a screen margin's layout
        // records the command too
        if s.record_slow {
            record_slow(s, kind, verts, src, dst);
            return;
        }
        record_frame(s, kind, verts, src, dst);
    });
}

/// [`record`]'s command added to the frame's list (transformed, clipped,
/// dropped when nothing of it shows): whether it was added.
#[inline]
fn record_frame(s: &mut State, kind: Primitive, verts: &[Vertex], src: Blend, dst: Blend) -> bool {
    if s.scissor.is_empty() {
        return false;
    }
    let m = s.matrix;
    // the vertices go straight to the frame's arena, in screen space,
    // and their bounds are taken on the way: with plain comparisons
    // (the bounds only matter when every coordinate is finite, where
    // they are `f32::min` / `max`'s), and one sum telling whether
    // every coordinate is finite (`x * 0.0` is 0 for a finite x, NaN
    // for an infinite or NaN one), instead of `f32::min` / `max`'s NaN
    // handling and an `is_finite` per coordinate
    let arena = &mut s.list.verts;
    let start = arena.len();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut zero = 0.0f32;
    arena.extend(verts.iter().map(|v| {
        let pos = m.apply2(v.pos);
        zero += pos.x * 0.0 + pos.y * 0.0;
        x0 = if pos.x < x0 { pos.x } else { x0 };
        y0 = if pos.y < y0 { pos.y } else { y0 };
        x1 = if pos.x > x1 { pos.x } else { x1 };
        y1 = if pos.y > y1 { pos.y } else { y1 };
        Vertex { pos, ..*v }
    }));
    let finite = zero == 0.0;
    // Bug fixed: a vertex at an infinite or NaN position (a theme's
    // `maxLogoCount` of 0 divides the carousel's spacing by zero) or
    // far off screen overflowed the integer bounds, which then reached
    // the presented area (an out-of-range panic with the SDL backend).
    // GL clips such primitives away: they are dropped, and the bounds
    // are clamped to the scissor box before the integer conversion.
    let (sx0, sy0) = (s.scissor.x as f32, s.scissor.y as f32);
    let (sx1, sy1) = (sx0 + s.scissor.w as f32, sy0 + s.scissor.h as f32);
    let (floor, ceil) = (super::math::floor, super::math::ceil);
    let bx = (floor(x0) - 1.0).clamp(sx0, sx1) as i32;
    let by = (floor(y0) - 1.0).clamp(sy0, sy1) as i32;
    let bx1 = (ceil(x1) + 1.0).clamp(sx0, sx1) as i32;
    let by1 = (ceil(y1) + 1.0).clamp(sy0, sy1) as i32;
    let bounds = Rect::new(bx, by, bx1 - bx, by1 - by).intersect(&s.scissor);
    if !finite || bounds.is_empty() {
        arena.truncate(start);
        return false;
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
    true
}

/// [`record`] with a camera group (see [`pages`]) or a frame's layout
/// (inside a screen margin, [`margin::Layout`]): out of the way of the
/// frames without either ([`State::record_slow`]).
#[cold]
#[inline(never)]
fn record_slow(s: &mut State, kind: Primitive, verts: &[Vertex], src: Blend, dst: Blend) {
    // MiSTer's menu core: the camera group's command in page space too
    if s.paging {
        record_paged(s, kind, verts, src, dst);
        return;
    }
    // MiSTer's menu core inside a screen margin: on the layout screen too
    if record_frame(s, kind, verts, src, dst) && s.list.layout.is_some() {
        record_layout(s, kind, verts, src, dst);
    }
}

/// [`record`]'s command, just added to the frame, added to the frame's
/// layout ([`margin::Layout`]): under the screen margin, as the frame
/// without a margin records it (the matrix set, the clip rectangle pushed,
/// the same bounds); in the screen's pixels (no margin while it was
/// drawn: the border, the crosshairs, [`in_screen_pixels`]), its vertices
/// and scissor taken back to the layout screen. Always added, with empty
/// bounds when nothing of it is there. Out of the way of the frames
/// without a layout.
#[cold]
#[inline(never)]
fn record_layout(s: &mut State, kind: Primitive, verts: &[Vertex], src: Blend, dst: Blend) {
    let screen = Rect::new(0, 0, screen_width(), screen_height());
    let State {
        list,
        viewport,
        user_matrix,
        matrix,
        clip_stack,
        scissor,
        texture,
        smooth,
        ..
    } = s;
    let Some(layout) = list.layout.as_deref_mut() else {
        return;
    };
    let cmd = Recording {
        kind,
        verts,
        texture: texture.as_ref(),
        src,
        dst,
        smooth: *smooth,
    };
    if viewport.is_some() {
        // (the scissor without a margin: `scissor_of(top, None)`)
        let clip = clip_stack.last().copied().unwrap_or(screen);
        push_layout(&mut layout.list, user_matrix, clip, &cmd, None);
    } else {
        let v = layout.viewport;
        let clip = v.unmap_rect(*scissor).intersect(&screen);
        push_layout(&mut layout.list, matrix, clip, &cmd, Some(v));
    }
}

/// Appends `cmd` to a frame's layout `list`: its vertices transformed by
/// `m` (then by the inverse of `unmap`'s mapping, if any), its bounds as
/// [`record`] takes them, clipped to `scissor` (empty when that leaves
/// nothing: the command keeps its place).
fn push_layout(
    list: &mut DisplayList,
    m: &Transform,
    scissor: Rect,
    cmd: &Recording<'_>,
    unmap: Option<margin::Viewport>,
) {
    let start = list.verts.len();
    list.verts.extend(cmd.verts.iter().map(|v| {
        let p = m.apply2(v.pos);
        let pos = unmap.map_or(p, |u| u.unmap_point(p.x, p.y));
        Vertex { pos, ..*v }
    }));
    let bounds = clipped_bounds(&list.verts[start..], scissor).unwrap_or_default();
    let index = |n: usize| u32::try_from(n).expect("a vertex arena under 4 G vertices");
    let span = VertexSpan {
        start: index(start),
        end: index(list.verts.len()),
    };
    let texture = cmd.texture.cloned();
    let tex_version = texture.as_ref().map_or(0, |t| t.version());
    list.cmds.push(DrawCmd {
        kind: cmd.kind,
        verts: span,
        texture,
        tex_version,
        src: cmd.src,
        dst: cmd.dst,
        clip: scissor,
        bounds,
        smooth: cmd.smooth,
    });
}

/// The bounds [`record`] gives vertices `verts` (on the screen) clipped to
/// `scissor`, with the same arithmetic: `None` when a coordinate is not
/// finite or nothing is left.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // (`record`'s own casts)
fn clipped_bounds(verts: &[Vertex], scissor: Rect) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut zero = 0.0f32;
    for v in verts {
        let pos = v.pos;
        zero += pos.x * 0.0 + pos.y * 0.0;
        x0 = if pos.x < x0 { pos.x } else { x0 };
        y0 = if pos.y < y0 { pos.y } else { y0 };
        x1 = if pos.x > x1 { pos.x } else { x1 };
        y1 = if pos.y > y1 { pos.y } else { y1 };
    }
    let (sx0, sy0) = (scissor.x as f32, scissor.y as f32);
    let (sx1, sy1) = (sx0 + scissor.w as f32, sy0 + scissor.h as f32);
    let (floor, ceil) = (super::math::floor, super::math::ceil);
    let bx = (floor(x0) - 1.0).clamp(sx0, sx1) as i32;
    let by = (floor(y0) - 1.0).clamp(sy0, sy1) as i32;
    let bx1 = (ceil(x1) + 1.0).clamp(sx0, sx1) as i32;
    let by1 = (ceil(y1) + 1.0).clamp(sy0, sy1) as i32;
    let bounds = Rect::new(bx, by, bx1 - bx, by1 - by).intersect(&scissor);
    (zero == 0.0 && !bounds.is_empty()).then_some(bounds)
}

/// [`record`] in a camera group (see [`pages`]): the frame's command, then
/// the page's (also when the frame's scissor leaves nothing of it). Out
/// of the way of the frames without a group.
#[cold]
#[inline(never)]
fn record_paged(s: &mut State, kind: Primitive, verts: &[Vertex], src: Blend, dst: Blend) {
    let cmd = Recording {
        kind,
        verts,
        texture: s.texture.as_ref(),
        src,
        dst,
        smooth: s.smooth,
    };
    let list = &mut s.list;
    let before = list.cmds.len();
    if !s.scissor.is_empty() && !s.pages.page_only {
        push_transformed(list, &s.matrix, s.scissor, &cmd);
    }
    let frame = (list.cmds.len() > before).then_some(before);
    s.pages.record(&cmd, frame);
    // (no camera group inside a screen margin; the layout keeps one
    // command for each of the frame's whatever comes)
    if frame.is_some() && s.list.layout.is_some() {
        record_layout(s, kind, verts, src, dst);
    }
}

/// A command being recorded ([`record`]): what the frame's list and the
/// camera group's page space ([`pages`]) both take.
struct Recording<'a> {
    kind: Primitive,
    /// In the matrix's space.
    verts: &'a [Vertex],
    texture: Option<&'a TextureRef>,
    src: Blend,
    dst: Blend,
    smooth: bool,
}

/// Appends `cmd` to `list`, its vertices transformed by `m` and its
/// bounds clipped to `scissor` (nothing when that leaves nothing).
///
/// A camera group's commands only (see [`pages`]): the frames without a
/// group keep [`record`]'s own loop, inlined there (a loop shared with
/// the group's recording was left out of line: 18 % more instructions
/// for a frame recorded without a group).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // (`record`'s own casts, its copy)
fn push_transformed(list: &mut DisplayList, m: &Transform, scissor: Rect, cmd: &Recording<'_>) {
    // (a copy: the matrix stays in registers while the arena grows)
    let m = *m;
    // the vertices go straight to the frame's arena, in screen space,
    // and their bounds are taken on the way: with plain comparisons
    // (the bounds only matter when every coordinate is finite, where
    // they are `f32::min` / `max`'s), and one sum telling whether
    // every coordinate is finite (`x * 0.0` is 0 for a finite x, NaN
    // for an infinite or NaN one), instead of `f32::min` / `max`'s NaN
    // handling and an `is_finite` per coordinate
    let arena = &mut list.verts;
    let start = arena.len();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut zero = 0.0f32;
    arena.extend(cmd.verts.iter().map(|v| {
        let pos = m.apply2(v.pos);
        zero += pos.x * 0.0 + pos.y * 0.0;
        x0 = if pos.x < x0 { pos.x } else { x0 };
        y0 = if pos.y < y0 { pos.y } else { y0 };
        x1 = if pos.x > x1 { pos.x } else { x1 };
        y1 = if pos.y > y1 { pos.y } else { y1 };
        Vertex { pos, ..*v }
    }));
    let finite = zero == 0.0;
    // Bug fixed: a vertex at an infinite or NaN position (a theme's
    // `maxLogoCount` of 0 divides the carousel's spacing by zero) or
    // far off screen overflowed the integer bounds, which then reached
    // the presented area (an out-of-range panic with the SDL backend).
    // GL clips such primitives away: they are dropped, and the bounds
    // are clamped to the scissor box before the integer conversion.
    let (sx0, sy0) = (scissor.x as f32, scissor.y as f32);
    let (sx1, sy1) = (sx0 + scissor.w as f32, sy0 + scissor.h as f32);
    let (floor, ceil) = (super::math::floor, super::math::ceil);
    let bx = (floor(x0) - 1.0).clamp(sx0, sx1) as i32;
    let by = (floor(y0) - 1.0).clamp(sy0, sy1) as i32;
    let bx1 = (ceil(x1) + 1.0).clamp(sx0, sx1) as i32;
    let by1 = (ceil(y1) + 1.0).clamp(sy0, sy1) as i32;
    let bounds = Rect::new(bx, by, bx1 - bx, by1 - by).intersect(&scissor);
    if !finite || bounds.is_empty() {
        arena.truncate(start);
        return;
    }
    let span = VertexSpan {
        start: start as u32,
        end: arena.len() as u32,
    };
    let texture = cmd.texture.cloned();
    let tex_version = texture.as_ref().map_or(0, |t| t.version());
    list.cmds.push(DrawCmd {
        kind: cmd.kind,
        verts: span,
        texture,
        tex_version,
        src: cmd.src,
        dst: cmd.dst,
        clip: scissor,
        bounds,
        smooth: cmd.smooth,
    });
}

/// `Renderer::swapBuffers`: hands the frame to the backend. Returns what
/// the backend did with it ([`Swap`]), so the main loop can wait when the
/// swap did not; [`Swap::Unchanged`] without a backend.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the recorded frame's per-frame flags, in order"
)]
pub fn swap_buffers() -> Swap {
    #[cfg(feature = "perf-stats")]
    let timer = crate::core::perf_stats::phase_start();
    // Take the backend (and the lists, without their allocations moving)
    // out while it renders so it may call back into this module (e.g. to
    // read the geometry) without a re-entrant borrow.
    let (mut list, prev, force, backend, screen_effects) = with(|s| {
        drop_stale_layout(s);
        let screen_effects = take_screen_effects(s);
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
        MOTION_HELD.set(false);
        with(|s| {
            s.list = list;
            s.prev = prev;
            s.pages.next_frame();
            s.sprites.next_frame();
            sync_paging(s);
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
    // commands a full-screen opaque one hides (knulli's game details
    // drawn under its background): nothing they draw shows
    let recorded = list.cmds.len();
    list.drop_head(backend.hidden_head(&list));
    let hidden = recorded - list.cmds.len();
    let allowed = BACKGROUND_ALLOWED.replace(false);
    // MiSTer's menu core: the camera group shown by the FPGA as a page
    // (see `pages`)
    // (the lists move out only when there is a group)
    let group = with(|s| {
        s.pages.mark.map(|m| {
            (
                m,
                std::mem::take(&mut s.pages.lists),
                std::mem::take(&mut s.pages.pairs),
                s.pages.cur,
                s.pages.prev,
            )
        })
    });
    let page = group
        .as_ref()
        .filter(|(m, ..)| m.end > hidden && m.end - hidden <= list.cmds.len())
        .map(|(m, lists, pairs, cur, prev_page)| PageFrame {
            spec: m.spec,
            start: m.start.saturating_sub(hidden),
            end: m.end - hidden,
            list: &lists[*cur],
            prev: (*prev_page == Some((m.spec.key, m.spec.layout))).then(|| &lists[*cur ^ 1]),
            pairs,
            hidden,
            limit: m.limit,
        });
    let paged = backend.page_head(&list, page.as_ref(), allowed);
    list.drop_head(paged);
    // MiSTer's menu core: a moving bottom image shown by the FPGA
    let bottom = backend.background_head(&mut list, allowed && paged == 0);
    list.drop_head(bottom);
    // MiSTer's menu core: the candidates the FPGA's sprite layer shows
    // leave the frame (see `sprites`; moved out only when there are some)
    let cands = with(|s| s.sprites.take());
    let sprite_frame = cands.as_ref().map(|c| c.frame(hidden + paged + bottom));
    backend.sprite_frame(&mut list, sprite_frame.as_ref(), allowed);
    backend.render_list(&list, &prev, force);
    // (a backend that did not read it)
    MOTION_HELD.set(false);
    let swap = backend.last_swap();
    // MiSTer: the FPGA compositor's table follows the frame just presented
    crate::app::mister::compositor::frame_end();
    // MiSTer's menu core: a step of a page drawn ahead, then the sprites'
    // sources of a screen at rest, in the time a frame that presented
    // nothing leaves (a frame where only a page moved changes the screen)
    let presented = swap != Swap::Unchanged || paged > 0;
    backend.page_ahead(presented);
    backend.sprite_ahead(&list, sprite_frame.as_ref(), presented);
    #[cfg(feature = "perf-stats")]
    crate::core::perf_stats::phase_end(timer, crate::core::perf_stats::Phase::Swap);
    #[cfg(feature = "perf-stats")]
    crate::core::perf_stats::census(&list, presented);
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
        if let Some((_, lists, pairs, ..)) = group {
            s.pages.lists = lists;
            s.pages.pairs = pairs;
        }
        s.pages.next_frame();
        if let Some(c) = cands {
            s.sprites.put_back(c);
        }
        s.sprites.next_frame();
        sync_paging(s);
        reset_drawing_state(s);
    });
    swap
}

/// The frame's layout is of the margin it ends in (the window's, set
/// again after the border and the crosshairs): a margin that went away or
/// changed during the frame leaves it without one.
fn drop_stale_layout(s: &mut State) {
    if s.list
        .layout
        .as_ref()
        .is_some_and(|l| Some(l.viewport) != s.viewport)
    {
        s.list.spare_layout = s.list.layout.take();
    }
}

/// The frame's screen effects for the backend, `None` when they are still
/// none (one test per frame for themes without screen effects).
fn take_screen_effects(s: &mut State) -> Option<Vec<effects::ScreenEffectRegion>> {
    if s.screen_effects.is_empty() && !s.had_screen_effects {
        None
    } else {
        s.had_screen_effects = !s.screen_effects.is_empty();
        Some(std::mem::take(&mut s.screen_effects))
    }
}

/// The next frame starts unclipped, with the identity matrix (inside the
/// screen margin's, if any) and no texture bound.
fn reset_drawing_state(s: &mut State) {
    s.clip_stack.clear();
    s.scissor = scissor_of(None, s.viewport);
    match s.viewport {
        None => s.matrix = Transform::IDENTITY,
        Some(v) => {
            s.user_matrix = Transform::IDENTITY;
            s.matrix = v.map_matrix(&Transform::IDENTITY);
        }
    }
    s.texture = None;
    start_layout(s);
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
        // (inside a screen margin: the pixels showing `rect`)
        let rect = s.viewport.map_or(rect, |v| v.map_rect(rect));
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
    record_offscreen_append(list, f);
}

/// [`record_offscreen_into`] after the commands `list` holds.
fn record_offscreen_append(list: &mut DisplayList, f: impl FnOnce()) {
    let into = std::mem::take(list);
    let saved = with(|s| {
        let saved = (
            std::mem::replace(&mut s.list, into),
            s.matrix,
            s.texture.take(),
            std::mem::take(&mut s.clip_stack),
            s.scissor,
            s.offscreen,
            // (offscreen pictures are not shown inside the screen margin)
            s.viewport.take(),
            s.user_matrix,
        );
        s.matrix = Transform::IDENTITY;
        s.scissor = Rect::new(i32::MIN / 4, i32::MIN / 4, i32::MAX / 2, i32::MAX / 2);
        s.offscreen = true;
        sync_paging(s);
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
        sync_paging(s);
        s.viewport = saved.6;
        s.user_matrix = saved.7;
        cmds
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 65536 x 65536 texels wrap to 0 in 32-bit arithmetic: a texture
    /// claiming that size with no texels would make the GPU backends read
    /// past them.
    #[test]
    #[cfg(target_pointer_width = "32")]
    #[should_panic(expected = "texture size overflows")]
    fn texture_sizes_that_overflow_panic() {
        let _ = Texture::new(TextureType::Alpha, false, false, 65536, 65536, None);
    }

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

    /// Keeps the bounds of each command of the last frame.
    struct Bounds(Rc<RefCell<Vec<Rect>>>);

    impl Backend for Bounds {
        fn render(&mut self, cmds: &[DrawCmd], _force: bool) {
            *self.0.borrow_mut() = cmds.iter().map(|c| c.bounds).collect();
        }
    }

    #[test]
    fn degenerate_vertices_are_dropped_or_bounded_by_the_screen() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        init(
            Geometry {
                window_width: 64,
                window_height: 48,
                screen_width: 64,
                screen_height: 48,
                screen_offset_x: 0,
                screen_offset_y: 0,
                screen_rotate: 0,
            },
            Box::new(Bounds(seen.clone())),
        );
        // a carousel with `maxLogoCount` 0 places its logos at infinity:
        // dropped, as GL clips them away
        draw_rect(f32::INFINITY, 0.0, 10.0, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        draw_rect(f32::NAN, f32::NAN, 10.0, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        // far off the integer range: no overflow, bounded by the screen
        draw_rect(-1.0e12, -5.0, 2.0e12, 10.0, 0xFFFF_FFFF, 0xFFFF_FFFF);
        swap_buffers();
        drop(deinit());
        assert_eq!(*seen.borrow(), [Rect::new(0, 0, 64, 6)]);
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
    fn alpha_sums_divide_by_their_reciprocal_exactly() {
        for a in 1..=1020u32 {
            // the largest sum a channel can reach, and every multiple of
            // `a` and the sum just below it (where a truncation shows)
            for q in 0..=255u32 {
                for n in [q * a, (q * a).saturating_sub(1), q * a + a - 1] {
                    assert_eq!(div_alpha(n, a), n / a, "{n} / {a}");
                }
            }
        }
    }

    #[test]
    fn even_blocks_average_as_the_premultiplied_texels() {
        let mut x = 0x2545_F491u32;
        let mut texel = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for i in 0..40_000u32 {
            // blocks of one alpha (opaque, transparent or any other), and
            // blocks whose alphas differ by one bit (the premultiplied path)
            let alpha = (i % 4 * 85) << 24;
            let block: Vec<u32> = (0..4)
                .map(|_| {
                    let t = texel();
                    let a = if i % 8 < 4 {
                        alpha
                    } else {
                        alpha | (t & 0x0100_0000)
                    };
                    (t & 0x00FF_FFFF) | a
                })
                .collect();
            let fast = downsample(&block, 2, 2, 1, 1)[0];
            let (mut a, mut acc) = (0, [0u32; 3]);
            for &c in &block {
                let ca = c >> 24;
                a += ca;
                for (k, s) in [16, 8, 0].into_iter().enumerate() {
                    acc[k] += ((c >> s) & 0xFF) * ca;
                }
            }
            let want = if a == 0 {
                0
            } else {
                ((a / 4) << 24) | ((acc[0] / a) << 16) | ((acc[1] / a) << 8) | (acc[2] / a)
            };
            assert_eq!(fast, want, "{block:08x?}");
        }
    }

    /// Building the first mip level of a 1920x1080 image whose top half
    /// is opaque and bottom half has alpha (a background, an overlay):
    /// what a half-size motion frame's copy costs the frame that first
    /// draws the image. `BENCH_N` levels (1 by default; 0 for the setup
    /// alone): instruction counts under qemu (insn guard key `mip/1080p
    /// level`).
    #[test]
    #[ignore = "benchmark"]
    fn bench_mip_level() {
        let (w, h) = (1920u32, 1080u32);
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let mut x = 0x9E37_79B9u32;
        let texels: Vec<u32> = (0..w * h)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                if i < w * h / 2 { x | 0xFF00_0000 } else { x }
            })
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..n {
            std::hint::black_box(downsample(&texels, w, h, w / 2, h / 2));
        }
        if n > 0 {
            println!(
                "level 1 of 1920x1080: {:.2} ms",
                start.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
            );
        }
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
    fn texels_are_released_only_when_the_owner_allows_it() {
        let tex = gradient(8, 4);
        // the software renderer never calls on_uploaded; a GPU backend
        // does, but the texels stay unless the owner allowed it
        tex.on_uploaded();
        assert!(!tex.is_released());
        assert_eq!(tex.ram_bytes(), 8 * 4 * 4);

        tex.set_release_after_upload(true);
        tex.on_uploaded();
        assert!(tex.is_released());
        assert_eq!(tex.ram_bytes(), 0);
        assert!(matches!(&*tex.pixels(), Pixels::Rgba(p) if p.is_empty()));
        // the VRAM accounting is the GPU's copy: unchanged
        assert_eq!(tex.mem_usage(), 8 * 4 * 4);
        // the software renderer's mip levels are not built from nothing
        assert!(tex.mip_for(4.0).is_none());
        // a second call changes nothing
        tex.on_uploaded();
        assert_eq!(tex.ram_bytes(), 0);
    }

    #[test]
    fn updates_of_a_released_texture_are_kept_for_the_gpu() {
        let atlas = Texture::new(TextureType::Alpha, false, false, 8, 4, None);
        atlas.set_release_after_upload(true);
        atlas.on_uploaded();
        let v = atlas.version();
        // two glyphs, the first clipped to 3 texels of its 4 wide rows
        atlas.update(5, 1, 4, 2, &[1, 2, 3, 0, 4, 5, 6, 0]);
        atlas.update(1, 0, 2, 1, &[7, 8]);
        assert_eq!(atlas.version(), v.wrapping_add(2));
        assert_eq!(atlas.ram_bytes(), 6 + 2);
        assert_eq!(atlas.mem_usage(), 8 * 4);
        let pending = atlas.take_pending();
        assert_eq!(atlas.ram_bytes(), 0);
        assert!(atlas.take_pending().is_empty());
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].0, Rect::new(5, 1, 3, 2));
        assert!(matches!(&pending[0].1, Pixels::Alpha(p) if p == &[1, 2, 3, 4, 5, 6]));
        assert_eq!(pending[1].0, Rect::new(1, 0, 2, 1));
        assert!(matches!(&pending[1].1, Pixels::Alpha(p) if p == &[7, 8]));
        // a texture held in RAM keeps its updates in its texels
        let kept = Texture::new(TextureType::Alpha, false, false, 8, 4, None);
        kept.update(1, 1, 1, 1, &[9]);
        assert!(kept.take_pending().is_empty());
        assert_eq!(kept.dirty_rect(), Rect::new(1, 1, 1, 1));
    }

    #[test]
    fn a_frame_replaces_the_pending_frame_it_covers() {
        // a video or animation frame updated while not drawn
        let tex = Texture::new(TextureType::Rgba, false, false, 2, 1, None);
        tex.set_release_after_upload(true);
        tex.on_uploaded();
        tex.update(1, 0, 1, 1, &[0, 0, 9, 255]);
        tex.update(0, 0, 2, 1, &[1, 2, 3, 255, 4, 5, 6, 255]);
        tex.update(0, 0, 2, 1, &[7, 8, 9, 255, 1, 1, 1, 255]);
        assert_eq!(tex.ram_bytes(), 2 * 4);
        let pending = tex.take_pending();
        assert_eq!(pending.len(), 1);
        assert!(matches!(&pending[0].1, Pixels::Rgba(p) if p == &[0xFF07_0809, 0xFF01_0101]));
    }

    /// A video's texture update, per frame (320x240): `BENCH_MODE` `rgba`
    /// (RGBA bytes) or `argb` (the texture's texels), held in RAM (the
    /// software renderer) or, with `BENCH_RELEASED=1`, released (GPU
    /// backends: the update kept for the upload, then its buffer
    /// recycled, unless `BENCH_NO_RECYCLE=1`); `BENCH_N` frames (0 for the setup alone). Prints the
    /// time and the page faults per frame (`cargo test --release
    /// bench_video_update -- --ignored --nocapture`, or under callgrind).
    #[test]
    #[ignore]
    fn bench_video_update() {
        let (w, h) = (320u32, 240u32);
        let n: u32 = std::env::var("BENCH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(100);
        let argb = std::env::var("BENCH_MODE").is_ok_and(|m| m == "argb");
        let released = std::env::var_os("BENCH_RELEASED").is_some();
        // `BENCH_NO_RECYCLE=1`: each uploaded update dropped (as before
        // `Texture::recycle`)
        let recycle = std::env::var_os("BENCH_NO_RECYCLE").is_none();
        let frame: Vec<u8> = (0..w * h * 4).map(|i| (i * 7) as u8 | 1).collect();
        let tex = Texture::new(TextureType::Rgba, true, false, w, h, None);
        if released {
            tex.set_release_after_upload(true);
            tex.on_uploaded();
        }
        let faults = crate::core::sys::minor_page_faults;
        let (f0, start) = (faults(), std::time::Instant::now());
        for _ in 0..n {
            if argb {
                tex.update_argb(0, 0, w, h, &frame);
            } else {
                tex.update(0, 0, w, h, &frame);
            }
            for (_, piece) in tex.take_pending() {
                // (what a GPU backend does once it uploaded the update)
                std::hint::black_box(&piece);
                if recycle {
                    tex.recycle(piece);
                }
            }
        }
        let n = f64::from(n.max(1));
        println!(
            "{} {}: {:.3} ms, {:.1} page faults per frame",
            if argb { "argb" } else { "rgba" },
            if released { "released" } else { "held" },
            start.elapsed().as_secs_f64() * 1000.0 / n,
            (faults() - f0) as f64 / n
        );
    }

    /// A texture created empty (a video's) becomes opaque once an update
    /// rewrites all its texels with opaque ones, and stops being opaque
    /// when one brings a translucent texel; a partial update never makes it
    /// opaque.
    #[test]
    fn whole_updates_decide_the_opacity() {
        let opaque = [1u8, 2, 3, 255].repeat(4);
        let mut translucent = opaque.clone();
        translucent[7] = 254;
        let tex = Texture::new(TextureType::Rgba, false, false, 2, 2, None);
        assert!(!tex.is_opaque());
        tex.update(0, 0, 1, 1, &opaque[..4]);
        assert!(!tex.is_opaque(), "a partial update");
        tex.update(0, 0, 2, 2, &opaque);
        assert!(tex.is_opaque());
        tex.update(0, 0, 2, 2, &translucent);
        assert!(!tex.is_opaque());
        tex.update(0, 0, 2, 2, &opaque);
        assert!(tex.is_opaque());
        tex.update(1, 1, 1, 1, &translucent[4..8]);
        assert!(!tex.is_opaque());
        // the same for a texture whose texels the GPU holds
        let tex = Texture::new(TextureType::Rgba, false, false, 2, 2, None);
        tex.set_release_after_upload(true);
        tex.on_uploaded();
        tex.update(0, 0, 2, 2, &opaque);
        assert!(tex.is_opaque());
    }

    #[test]
    fn texture_updates_ask_for_a_frame() {
        let tex = Texture::new(TextureType::Alpha, false, false, 2, 1, None);
        crate::core::frame_elision::clear_request();
        tex.update(0, 0, 1, 1, &[7]);
        assert!(crate::core::frame_elision::is_requested());
    }

    /// A whole picture swapped in is the whole update of the same texels:
    /// the texels, the version, the changed area, the frame asked for; the
    /// texture's previous texels come back. Another size, an alpha texture
    /// or a released one take nothing.
    #[test]
    fn a_whole_picture_swapped_in_is_its_update() {
        let _lock = crate::core::test_lock::lock();
        let argb = [0xFF01_0203u32, 0x8004_0506, 0xFF07_0809];
        let bytes: Vec<u8> = argb.iter().flat_map(|t| t.to_ne_bytes()).collect();
        let a = Texture::new(TextureType::Rgba, false, false, 3, 1, None);
        let b = Texture::new(TextureType::Rgba, false, false, 3, 1, None);
        a.update_argb(0, 0, 3, 1, &bytes);
        let before = match &*b.pixels() {
            Pixels::Rgba(p) => p.clone(),
            Pixels::Alpha(_) => unreachable!(),
        };
        let mut texels = argb.to_vec();
        crate::core::frame_elision::clear_request();
        assert!(b.swap_argb(&mut texels, false));
        assert!(crate::core::frame_elision::is_requested());
        assert_eq!(texels, before);
        let texels = |t: &Texture| match &*t.pixels() {
            Pixels::Rgba(p) => p.clone(),
            Pixels::Alpha(_) => unreachable!(),
        };
        assert_eq!(texels(&a), texels(&b));
        assert_eq!((a.version(), a.dirty_rect()), (b.version(), b.dirty_rect()));
        assert!(!b.is_opaque());
        // what cannot take them
        let mut two = vec![0u32; 2];
        assert!(!b.swap_argb(&mut two, true));
        let alpha = Texture::new(TextureType::Alpha, false, false, 3, 1, None);
        let mut three = argb.to_vec();
        assert!(!alpha.swap_argb(&mut three, true));
        let released = Texture::new(TextureType::Rgba, false, false, 3, 1, None);
        released.set_release_after_upload(true);
        released.on_uploaded();
        assert!(!released.swap_argb(&mut three, true));
        assert_eq!(three, argb);
    }

    #[test]
    fn argb_updates_are_rgba_updates_without_the_reordering() {
        let rgba = [1u8, 2, 3, 255, 4, 5, 6, 128, 7, 8, 9, 255];
        let argb: Vec<u8> = [0xFF01_0203u32, 0x8004_0506, 0xFF07_0809]
            .iter()
            .flat_map(|t| t.to_ne_bytes())
            .collect();
        // texels held in RAM (the software renderer), opacity included
        for opaque in [false, true] {
            let n = if opaque { 1 } else { 2 };
            let a = Texture::new(TextureType::Rgba, false, false, 3, 1, None);
            let b = Texture::new(TextureType::Rgba, false, false, 3, 1, None);
            a.update(0, 0, n, 1, &rgba[..n as usize * 4]);
            b.update_argb(0, 0, n, 1, &argb[..n as usize * 4]);
            let texels = |t: &Texture| match &*t.pixels() {
                Pixels::Rgba(p) => p.clone(),
                Pixels::Alpha(_) => unreachable!(),
            };
            assert_eq!(texels(&a), texels(&b));
            assert_eq!((a.version(), a.dirty_rect()), (b.version(), b.dirty_rect()));
            assert_eq!(a.is_opaque(), b.is_opaque());
        }
        // a released texture (GPU backends): the pending update, its
        // buffer reused once uploaded
        let tex = Texture::new(TextureType::Rgba, false, false, 3, 1, None);
        tex.set_release_after_upload(true);
        tex.on_uploaded();
        tex.update_argb(0, 0, 3, 1, &argb);
        let mut pending = tex.take_pending();
        assert_eq!(pending.len(), 1);
        let (r, piece) = pending.remove(0);
        assert_eq!(r, Rect::new(0, 0, 3, 1));
        let Pixels::Rgba(p) = &piece else {
            panic!("RGBA")
        };
        assert_eq!(p, &[0xFF01_0203, 0x8004_0506, 0xFF07_0809]);
        let buffer = p.as_ptr();
        tex.recycle(piece);
        tex.update(0, 0, 3, 1, &rgba);
        let pending = tex.take_pending();
        assert!(
            matches!(&pending[0].1, Pixels::Rgba(p) if p.as_ptr() == buffer
            && p == &[0xFF01_0203, 0x8004_0506, 0xFF07_0809])
        );
    }

    #[test]
    fn a_released_texture_gets_its_texels_back() {
        let data = [1u8, 2, 3, 255, 4, 5, 6, 255];
        let tex = Texture::new(TextureType::Rgba, true, false, 2, 1, Some(&data));
        assert!(!tex.restore(&data), "not released");
        tex.set_release_after_upload(true);
        tex.on_uploaded();
        tex.update(1, 0, 1, 1, &[7, 8, 9, 128]);
        assert!(!tex.restore(&data[..4]), "too short");
        assert!(tex.restore(&data));
        assert!(!tex.is_released());
        tex.set_release_after_upload(false);
        // the pending update is applied and uploaded from the texels
        assert!(matches!(&*tex.pixels(), Pixels::Rgba(p) if p == &[0xFF01_0203, 0x8007_0809]));
        assert!(tex.take_pending().is_empty());
        assert_eq!(tex.dirty_rect(), Rect::new(1, 0, 1, 1));
        assert_eq!(tex.ram_bytes(), 2 * 4);
        // kept from now on
        tex.on_uploaded();
        assert!(!tex.is_released());
    }

    #[test]
    fn cpu_readers_get_the_texels_back_from_the_restorer() {
        let data = [9u8, 8, 7, 255, 6, 5, 4, 255];
        let tex = Texture::new(TextureType::Rgba, false, false, 2, 1, Some(&data));
        let calls = Rc::new(Cell::new(0));
        let seen = calls.clone();
        tex.release_after_upload_with(Box::new(move || {
            seen.set(seen.get() + 1);
            Some(data.to_vec())
        }));
        tex.on_uploaded();
        assert!(tex.is_released());
        // the offscreen rasterizer (glows, menuShader) draws it from RAM
        let mut list = DisplayList::new();
        let quad = [
            Vertex::new(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), 0xFFFF_FFFF),
            Vertex::new(Vec2::new(0.0, 1.0), Vec2::new(0.0, 1.0), 0xFFFF_FFFF),
            Vertex::new(Vec2::new(2.0, 0.0), Vec2::new(1.0, 0.0), 0xFFFF_FFFF),
            Vertex::new(Vec2::new(2.0, 1.0), Vec2::new(1.0, 1.0), 0xFFFF_FFFF),
        ];
        let mut cmd: DrawCmd = DrawCmd {
            kind: Primitive::TriangleStrip,
            verts: quad.to_vec(),
            texture: Some(tex.clone()),
            tex_version: tex.version(),
            src: Blend::SrcAlpha,
            dst: Blend::OneMinusSrcAlpha,
            clip: Rect::new(0, 0, 2, 1),
            bounds: Rect::new(0, 0, 2, 1),
            smooth: false,
        };
        list.push(&cmd);
        assert_eq!(software::rasterize(&list, 2, 1), [0xFF09_0807, 0xFF06_0504]);
        assert!(!tex.is_released());
        assert_eq!(calls.get(), 1);
        // kept from then on
        tex.on_uploaded();
        software::rasterize_area(&list, Rect::new(0, 0, 2, 1));
        assert_eq!(calls.get(), 1);

        // a restorer that fails: transparent, logged
        let lost = Texture::new(TextureType::Rgba, false, false, 2, 1, Some(&data));
        lost.release_after_upload_with(Box::new(|| None));
        lost.on_uploaded();
        cmd.texture = Some(lost.clone());
        let mut list = DisplayList::new();
        list.push(&cmd);
        assert_eq!(
            software::rasterize_area(&list, Rect::new(0, 0, 2, 1)),
            [0xFF00_0000; 2]
        );
        assert!(!lost.is_released());
    }

    #[test]
    fn a_released_texture_uploaded_again_is_transparent_with_its_updates() {
        let tex = Texture::new(TextureType::Alpha, false, false, 3, 1, Some(&[5, 5, 5]));
        tex.set_release_after_upload(true);
        tex.on_uploaded();
        tex.update(2, 0, 1, 1, &[9]);
        assert!(matches!(&*tex.upload_source(), Pixels::Alpha(p) if p == &[0, 0, 9]));
        assert!(!tex.is_released());
        assert_eq!(tex.ram_bytes(), 3);
        // released again once uploaded
        tex.on_uploaded();
        assert!(tex.is_released());
        // with a restorer (a file's image): its texels, released again
        tex.release_after_upload_with(Box::new(|| Some(vec![5, 5, 5])));
        tex.update(0, 0, 1, 1, &[1]);
        assert!(matches!(&*tex.upload_source(), Pixels::Alpha(p) if p == &[1, 5, 5]));
        tex.on_uploaded();
        assert!(tex.is_released());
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
        // compared bit for bit: -0.0 != 0.0 and NaN == NaN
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
        assert!(b.same_cmd(&b.cmds()[12], &b, &b.cmds()[12]), "NaN");
        assert!(!b.same_cmd(&b.cmds()[0], &b, &b.cmds()[11]), "-0.0");
        // the vertices bit for bit, whatever their count (chunks of four
        // and the rest)
        for n in 0..11 {
            let verts = |k: usize| -> Vec<Vertex> {
                (0..n)
                    .map(|i| {
                        let mut v = Vertex::new(Vec2::new(i as f32, 1.0), Vec2::ZERO, 7);
                        if i == k {
                            v.col = 8;
                        }
                        v
                    })
                    .collect()
            };
            assert!(same_vertices(&verts(n), &verts(n)), "{n}");
            for k in 0..n {
                assert!(!same_vertices(&verts(n), &verts(k)), "{n} {k}");
            }
            assert!(!same_vertices(&verts(n), &verts(n)[..n.saturating_sub(1)]) || n == 0);
        }
    }

    #[test]
    fn whole_lists_compare_like_their_commands() {
        let tex = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let other = Texture::new(TextureType::Rgba, false, false, 1, 1, None);
        let cmds = variants(&tex, &other);
        let list = |cmds: &[DrawCmd]| DisplayList::from_cmds(cmds);
        // compared bit for bit, like its commands
        assert!(list(&cmds) == list(&cmds));
        let finite: Vec<DrawCmd> = cmds
            .iter()
            .filter(|c| c.verts.iter().all(|v| v.pos.x.is_finite()))
            .cloned()
            .collect();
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
