//! Port of `es-core/src/resources/TextureData.{h,cpp}`.
//!
//! ES shares one `TextureData` between the main thread and the texture
//! loader thread, guarded by a mutex. Here the object is split in two:
//!
//! * [`TextureDataShared`] (`Send + Sync`, held in an `Arc`): path, RAM
//!   pixels, sizes and load status, everything the loader thread touches;
//! * [`TextureData`] (main thread, held in an `Rc`): the renderer texture
//!   (ES's `mTextureID`, "VRAM"), the tile flag and the bind generation.
//!
//! "Uploading to VRAM" creates a [`renderer::Texture`] from the RAM pixels.
//! That texture already holds the pixels in system memory, so the RAM copy
//! is freed right after the upload instead of being kept like ES does; an
//! `uploaded` flag stands for ES's `mTextureID != 0` in the shared state so
//! the "already initialised" checks and the load status are unchanged.
//! With a GPU backend, the renderer texture of a file's image drops its
//! own copy once on the GPU (Batocera's `uploadAndBind`), unless its
//! texels are read back ([`TextureData::texture_with_texels`]).

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::app::mister::compositor;
use crate::core::image_io::{self, MaxSizeInfo};
use crate::core::math;
use crate::core::renderer::{self, ArgbTexels, TextureRef, TextureType};
use crate::core::resources::resource_manager;
use crate::core::utils::{nanosvg, nanosvgrast};

/// `DPI`: the resolution nanosvg parses SVG units at.
const DPI: f32 = 96.0;

/// The largest SVG raster, in pixels (64 MiB of RGBA): far above any
/// screen ES runs on, low enough to be allocated.
pub(crate) const MAX_SVG_PIXELS: usize = 4096 * 4096;

/// `TextureData::LoadStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStatus {
    /// not yet loaded or in progress
    Loading,
    /// pixel data is in RAM or VRAM
    Loaded,
    /// load() was attempted and permanently failed (e.g. file not found)
    Failed,
}

/// `mDataRGBA`: the pixels in RAM, owned or shared with the resident SVG
/// raster cache ([`svg_cache`]), or an SVG not rasterized yet.
#[derive(Debug)]
enum RamPixels {
    Owned(Vec<u8>),
    Shared(Arc<SvgRaster>),
    /// Deliberate difference (performance): an SVG loaded at its own size
    /// (no source size set yet) is parsed but not rasterized. ES rasterizes
    /// it at once (`TextureResource`'s constructor), only to read its size,
    /// and nearly every image then rasterizes it again at its display size
    /// (`rasterizeAt`), dropping that first raster unseen. It is rasterized
    /// here when first uploaded ([`TextureData::upload_and_bind`], on the
    /// main thread, synchronously: no frame shows it blank) or read back,
    /// with the same pixels; until then it counts as the raster ES holds
    /// (load status, memory accounting).
    PendingSvg(Box<nanosvg::Image>),
    /// Not in ES (performance): a decoded image's pixels as the renderer's
    /// texels, converted on the thread that decoded it (the loader
    /// thread), so that the upload (`uploadAndBind`, on the main thread)
    /// only hands them over. On the DE10-Nano, a 1920 x 1080 picture's
    /// conversion and copy took 40 to 75 ms of the main thread in the
    /// frame that first drew it.
    Texels(ArgbTexels),
}

/// Whether the file of an image was read. ES's message says SVG for every
/// image.
fn image_found(path: &str, data: &resource_manager::ResourceData) -> bool {
    if data.ptr.is_none() {
        log::debug!("SVG image not found: {path}");
    }
    data.ptr.is_some()
}

impl RamPixels {
    /// An image's RGBA pixels `data` of `width` x `height`, held as the
    /// renderer's texels.
    fn texels(data: &[u8], width: usize, height: usize) -> Self {
        // (sizes that do not fit a texture's: kept as bytes, the upload
        // then fails as it would have)
        match (u32::try_from(width), u32::try_from(height)) {
            (Ok(w), Ok(h)) if width.checked_mul(height).is_some() => {
                RamPixels::Texels(ArgbTexels::from_rgba(data, w, h))
            }
            _ => RamPixels::Owned(data.to_vec()),
        }
    }

    /// The pixels as RGBA bytes; `None` for an SVG not rasterized yet or
    /// texels made ahead.
    fn as_slice(&self) -> Option<&[u8]> {
        match self {
            RamPixels::Owned(pixels) => Some(pixels),
            RamPixels::Shared(raster) => Some(&raster.pixels),
            RamPixels::PendingSvg(_) | RamPixels::Texels(_) => None,
        }
    }
}

/// The members of ES's `TextureData` guarded by `mMutex`.
#[derive(Debug, Default)]
struct Inner {
    path: String,
    /// `mDataRGBA`.
    data_rgba: Option<RamPixels>,
    /// `mTextureID != 0`.
    uploaded: bool,
    width: usize,
    height: usize,
    source_width: f32,
    source_height: f32,
    scalable: bool,
    reloadable: bool,
    load_failed: bool,
    /// Bumped by `releaseRAM`, so an SVG rasterized while the main thread
    /// released the texture is dropped like ES (which held the mutex for the
    /// whole rasterization) would have dropped it.
    ram_generation: u64,
    /// Not in ES: the file the pixels were read from, as it was then
    /// (`ResourceData::stamp`): a file written again is another decode
    /// for MiSTer's menu core (`renderer::decode_name`).
    file_stamp: u64,
    /// `OptimizeVRAM`: the largest box (screen pixels) any requester draws
    /// the image in; `None`: unknown, the image is kept whole.
    draw_bound: Option<(f32, f32)>,
    /// `OptimizeVRAM`: the 2x box steps the pixels in RAM / VRAM were
    /// reduced by ([`reduce`]); `width` and `height` stay the image's.
    reduction: u32,
    /// Batocera's loading (a `batocera` theme, a Batocera installation):
    /// bitmaps larger than the screen or than `mMaxSize` are rescaled when
    /// they load ([`BatoceraLoad`]); `width` and `height` are then the
    /// rescaled size, the source size the image's.
    batocera: Option<BatoceraLoad>,
}

/// Batocera's load-time rescale of a texture's bitmap
/// (`TextureData::initImageFromMemory`, `ImageIO::loadFromMemoryRGBA32`):
/// the screen it is bounded by and its `mMaxSize` (`OptimizeVRAM`: the
/// largest size its requesters draw it at).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatoceraLoad {
    pub screen: (i32, i32),
    pub max_size: Option<MaxSizeInfo>,
}

impl Inner {
    /// Batocera's `isMaxSizeValid`: the pixels loaded are not reduced
    /// below the current `mMaxSize` (else they are loaded again).
    fn is_max_size_valid(&self) -> bool {
        let Some(max) = self.batocera.and_then(|b| b.max_size) else {
            return true;
        };
        let (w, h) = (self.width as i32, self.height as i32);
        let (pw, ph) = (self.source_width, self.source_height);
        if w == 0 || h == 0 || pw == 0.0 || ph == 0.0 || max.is_empty() {
            return true;
        }
        if math::round(pw) as i32 == w && math::round(ph) as i32 == h {
            return true;
        }
        if max.width as i32 <= w || max.height as i32 <= h {
            return true;
        }
        pw <= w as f32 || ph <= h as f32
    }
}

impl Inner {
    /// MiSTer's menu core: the pixels are a file's decode kept whole (not
    /// reduced, not rescaled, not an SVG's raster), which a texture made
    /// from them is named by (`Texture::source`).
    #[allow(clippy::cast_precision_loss)] // (image sizes)
    fn whole_file(&self) -> bool {
        self.reloadable
            && self.reduction == 0
            && !self.scalable
            && (self.width as f32 - self.source_width).abs() < 0.5
            && (self.height as f32 - self.source_height).abs() < 0.5
    }

    /// The size of the pixels held (the image's, reduced).
    fn stored_size(&self) -> (usize, usize) {
        (
            reduce::reduced_side(self.width, self.reduction),
            reduce::reduced_side(self.height, self.reduction),
        )
    }

    /// Rasterizes an SVG left parsed at its own size
    /// ([`RamPixels::PendingSvg`]): the raster ES made when it loaded. A
    /// built-in resource's raster joins the resident cache, as the eager
    /// load would have made it.
    fn rasterize_pending(&mut self) {
        let Some(RamPixels::PendingSvg(image)) = &self.data_rgba else {
            return;
        };
        // (its sizes were checked when it was parsed)
        let Some(raster) = rasterize_image(image, 0.0) else {
            self.data_rgba = None;
            return;
        };
        self.data_rgba = Some(if svg_cache::is_cacheable_path(&self.path) {
            let raster = Arc::new(raster);
            svg_cache::insert(&self.path, 0.0, &raster);
            RamPixels::Shared(raster)
        } else {
            RamPixels::Owned(raster.pixels)
        });
    }
}

/// The part of `TextureData` the loader thread works on.
#[derive(Debug, Default)]
pub struct TextureDataShared {
    inner: Mutex<Inner>,
}

impl TextureDataShared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `initSVGFromMemory`.
    pub fn init_svg_from_memory(&self, file_data: &[u8]) -> bool {
        // If already initialised then don't read again
        let (source_height, generation) = {
            let inner = self.lock();
            if inner.data_rgba.is_some() || inner.uploaded {
                return true;
            }
            (inner.source_height, inner.ram_generation)
        };

        // nsvgParse excepts a modifiable, null-terminated string (it parses a
        // copy)
        let svg_image = nanosvg::parse(file_data, "px", DPI);
        let Some(sizes) = SvgSizes::new(&svg_image, source_height) else {
            log::error!("Error parsing SVG image.");
            return false;
        };
        // At its own size, only its size is needed until it is drawn (see
        // `RamPixels::PendingSvg`).
        if source_height == 0.0 {
            let pending = RamPixels::PendingSvg(Box::new(svg_image));
            self.set_svg_raster(pending, sizes, generation);
            return true;
        }

        // Rasterize without holding the lock (ES holds it, which stalls the
        // main thread's loadStatus() calls for the whole rasterization).
        let svg = rasterize_parsed(&svg_image, sizes);
        self.set_svg_raster(RamPixels::Owned(svg.pixels), sizes, generation);
        true
    }

    /// The end of `initSVGFromMemory`: keeps `pixels` (rasterized at
    /// `sizes`) unless the texture was initialised or released meanwhile.
    fn set_svg_raster(&self, pixels: RamPixels, sizes: SvgSizes, generation: u64) {
        let mut inner = self.lock();
        if inner.data_rgba.is_some() || inner.uploaded || inner.ram_generation != generation {
            return;
        }

        // We want to rasterise this texture at a specific resolution. If the
        // source size variables are set then use them otherwise set them from
        // the parsed file
        inner.source_height = sizes.source_height;
        inner.source_width = sizes.source_width;
        inner.width = sizes.width;
        inner.height = sizes.height;
        inner.reduction = 0;
        inner.data_rgba = Some(pixels);
    }

    /// `load()`'s SVG branch, with the resident raster cache: a built-in
    /// resource SVG (`:/...`) already rasterized at this height is taken
    /// from [`svg_cache`] without reading or parsing the file again; any
    /// other SVG is read and rasterized as ES does (`initSVGFromMemory`).
    fn load_svg(&self, path: &str) -> bool {
        if !svg_cache::is_cacheable_path(path) {
            let data = resource_manager::get_file_data(path);
            return image_found(path, &data) && self.init_svg_from_memory(data.as_slice());
        }

        // If already initialised then don't read again
        let (source_height, generation) = {
            let inner = self.lock();
            if inner.data_rgba.is_some() || inner.uploaded {
                return true;
            }
            (inner.source_height, inner.ram_generation)
        };

        let raster = match svg_cache::get(path, source_height) {
            Some(raster) => raster,
            None => {
                let data = resource_manager::get_file_data(path);
                if !image_found(path, &data) {
                    return false;
                }
                let svg_image = nanosvg::parse(data.as_slice(), "px", DPI);
                let Some(sizes) = SvgSizes::new(&svg_image, source_height) else {
                    log::error!("Error parsing SVG image.");
                    return false;
                };
                // At its own size and too large for the cache: rasterized
                // when drawn (see `RamPixels::PendingSvg`).
                if source_height == 0.0
                    && sizes.width * sizes.height * 4 > svg_cache::MAX_ENTRY_BYTES
                {
                    let pending = RamPixels::PendingSvg(Box::new(svg_image));
                    self.set_svg_raster(pending, sizes, generation);
                    return true;
                }
                let raster = Arc::new(rasterize_parsed(&svg_image, sizes));
                svg_cache::insert(path, source_height, &raster);
                raster
            }
        };
        let sizes = SvgSizes::of(&raster);
        self.set_svg_raster(RamPixels::Shared(raster), sizes, generation);
        true
    }

    /// `initImageFromMemory`.
    pub fn init_image_from_memory(&self, file_data: &[u8]) -> bool {
        // If already initialised then don't read again
        {
            let inner = self.lock();
            if inner.data_rgba.is_some() || inner.uploaded {
                return true;
            }
        }

        let (image_rgba, width, height) = image_io::load_from_memory_rgba32(file_data);
        if image_rgba.is_empty() {
            let path = self.lock().path.clone();
            let ptr = if file_data.is_empty() {
                0
            } else {
                file_data.as_ptr() as usize
            };
            log::error!(
                "Could not initialize texture from memory, invalid data!  (file path: {path}, data ptr: {ptr}, reported size: {})",
                file_data.len()
            );
            return false;
        }

        {
            let mut inner = self.lock();
            inner.source_width = width as f32;
            inner.source_height = height as f32;
            inner.scalable = false;
        }

        self.init_from_image(image_rgba, width, height)
    }

    /// `initFromRGBA` for a decoded image: kept reduced by the steps its
    /// draw bound allows (`OptimizeVRAM`, see [`reduce`]); `width` and
    /// `height` stay the image's, so sizes and layout don't change.
    ///
    /// With Batocera's loading, Batocera's rescale instead
    /// ([`BatoceraLoad`]).
    fn init_from_image(&self, image_rgba: Vec<u8>, width: usize, height: usize) -> bool {
        let batocera = self.lock().batocera;
        if let Some(load) = batocera {
            let Some((w, h)) =
                image_io::batocera_load_size(width, height, load.max_size, load.screen)
            else {
                return self.init_from_rgba_vec(image_rgba, width, height);
            };
            log::debug!("ImageIO : rescaling image from {width}x{height} to {w}x{h}");
            // rescaled without holding the lock
            let rescaled = image_io::rescale_box(&image_rgba, width, height, w, h);
            drop(image_rgba);
            return self.init_from_rgba_vec(rescaled, w, h);
        }
        let mut steps = reduce::steps(width, height, self.lock().draw_bound);
        loop {
            if steps == 0 {
                return self.init_from_rgba_vec(image_rgba, width, height);
            }
            // reduced and converted without holding the lock
            let reduced = reduce::reduce_rgba(&image_rgba, width, height, steps);
            let reduced = RamPixels::texels(
                &reduced,
                reduce::reduced_side(width, steps),
                reduce::reduced_side(height, steps),
            );
            let mut inner = self.lock();
            if inner.data_rgba.is_some() || inner.uploaded {
                return true;
            }
            // a larger bound was requested meanwhile: reduce less
            let now = reduce::steps(width, height, inner.draw_bound);
            if now < steps {
                steps = now;
                continue;
            }
            inner.data_rgba = Some(reduced);
            inner.width = width;
            inner.height = height;
            inner.reduction = steps;
            return true;
        }
    }

    /// `initFromRGBA`, taking ownership of the pixels (ES copies them),
    /// held as the renderer's texels (see [`RamPixels::Texels`]).
    pub fn init_from_rgba_vec(&self, data_rgba: Vec<u8>, width: usize, height: usize) -> bool {
        // If already initialised then don't read again
        {
            let inner = self.lock();
            if inner.data_rgba.is_some() || inner.uploaded {
                return true;
            }
        }
        // (converted without holding the lock)
        let texels = RamPixels::texels(&data_rgba, width, height);
        drop(data_rgba);
        let mut inner = self.lock();
        if inner.data_rgba.is_some() || inner.uploaded {
            return true;
        }

        inner.data_rgba = Some(texels);
        inner.width = width;
        inner.height = height;
        inner.reduction = 0;
        true
    }

    /// `load`: reads the file into RAM if necessary (any thread).
    pub fn load(&self) -> bool {
        let mut retval = false;

        // Need to load. See if there is a file
        let path = self.lock().path.clone();
        if !path.is_empty() {
            // is it an SVG?
            // ES bug fixed: ES compares `substr(size - 4)`, which throws
            // (crash) on paths shorter than 4 bytes; those are simply not
            // SVGs here.
            if path.ends_with(".svg") {
                self.lock().scalable = true;
                retval = self.load_svg(&path);
            } else {
                let data = resource_manager::get_file_data(&path);
                {
                    // (the file the pixels about to be held are read from)
                    let mut inner = self.lock();
                    if inner.data_rgba.is_none() && !inner.uploaded {
                        inner.file_stamp = data.stamp;
                    }
                }
                retval = image_found(&path, &data) && self.init_image_from_memory(data.as_slice());
            }
        }
        if !retval {
            self.lock().load_failed = true;
        }
        retval
    }

    /// `loadStatus`: the current load state under a single lock.
    pub fn load_status(&self) -> LoadStatus {
        let inner = self.lock();
        if inner.data_rgba.is_some() || inner.uploaded {
            return LoadStatus::Loaded;
        }
        if inner.load_failed {
            return LoadStatus::Failed;
        }
        LoadStatus::Loading
    }

    /// Whether a size getter must `load()`: its size is unknown (`unknown`)
    /// and loading has not failed yet.
    ///
    /// Deliberate difference: ES's getters call `load()` whenever the size
    /// is 0, so a missing or corrupt image was read and decoded 5 times on
    /// the main thread (`TextureResource` asks for the 4 sizes right after
    /// the first load). A failed load is final (the loader never retries
    /// it), so the getters don't retry either: same sizes, 1 load.
    fn needs_load(&self, unknown: impl FnOnce(&Inner) -> bool) -> bool {
        let inner = self.lock();
        unknown(&inner) && !inner.load_failed
    }

    /// Marks the load as failed (a panic while loading).
    pub(crate) fn set_load_failed(&self) {
        self.lock().load_failed = true;
    }

    /// `width`: loads the texture synchronously if its size is unknown.
    pub fn width(&self) -> usize {
        if self.needs_load(|inner| inner.width == 0) {
            self.load();
        }
        self.lock().width
    }

    /// `height`.
    pub fn height(&self) -> usize {
        if self.needs_load(|inner| inner.height == 0) {
            self.load();
        }
        self.lock().height
    }

    /// `sourceWidth`.
    pub fn source_width(&self) -> f32 {
        if self.needs_load(|inner| inner.source_width == 0.0) {
            self.load();
        }
        self.lock().source_width
    }

    /// `sourceHeight`.
    pub fn source_height(&self) -> f32 {
        if self.needs_load(|inner| inner.source_height == 0.0) {
            self.load();
        }
        self.lock().source_height
    }

    /// `releaseRAM`.
    pub fn release_ram(&self) {
        let mut inner = self.lock();
        inner.data_rgba = None;
        inner.ram_generation = inner.ram_generation.wrapping_add(1);
    }

    /// Bytes of the pixels once loaded (reduced by `OptimizeVRAM`): the
    /// `width * height * 4` of ES's memory accounting. Doesn't load.
    pub fn texel_bytes(&self) -> usize {
        let inner = self.lock();
        let (w, h) = inner.stored_size();
        w * h * 4
    }

    /// The 2x box steps the loaded pixels were reduced by.
    #[cfg(test)]
    pub fn reduction(&self) -> u32 {
        self.lock().reduction
    }

    /// The texels as uploaded (RGBA, reduced as they were), read and
    /// decoded again from the file, for a renderer texture whose RAM copy
    /// a GPU backend released; `None` without a file or when the file now
    /// gives another size. A copy of this texture data loads them, so its
    /// state (loaded, uploaded) doesn't change.
    fn reload_texels(&self) -> Option<Vec<u8>> {
        let copy = {
            let inner = self.lock();
            if !inner.reloadable {
                return None;
            }
            Inner {
                path: inner.path.clone(),
                source_width: inner.source_width,
                source_height: inner.source_height,
                scalable: inner.scalable,
                reloadable: true,
                draw_bound: inner.draw_bound,
                batocera: inner.batocera,
                ..Inner::default()
            }
        };
        let expected = {
            let inner = self.lock();
            (inner.stored_size(), inner.reduction)
        };
        let copy = TextureDataShared {
            inner: Mutex::new(copy),
        };
        if !copy.load() {
            return None;
        }
        let mut inner = copy.lock();
        if (inner.stored_size(), inner.reduction) != expected {
            return None;
        }
        inner.rasterize_pending();
        match inner.data_rgba.take()? {
            RamPixels::Owned(pixels) => Some(pixels),
            RamPixels::Shared(raster) => Some(raster.pixels.clone()),
            RamPixels::Texels(texels) => Some(texels.to_rgba()),
            RamPixels::PendingSvg(_) => None,
        }
    }

    /// The path the texture loads from.
    #[must_use]
    pub(crate) fn path(&self) -> String {
        self.lock().path.clone()
    }

    /// Whether the texture loads from a file (no copy of its path).
    #[must_use]
    pub(crate) fn has_path(&self) -> bool {
        !self.lock().path.is_empty()
    }
}

/// Not in ES (MiSTer's menu core, its rasterizer): the texture loader's
/// decode of a file, kept whole, held as the renderer's texels until a
/// frame makes its texture, is made resident in the core's memory ahead,
/// beside the frames (`mister::compositor::upload_ahead`).
impl compositor::AheadTexels for TextureDataShared {
    fn whole(&self) -> Option<(u64, u32, u32, u64)> {
        let inner = self.lock();
        let Some(RamPixels::Texels(texels)) = &inner.data_rgba else {
            return None;
        };
        let (width, height) = texels.size();
        (inner.whole_file() && (width as usize, height as usize) == inner.stored_size()).then(
            || {
                (
                    renderer::decode_name(&inner.path, inner.file_stamp),
                    width,
                    height,
                    inner.ram_generation,
                )
            },
        )
    }

    fn read(&self, generation: u64, at: usize, out: &mut [u32]) -> bool {
        let inner = self.lock();
        let Some(RamPixels::Texels(texels)) = &inner.data_rgba else {
            return false;
        };
        let Some(src) = texels.texels().get(at..at + out.len()) else {
            return false;
        };
        if inner.ram_generation != generation {
            return false;
        }
        out.copy_from_slice(src);
        true
    }
}

/// After the texture loader's decode of `data` (its thread): a file's
/// decode kept whole, of [`compositor::AHEAD_MIN_BYTES`] or more, is made
/// resident in MiSTer's menu core's memory ahead when its rasterizer draws
/// the motions (see [`compositor::upload_ahead`]); one atomic load
/// otherwise. Whether it was handed over.
pub fn upload_ahead(data: &Arc<TextureDataShared>) -> bool {
    if !compositor::uploads_ahead() {
        return false;
    }
    let big = compositor::AheadTexels::whole(&**data)
        .is_some_and(|(_, w, h, _)| (w as usize) * (h as usize) * 4 >= compositor::AHEAD_MIN_BYTES);
    if !big {
        return false;
    }
    let data: std::sync::Weak<TextureDataShared> = Arc::downgrade(data);
    compositor::upload_ahead(data)
}

/// `class TextureData`.
#[derive(Debug)]
pub struct TextureData {
    tile: bool,
    shared: Arc<TextureDataShared>,
    /// `mTextureID`.
    texture: RefCell<Option<TextureRef>>,
    bind_generation: Cell<u64>,
    /// The texels are read back (baked effects): the renderer texture
    /// keeps its RAM copy with a GPU backend.
    keep_texels: Cell<bool>,
}

impl TextureData {
    /// `TextureData(bool tile)`.
    pub fn new(tile: bool) -> Self {
        TextureData {
            tile,
            shared: Arc::new(TextureDataShared::default()),
            texture: RefCell::new(None),
            bind_generation: Cell::new(0),
            keep_texels: Cell::new(false),
        }
    }

    /// The part handed to the loader thread.
    pub fn shared(&self) -> &Arc<TextureDataShared> {
        &self.shared
    }

    // These functions populate mDataRGBA but do not upload the texture to VRAM

    /// `initFromPath`.
    ///
    /// !!!! Needs to be canonical path. Caller should check for duplicates
    /// before calling this
    pub fn init_from_path(&self, path: &str) {
        let mut inner = self.shared.lock();
        // Just set the path. It will be loaded later
        inner.path = path.to_owned();
        // Only textures with paths are reloadable
        inner.reloadable = true;
    }

    /// `initImageFromMemory`.
    pub fn init_image_from_memory(&self, file_data: &[u8]) -> bool {
        self.shared.init_image_from_memory(file_data)
    }

    /// `initFromRGBA`: takes a copy of `data_rgba` (`width * height * 4`
    /// bytes).
    pub fn init_from_rgba(&self, data_rgba: &[u8], width: usize, height: usize) -> bool {
        let len = width * height * 4;
        {
            // If already initialised then don't read again
            let inner = self.shared.lock();
            if inner.data_rgba.is_some() || inner.uploaded {
                return true;
            }
        }
        // Take a copy
        let mut copy = vec![0u8; len];
        let n = len.min(data_rgba.len());
        copy[..n].copy_from_slice(&data_rgba[..n]);
        self.shared.init_from_rgba_vec(copy, width, height)
    }

    /// `initFromRGBA` without the copy.
    #[cfg(test)]
    pub fn init_from_rgba_vec(&self, data_rgba: Vec<u8>, width: usize, height: usize) -> bool {
        self.shared.init_from_rgba_vec(data_rgba, width, height)
    }

    /// `load`: read the data into memory if necessary.
    pub fn load(&self) -> bool {
        self.shared.load()
    }

    /// `loadStatus`.
    pub fn load_status(&self) -> LoadStatus {
        self.shared.load_status()
    }

    /// `uploadAndBind`: upload the texture to VRAM if necessary and bind.
    /// Returns true if bound ok or false if either not loaded.
    pub fn upload_and_bind(&self) -> bool {
        // See if it's already been uploaded
        let mut inner = self.shared.lock();
        if let Some(texture) = self.texture.borrow().as_ref() {
            renderer::bind_texture(Some(texture));
            return true;
        }

        // Load it if necessary
        inner.rasterize_pending();
        if !inner
            .data_rgba
            .as_ref()
            .is_some_and(|d| matches!(d, RamPixels::Texels(_)) || d.as_slice().is_some())
        {
            return false;
        }
        // Make sure we're ready to upload
        if inner.width == 0 || inner.height == 0 {
            return false;
        }

        // Upload texture (at its stored size, reduced by OptimizeVRAM)
        let (width, height) = inner.stored_size();
        let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
            return false;
        };
        let texture = match inner.data_rgba.take() {
            // (dropped after the upload anyway)
            Some(RamPixels::Texels(texels)) if texels.size() == (width, height) => {
                renderer::create_texture_from(true, self.tile, texels)
            }
            Some(RamPixels::Texels(texels)) => renderer::create_texture(
                TextureType::Rgba,
                true,
                self.tile,
                width,
                height,
                Some(&texels.to_rgba()),
            ),
            data => renderer::create_texture(
                TextureType::Rgba,
                true,
                self.tile,
                width,
                height,
                data.as_ref().and_then(RamPixels::as_slice),
            ),
        };
        // the footprint of a reduced texture is computed from the image's
        // size (see `reduce`)
        texture.set_reduction(inner.width as u32, inner.height as u32, inner.reduction);
        // MiSTer's menu core: a file's decode kept whole is named by its
        // path, the key of the pictures uploaded ahead from the files
        if inner.whole_file() {
            texture.set_source(renderer::picture_source(&inner.path));
            texture.set_decode(renderer::decode_name(&inner.path, inner.file_stamp));
        }
        // A file's image is read again after an unload: a GPU backend
        // drops the RAM copy once uploaded, as Batocera's uploadAndBind
        // does (ES keeps mDataRGBA); a CPU reader gets it back from the
        // file. Pixels given in memory have no file to come back from:
        // kept.
        if inner.reloadable && !self.keep_texels.get() {
            let shared = Arc::downgrade(&self.shared);
            texture.release_after_upload_with(Box::new(move || shared.upgrade()?.reload_texels()));
        }
        // GL's createTexture leaves the new texture bound.
        renderer::bind_texture(Some(&texture));
        *self.texture.borrow_mut() = Some(texture);
        inner.uploaded = true;
        // The renderer texture holds the pixels: drop the RAM copy.
        inner.data_rgba = None;
        true
    }

    /// `releaseVRAM`: release the texture from VRAM.
    pub fn release_vram(&self) {
        let mut inner = self.shared.lock();
        if self.texture.borrow_mut().take().is_some() {
            inner.uploaded = false;
        }
    }

    /// `releaseRAM`: release the texture from conventional RAM.
    pub fn release_ram(&self) {
        self.shared.release_ram();
    }

    /// `getVRAMUsage`: the amount of VRAM currently used by this texture.
    ///
    /// Deliberate difference: the bytes really held, with the reduction of
    /// `OptimizeVRAM` and the mip levels the software renderer built (a GL
    /// texture has none; ES's `width * height * 4` left them out of
    /// `MaxVRAM`: up to a third more memory than counted).
    pub fn get_vram_usage(&self) -> usize {
        let inner = self.shared.lock();
        if let Some(texture) = self.texture.borrow().as_ref() {
            texture.mem_usage()
        } else if inner.uploaded || inner.data_rgba.is_some() {
            let (w, h) = inner.stored_size();
            w * h * 4
        } else {
            0
        }
    }

    /// `OptimizeVRAM`: the box (screen pixels) the image is drawn in at
    /// most, set before the first load (`None`: unknown, kept whole).
    pub fn set_draw_bound(&self, bound: Option<(f32, f32)>) {
        self.shared.lock().draw_bound = bound;
    }

    /// Batocera's loading: the texture's bitmap is rescaled as Batocera's
    /// when it loads ([`BatoceraLoad`]); set before the first load.
    pub fn set_batocera_load(&self, load: BatoceraLoad) {
        self.shared.lock().batocera = Some(load);
    }

    /// Whether the texture loads as Batocera's ([`Self::set_batocera_load`]).
    pub fn is_batocera_load(&self) -> bool {
        self.shared.lock().batocera.is_some()
    }

    /// Batocera's `setMaxSize` (`OptimizeVRAM`) then `isMaxSizeValid`:
    /// before the first load the last requester's size is kept; once
    /// loaded, a size giving the image more pixels either way replaces it.
    /// Returns true when the loaded pixels are now too small: the caller
    /// loads them again.
    pub fn request_max_size(&self, max_size: MaxSizeInfo) -> bool {
        let mut guard = self.shared.lock();
        let inner = &mut *guard;
        let Some(load) = inner.batocera.as_mut() else {
            return false;
        };
        let loaded_size = (inner.source_width, inner.source_height);
        match load.max_size {
            Some(old) if loaded_size != (0.0, 0.0) => {
                let image = (
                    math::round(loaded_size.0) as i32,
                    math::round(loaded_size.1) as i32,
                );
                let value = image_io::adjust_picture_size(
                    image,
                    (old.width as i32, old.height as i32),
                    old.external_zoom,
                );
                let new_value = image_io::adjust_picture_size(
                    image,
                    (max_size.width as i32, max_size.height as i32),
                    old.external_zoom,
                );
                if new_value.0 > value.0 || new_value.1 > value.1 {
                    load.max_size = Some(max_size);
                }
            }
            _ => load.max_size = Some(max_size),
        }
        let loaded = inner.uploaded || inner.data_rgba.is_some();
        loaded && !inner.is_max_size_valid()
    }

    /// `OptimizeVRAM`: whether the image has a draw bound (else it is kept
    /// whole whatever is requested).
    pub fn is_bounded(&self) -> bool {
        self.shared.lock().draw_bound.is_some()
    }

    /// `OptimizeVRAM`: one more requester draws the image in `bound` at
    /// most (`None`: at any size). The bound kept grows to cover every
    /// request; returns true when the loaded pixels are now reduced too
    /// much: the caller reloads them.
    pub fn request_draw_bound(&self, bound: Option<(f32, f32)>) -> bool {
        let mut inner = self.shared.lock();
        let merged = match (inner.draw_bound, bound) {
            (Some(a), Some(b)) => Some((a.0.max(b.0), a.1.max(b.1))),
            _ => None,
        };
        if merged == inner.draw_bound {
            return false;
        }
        inner.draw_bound = merged;
        let loaded = inner.uploaded || inner.data_rgba.is_some();
        loaded && inner.reduction > reduce::steps(inner.width, inner.height, merged)
    }

    /// The 2x box steps the loaded pixels were reduced by.
    #[cfg(test)]
    pub fn reduction(&self) -> u32 {
        self.shared.reduction()
    }

    pub fn width(&self) -> usize {
        self.shared.width()
    }

    pub fn height(&self) -> usize {
        self.shared.height()
    }

    pub fn source_width(&self) -> f32 {
        self.shared.source_width()
    }

    pub fn source_height(&self) -> f32 {
        self.shared.source_height()
    }

    /// `setSourceSize`: a scalable (SVG) texture is released to be
    /// rasterized again at the new size.
    pub fn set_source_size(&self, width: f32, height: f32) {
        let changed = {
            let mut inner = self.shared.lock();
            if inner.scalable && (inner.source_width != width || inner.source_height != height) {
                inner.source_width = width;
                inner.source_height = height;
                true
            } else {
                false
            }
        };
        if changed {
            self.release_vram();
            self.release_ram();
        }
    }

    /// `tiled`.
    pub fn tiled(&self) -> bool {
        self.tile
    }

    /// `bindGeneration`: bind generation when this texture was last
    /// successfully bound. Compared against the manager's current generation
    /// by the eviction loop, so that textures rendered in recent frames are
    /// protected from being evicted.
    pub fn bind_generation(&self) -> u64 {
        self.bind_generation.get()
    }

    pub fn set_bind_generation(&self, generation: u64) {
        self.bind_generation.set(generation);
    }

    /// The renderer texture, once uploaded.
    pub fn texture(&self) -> Option<TextureRef> {
        self.texture.borrow().clone()
    }

    /// The renderer texture with its texels in RAM, for a reader of the
    /// texels (baked effects): kept from now on, including after a reload.
    /// A GPU backend that already released them gets them back from the
    /// file, read and decoded again once ([`Texture::ensure_texels`];
    /// transparent, logged, when the file can't give the same texels).
    /// `None` when not uploaded.
    pub fn texture_with_texels(&self) -> Option<TextureRef> {
        self.keep_texels.set(true);
        let texture = self.texture()?;
        texture.set_release_after_upload(false);
        texture.ensure_texels();
        Some(texture)
    }
}

/// `OptimizeVRAM` (Batocera): bitmaps reduced at load by whole 2x box
/// steps, down to what the software renderer samples anyway.
///
/// The software renderer minifies from box-filtered half-size mip levels
/// (`renderer::Texture::mip_for`): a draw `f` texels per screen pixel wide
/// samples level `floor(log2(f))`. Level `k` of the chain is the image
/// reduced `k` times by [`halve_rgba`], and every later level is computed
/// from it the same way, so an image kept at level `k` draws pixel for pixel
/// as the full image whenever the renderer picks level `k` or a smaller
/// one: whenever it is drawn `2^k` times smaller or more. The renderer
/// texture is told the image's size and `k` (`Texture::set_reduction`):
/// it computes a draw's footprint from the image's size and picks level
/// `l - k` of its own chain where the whole image takes level `l`, so
/// sides of any parity can be reduced (an odd side loses its last row or
/// column at the first step, in both chains). The requesters
/// tell the largest box they draw the image in ([`TextureData::request_draw_bound`]);
/// a request for a larger box reloads it.
pub(crate) mod reduce {
    /// The largest number of steps (the renderer's mip chain is 12 levels
    /// deep at most).
    pub(crate) const MAX_STEPS: u32 = 12;
    /// Images this large or larger are kept whole: their mip chain would
    /// go deeper than the renderer's 12 levels.
    pub(crate) const MAX_SIDE: usize = 8192;
    /// Relative margin on the footprint, for the float rounding of the
    /// renderer's footprint computation.
    const MARGIN: f64 = 1.0 / 1024.0;

    /// How many 2x box steps a `width` x `height` image can be reduced by
    /// when every draw fits in `bound` (screen pixels, rounding included;
    /// `None`: no known bound, keep it whole).
    ///
    /// The image is drawn at most `bound` large, so its footprint (the
    /// renderer's `max(du * width, dv * height)`, from the image's size
    /// even once reduced) is at least `max(width / bound.x, height /
    /// bound.y)`.
    pub(crate) fn steps(width: usize, height: usize, bound: Option<(f32, f32)>) -> u32 {
        let Some((bw, bh)) = bound else {
            return 0;
        };
        if width == 0 || height == 0 || width >= MAX_SIDE || height >= MAX_SIDE {
            return 0;
        }
        let ratio = |side: usize, b: f32| {
            if b > 0.0 {
                side as f64 / f64::from(b)
            } else {
                0.0
            }
        };
        let footprint = ratio(width, bw).max(ratio(height, bh));
        let mut k = 0;
        // (the chain ends at 1x1)
        while k < MAX_STEPS
            && (reduced_side(width, k) > 1 || reduced_side(height, k) > 1)
            && footprint >= f64::from(2u32 << k) * (1.0 + MARGIN)
        {
            k += 1;
        }
        k
    }

    /// A side of `side` texels after `k` steps: each step halves it,
    /// rounding down, and a side of 1 stays 1 (the renderer's chain); 0
    /// (not loaded) stays 0.
    pub(crate) fn reduced_side(side: usize, k: u32) -> usize {
        if side == 0 {
            return 0;
        }
        side.checked_shr(k).unwrap_or(0).max(1)
    }

    /// One 2x2 box step of `src` (`sw` x `sh` RGBA texels): bit for bit the
    /// software renderer's mip step (`renderer::downsample`, on
    /// `0xAARRGGBB` texels), averaged with premultiplied alpha.
    pub(crate) fn halve_rgba(src: &[u8], sw: usize, sh: usize) -> (Vec<u8>, usize, usize) {
        let (w, h) = ((sw / 2).max(1), (sh / 2).max(1));
        let mut out = vec![0u8; w * h * 4];
        let row = |y: usize| &src[y * sw * 4..(y + 1) * sw * 4];
        for (y, dst) in out.chunks_exact_mut(w * 4).enumerate() {
            // the last row (column) stands for the missing one of a side
            // of 1, as the renderer's clamp does
            let (r0, r1) = (row((y * 2).min(sh - 1)), row((y * 2 + 1).min(sh - 1)));
            if sw == 1 {
                let (a, b) = (texel(r0), texel(r1));
                dst.copy_from_slice(&box4([a, a, b, b]));
                continue;
            }
            // sw >= 2: texels 2x and 2x + 1 always exist (an odd last
            // column is dropped)
            for ((d, a), b) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(r0.as_chunks::<8>().0)
                .zip(r1.as_chunks::<8>().0)
            {
                let pair = |p: &[u8; 8]| u64::from_le_bytes(*p);
                let (a, b) = (pair(a), pair(b));
                let t = [a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32];
                d.copy_from_slice(&box4(t));
            }
        }
        (out, w, h)
    }

    /// The RGBA texel at the start of `p`, as `0xAABBGGRR`.
    #[inline(always)]
    fn texel(p: &[u8]) -> u32 {
        u32::from_le_bytes([p[0], p[1], p[2], p[3]])
    }

    /// The premultiplied average of four RGBA texels (`0xAABBGGRR`):
    /// `sum(c * a) / sum(a)` per color, `sum(a) / 4` alpha, 0 when all are
    /// transparent (the renderer's `downsample`).
    #[inline(always)]
    fn box4(t: [u32; 4]) -> [u8; 4] {
        if t[0] & t[1] & t[2] & t[3] >= 0xFF00_0000 {
            // opaque: sum(c * 255) / 1020 is exactly sum(c) / 4, computed
            // two channels at a time (sums of 4 bytes fit in 16 bits)
            let lanes = |shift: u32| {
                let lane = |c: u32| (c >> shift) & 0x00FF_00FF;
                let sum = lane(t[0]) + lane(t[1]) + lane(t[2]) + lane(t[3]);
                (sum >> 2) & 0x00FF_00FF
            };
            return (lanes(0) | lanes(8) << 8).to_le_bytes();
        }
        let alpha = |i: usize| t[i] >> 24;
        let a = alpha(0) + alpha(1) + alpha(2) + alpha(3);
        if a == 0 {
            return [0; 4];
        }
        let recip = u64::from(RECIPROCALS[a as usize]);
        let mean = |shift: u32| {
            let sum: u32 = (0..4).map(|i| ((t[i] >> shift) & 0xFF) * alpha(i)).sum();
            ((u64::from(sum) * recip) >> RECIPROCAL_SHIFT) as u8
        };
        [mean(0), mean(8), mean(16), (a >> 2) as u8]
    }

    /// `(x * RECIPROCALS[d]) >> RECIPROCAL_SHIFT` is `x / d` for every `x`
    /// below 2^18 (`255 * 1020` at most) and `d` up to 1020 (Granlund and
    /// Montgomery: shift 18 + 10 bits, multiplier rounded up): the ARMv7 of
    /// the DE10-Nano has no divide instruction.
    const RECIPROCAL_SHIFT: u32 = 28;
    static RECIPROCALS: [u32; 1021] = {
        let mut table = [0u32; 1021];
        let mut d = 1;
        while d < 1021 {
            table[d] = (1u32 << RECIPROCAL_SHIFT).div_ceil(d as u32);
            d += 1;
        }
        table
    };

    #[cfg(test)]
    pub(crate) fn reciprocal_divides(x: u32, d: u32) -> u32 {
        ((u64::from(x) * u64::from(RECIPROCALS[d as usize])) >> RECIPROCAL_SHIFT) as u32
    }

    /// `src` reduced by `k` steps.
    pub(crate) fn reduce_rgba(src: &[u8], width: usize, height: usize, k: u32) -> Vec<u8> {
        let (mut pixels, mut w, mut h) = halve_rgba(src, width, height);
        for _ in 1..k {
            (pixels, w, h) = halve_rgba(&pixels, w, h);
        }
        pixels
    }
}

/// An SVG rasterized the way `initSVGFromMemory` does with nanosvg.
#[derive(Debug)]
pub struct SvgRaster {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub source_width: f32,
    pub source_height: f32,
}

/// The sizes `initSVGFromMemory` takes from a raster.
#[derive(Debug, Clone, Copy)]
struct SvgSizes {
    width: usize,
    height: usize,
    source_width: f32,
    source_height: f32,
}

impl SvgSizes {
    fn of(svg: &SvgRaster) -> Self {
        SvgSizes {
            width: svg.width,
            height: svg.height,
            source_width: svg.source_width,
            source_height: svg.source_height,
        }
    }

    /// The sizes `initSVGFromMemory` rasterizes `svg_image` at, for
    /// `source_height` (the SVG's own height when 0). `None` when the SVG
    /// has no size or its raster would be too large: ES's "Error parsing
    /// SVG image.".
    fn new(svg_image: &nanosvg::Image, source_height: f32) -> Option<Self> {
        if svg_image.width == 0.0 || svg_image.height == 0.0 {
            return None;
        }

        // We want to rasterise this texture at a specific resolution. If the
        // source size variables are set then use them otherwise set them from
        // the parsed file
        let source_height = if source_height == 0.0 {
            svg_image.height
        } else {
            source_height
        };

        let source_width = (source_height * svg_image.width) / svg_image.height;

        let width = math::round(source_width) as usize;
        let height = math::round(source_height) as usize;

        // ES bug fixed: ES allocates `mWidth * mHeight * 4` bytes whatever the
        // size, so a huge `width`/`height` (or source size) overflowed the
        // multiplication or exhausted the memory. Such an SVG is rejected like
        // an unparsable one.
        width
            .checked_mul(height)
            .filter(|&count| count <= MAX_SVG_PIXELS)?;

        Some(SvgSizes {
            width,
            height,
            source_width,
            source_height,
        })
    }
}

/// Resident rasters of the built-in resource SVGs (`:/...`).
///
/// Deliberate difference (performance): ES never shares SVG textures ("2
/// svgs might be rasterized at different sizes", `TextureResource::get`),
/// so every menu row, switch, busy animation, help icon and grid
/// placeholder reads, parses and rasterizes its SVG again, twice (at its
/// native size when created, then at its display size). A raster only
/// depends on the file and the requested height, so the small ones of the
/// resource files, which don't change while the program runs, are kept
/// here by (path, height) and handed to every texture asking for the same
/// raster: same pixels and sizes, no file read. Theme and game SVGs are
/// not cached (a theme can be edited and reloaded).
///
/// Bounded: at most [`MAX_BYTES`] of pixels, rasters of at most
/// [`MAX_ENTRY_BYTES`] each, least recently used dropped first. Counted in
/// `MaxVRAM` (`TextureResource::getTotalMemUsage`) and dropped first when
/// the texture manager has to make room, and when the textures are
/// unloaded for a game launch.
pub(crate) mod svg_cache {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use super::SvgRaster;

    /// Bytes of pixels kept resident at most.
    pub(crate) const MAX_BYTES: usize = 512 * 1024;
    /// The largest raster kept (a 128x128 icon).
    pub(crate) const MAX_ENTRY_BYTES: usize = 64 * 1024;

    struct Entry {
        path: String,
        /// `source_height.to_bits()`: 0 is the SVG's own size.
        source_height: u32,
        raster: Arc<SvgRaster>,
    }

    struct Cache {
        /// Least recently used first.
        entries: Vec<Entry>,
        bytes: usize,
    }

    /// Shared with the texture loader thread.
    static CACHE: Mutex<Cache> = Mutex::new(Cache {
        entries: Vec::new(),
        bytes: 0,
    });

    fn lock() -> MutexGuard<'static, Cache> {
        CACHE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the rasters of `path` are kept: built-in resources only.
    pub(crate) fn is_cacheable_path(path: &str) -> bool {
        path.starts_with(":/")
    }

    /// The raster of `path` at `source_height`, made the most recently used.
    pub(crate) fn get(path: &str, source_height: f32) -> Option<Arc<SvgRaster>> {
        let key = source_height.to_bits();
        let mut cache = lock();
        let i = cache
            .entries
            .iter()
            .position(|e| e.source_height == key && e.path == path)?;
        let entry = cache.entries.remove(i);
        let raster = entry.raster.clone();
        cache.entries.push(entry);
        Some(raster)
    }

    /// Keeps `raster`, the raster of `path` at `source_height`, if it is
    /// small enough, dropping the least recently used ones over the budget.
    pub(crate) fn insert(path: &str, source_height: f32, raster: &Arc<SvgRaster>) {
        let bytes = raster.pixels.len();
        if bytes > MAX_ENTRY_BYTES {
            return;
        }
        let key = source_height.to_bits();
        let mut cache = lock();
        // the loader thread may have rasterized it meanwhile
        if cache
            .entries
            .iter()
            .any(|e| e.source_height == key && e.path == path)
        {
            return;
        }
        while cache.bytes + bytes > MAX_BYTES && !cache.entries.is_empty() {
            let old = cache.entries.remove(0);
            cache.bytes -= old.raster.pixels.len();
        }
        cache.bytes += bytes;
        cache.entries.push(Entry {
            path: path.to_owned(),
            source_height: key,
            raster: raster.clone(),
        });
    }

    /// Bytes of pixels held.
    pub(crate) fn mem_usage() -> usize {
        lock().bytes
    }

    /// Drops every raster (textures using one keep it); returns the bytes
    /// no longer counted.
    pub(crate) fn clear() -> usize {
        let mut cache = lock();
        cache.entries.clear();
        std::mem::take(&mut cache.bytes)
    }

    /// Number of rasters held, for tests.
    #[cfg(test)]
    pub(crate) fn len() -> usize {
        lock().entries.len()
    }
}

/// `initSVGFromMemory`'s parsing and rasterization: parses `file_data` with
/// nanosvg at 96 DPI and rasterizes it with nanosvgrast at `source_height`
/// (the SVG's own height when 0), keeping the aspect ratio, into
/// straight-alpha RGBA rows bottom-up. `None` when the SVG can't be parsed
/// or has no size.
pub fn rasterize_svg(file_data: &[u8], source_height: f32) -> Option<SvgRaster> {
    // nsvgParse excepts a modifiable, null-terminated string (it parses a
    // copy)
    let svg_image = nanosvg::parse(file_data, "px", DPI);
    rasterize_image(&svg_image, source_height)
}

/// [`rasterize_svg`] of an SVG already parsed.
fn rasterize_image(svg_image: &nanosvg::Image, source_height: f32) -> Option<SvgRaster> {
    let sizes = SvgSizes::new(svg_image, source_height)?;
    Some(rasterize_parsed(svg_image, sizes))
}

/// The raster of `svg_image` at `sizes` (from [`SvgSizes::new`]).
fn rasterize_parsed(svg_image: &nanosvg::Image, sizes: SvgSizes) -> SvgRaster {
    let SvgSizes {
        width,
        height,
        source_width,
        source_height,
    } = sizes;
    let mut pixels = vec![0u8; width * height * 4];

    // Math::min
    let (scale_h, scale_w) = (
        height as f32 / svg_image.height,
        width as f32 / svg_image.width,
    );
    let scale = if scale_h < scale_w { scale_h } else { scale_w };
    nanosvgrast::Rasterizer::new().rasterize(
        svg_image,
        0.0,
        0.0,
        scale,
        &mut pixels,
        width,
        height,
        width * 4,
    );

    image_io::flip_pixels_vert(&mut pixels, width, height);

    SvgRaster {
        pixels,
        width,
        height,
        source_width,
        source_height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(w: &str, h: &str, view_box: Option<&str>, body: &str) -> Vec<u8> {
        let vb = view_box.map_or(String::new(), |v| format!(" viewBox=\"{v}\""));
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"{vb}>{body}</svg>"
        )
        .into_bytes()
    }

    #[test]
    fn svg_native_size_at_96_dpi() {
        let data = svg("64", "32", None, "");
        let r = rasterize_svg(&data, 0.0).unwrap();
        assert_eq!((r.width, r.height), (64, 32));
        assert_eq!((r.source_width, r.source_height), (64.0, 32.0));
        // 1in = 96px, 0.5in = 48px
        let data = svg("1in", "0.5in", None, "");
        let r = rasterize_svg(&data, 0.0).unwrap();
        assert_eq!((r.width, r.height), (96, 48));
    }

    #[test]
    fn svg_rasterized_at_requested_height_keeps_aspect() {
        let data = svg("64", "32", None, "");
        let r = rasterize_svg(&data, 15.0).unwrap();
        // sourceWidth = 15 * 64 / 32 = 30
        assert_eq!((r.source_width, r.source_height), (30.0, 15.0));
        assert_eq!((r.width, r.height), (30, 15));
        assert_eq!(r.pixels.len(), 30 * 15 * 4);
        // Rounding follows Math::round (half up).
        let r = rasterize_svg(&svg("3", "2", None, ""), 5.0).unwrap();
        assert_eq!(r.source_width, 7.5);
        assert_eq!((r.width, r.height), (8, 5));
    }

    #[test]
    fn svg_rows_are_bottom_up_and_straight_alpha() {
        // Top half opaque red, bottom half 50% blue.
        let body = "<rect x=\"0\" y=\"0\" width=\"4\" height=\"2\" fill=\"#ff0000\"/>\
                    <rect x=\"0\" y=\"2\" width=\"4\" height=\"2\" fill=\"#0000ff\" fill-opacity=\"0.5\"/>";
        let r = rasterize_svg(&svg("4", "4", None, body), 0.0).unwrap();
        let px = |x: usize, y: usize| &r.pixels[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4];
        // Row 0 is the bottom of the image.
        assert_eq!(px(1, 0)[2], 255);
        assert!((px(1, 0)[3] as i32 - 128).abs() <= 1);
        assert_eq!(px(1, 3), &[255, 0, 0, 255]);
    }

    #[test]
    fn svg_scale_fits_view_box() {
        // A 10x10 viewBox shown at 20x20: the rect covers the left half.
        let body = "<rect x=\"0\" y=\"0\" width=\"5\" height=\"10\" fill=\"#00ff00\"/>";
        let r = rasterize_svg(&svg("20", "20", Some("0 0 10 10"), body), 40.0).unwrap();
        assert_eq!((r.width, r.height), (40, 40));
        let alpha = |x: usize| r.pixels[(20 * 40 + x) * 4 + 3];
        assert_eq!(alpha(5), 255);
        assert_eq!(alpha(19), 255);
        assert_eq!(alpha(21), 0);
        // Defringe: the transparent pixel next to the edge took its color.
        assert_eq!(r.pixels[(20 * 40 + 20) * 4 + 1], 255);
    }

    #[test]
    fn invalid_svg_fails() {
        assert!(rasterize_svg(b"", 0.0).is_none());
        assert!(rasterize_svg(b"<svg", 0.0).is_none());
        let t = TextureDataShared::default();
        assert!(!t.init_svg_from_memory(b"garbage"));
        assert_eq!(t.load_status(), LoadStatus::Loading);
    }

    #[test]
    fn missing_file_fails_permanently() {
        let t = TextureData::new(false);
        t.init_from_path("/nonexistent/image.png");
        assert_eq!(t.load_status(), LoadStatus::Loading);
        assert!(!t.load());
        assert_eq!(t.load_status(), LoadStatus::Failed);
        assert_eq!(t.get_vram_usage(), 0);
    }

    #[test]
    fn size_getters_do_not_reload_a_failed_texture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        std::fs::write(&path, b"corrupt").unwrap();
        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert!(!t.load());
        // Deliberate difference: ES's getters would read the file again
        // (and decode it now)
        std::fs::write(&path, png_1x1()).unwrap();
        assert_eq!((t.width(), t.height()), (0, 0));
        assert_eq!((t.source_width(), t.source_height()), (0.0, 0.0));
        assert_eq!(t.load_status(), LoadStatus::Failed);

        // a texture that never failed still loads from its getters
        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert_eq!((t.width(), t.height()), (1, 1));
        assert_eq!(t.load_status(), LoadStatus::Loaded);
    }

    #[test]
    fn a_file_s_whole_decode_is_offered_ahead_until_made_a_texture() {
        use compositor::AheadTexels as _;
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_fn(4, 3, |x, y| {
            let channel = |v: u32| u8::try_from(v).unwrap();
            image::Rgba([channel(x * 50), channel(y * 80), 7, 255])
        })
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        std::fs::write(&path, png.into_inner()).unwrap();
        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert!(t.load());
        let (name, w, h, generation) = t.shared.whole().unwrap();
        assert_eq!((w, h), (4, 3));
        let mut read = [0u32; 12];
        assert!(t.shared.read(generation, 0, &mut read[..5]));
        assert!(t.shared.read(generation, 5, &mut read[5..]));
        assert!(!t.shared.read(generation + 1, 0, &mut read[..1]));
        assert!(!t.shared.read(generation, 10, &mut [0; 3]));
        // the texels made ahead are the texture's, which is named by the
        // file and by this decode of it
        assert!(t.upload_and_bind());
        let texture = t.texture().unwrap();
        assert_eq!(
            texture.source(),
            renderer::picture_source(path.to_str().unwrap())
        );
        assert_eq!(texture.decode(), name);
        assert_eq!(texels_of(&texture), read);
        // then no longer offered
        assert!(t.shared.whole().is_none());
        assert!(!t.shared.read(generation, 0, &mut read[..1]));
        // pixels given in memory have no file
        let t = TextureData::new(false);
        assert!(t.init_from_rgba_vec(vec![255; 4 * 12], 4, 3));
        assert!(t.shared.whole().is_none());
    }

    #[test]
    fn a_file_written_again_is_another_decode() {
        use compositor::AheadTexels as _;
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let png = |shade: u8| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(4, 3, image::Rgba([shade, 0, 0, 255]))
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        let name = || {
            let t = TextureData::new(false);
            t.init_from_path(path.to_str().unwrap());
            assert!(t.load());
            t.shared.whole().unwrap().0
        };
        let at = |secs: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        std::fs::write(&path, png(10)).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(at(1_000_000)).unwrap();
        drop(file);
        let first = name();
        // the same file read again: the same decode
        assert_eq!(name(), first);
        // the file written again at the same size (a scraper's new image)
        let again = png(20);
        assert_eq!(again.len(), png(10).len());
        std::fs::write(&path, again).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(at(1_000_002)).unwrap();
        drop(file);
        assert_ne!(name(), first);
        // another file put at the path, with the first's size and time
        let other = dir.path().join("b.png");
        std::fs::write(&other, png(10)).unwrap();
        let file = std::fs::File::options().write(true).open(&other).unwrap();
        file.set_modified(at(1_000_000)).unwrap();
        drop(file);
        std::fs::rename(&other, &path).unwrap();
        assert_ne!(name(), first);
    }

    fn png_1x1() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(1, 1)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn huge_svgs_are_rejected() {
        // ES bug fixed: ES allocated (or overflowed) width * height * 4
        assert!(rasterize_svg(&svg("100000", "100000", None, ""), 0.0).is_none());
        assert!(rasterize_svg(&svg("1e30", "1", None, ""), 0.0).is_none());
        assert!(rasterize_svg(&svg("64", "32", None, ""), 1e30).is_none());
        assert!(rasterize_svg(&svg("64", "32", None, ""), 5000.0).is_none());
        // the largest accepted raster
        let r = rasterize_svg(&svg("1", "1", None, ""), 4096.0).unwrap();
        assert_eq!((r.width, r.height), (4096, 4096));
        let t = TextureDataShared::default();
        assert!(!t.init_svg_from_memory(&svg("100000", "100000", None, "")));
    }

    #[test]
    fn rgba_upload_release_cycle() {
        let t = TextureData::new(true);
        assert!(t.tiled());
        assert!(t.init_from_rgba(&[1u8; 2 * 3 * 4], 2, 3));
        assert_eq!(t.load_status(), LoadStatus::Loaded);
        assert_eq!(t.get_vram_usage(), 24);
        // Already initialised: ignored.
        assert!(t.init_from_rgba(&[2u8; 4], 1, 1));
        assert_eq!((t.width(), t.height()), (2, 3));

        assert!(t.upload_and_bind());
        let tex = t.texture().unwrap();
        assert_eq!((tex.width(), tex.height(), tex.repeat()), (2, 3, true));
        // Still loaded, still counted once.
        assert_eq!(t.load_status(), LoadStatus::Loaded);
        assert_eq!(t.get_vram_usage(), 24);
        assert!(t.upload_and_bind());

        t.release_vram();
        t.release_ram();
        assert_eq!(t.load_status(), LoadStatus::Loading);
        assert_eq!(t.get_vram_usage(), 0);
        assert!(!t.upload_and_bind());
    }

    #[test]
    fn texels_made_ahead_are_the_texture_new_makes() {
        let texels = |d: &TextureData| match &*d.texture().unwrap().pixels() {
            renderer::Pixels::Rgba(p) => p.clone(),
            renderer::Pixels::Alpha(_) => unreachable!(),
        };
        let opaque: Vec<u8> = (0u8..4 * 3 * 4)
            .map(|i| if i % 4 == 3 { 255 } else { i })
            .collect();
        let translucent: Vec<u8> = (0u8..4 * 3 * 4).map(|i| i.wrapping_mul(37)).collect();
        // whole, translucent, and short of texels (the rest transparent)
        for data in [&opaque[..], &translucent[..], &opaque[..20]] {
            let t = TextureData::new(false);
            assert!(t.init_from_rgba_vec(data.to_vec(), 4, 3));
            assert!(matches!(
                t.shared.lock().data_rgba,
                Some(RamPixels::Texels(_))
            ));
            assert!(t.upload_and_bind());
            let made = renderer::create_texture(TextureType::Rgba, true, false, 4, 3, Some(data));
            assert_eq!(texels(&t), texels_of(&made));
            assert_eq!(t.texture().unwrap().is_opaque(), made.is_opaque());
        }
        // read back as RGBA bytes
        let t = RamPixels::texels(&translucent, 4, 3);
        let RamPixels::Texels(t) = t else {
            unreachable!()
        };
        assert_eq!(t.to_rgba(), translucent);
    }

    fn texels_of(t: &TextureRef) -> Vec<u32> {
        match &*t.pixels() {
            renderer::Pixels::Rgba(p) => p.clone(),
            renderer::Pixels::Alpha(_) => unreachable!(),
        }
    }

    fn shared_raster(t: &TextureData) -> Option<Arc<SvgRaster>> {
        match &t.shared.lock().data_rgba {
            Some(RamPixels::Shared(raster)) => Some(raster.clone()),
            _ => None,
        }
    }

    #[test]
    fn resource_svg_rasters_are_shared() {
        let _lock = crate::core::test_lock::lock();
        svg_cache::clear();
        let file = resource_manager::get_file_data(":/option_arrow.svg");
        let expected = rasterize_svg(file.as_slice(), 0.0).unwrap();

        let a = TextureData::new(false);
        a.init_from_path(":/option_arrow.svg");
        assert!(a.load());
        let b = TextureData::new(true);
        b.init_from_path(":/option_arrow.svg");
        assert!(b.load());
        let (ra, rb) = (shared_raster(&a).unwrap(), shared_raster(&b).unwrap());
        assert!(Arc::ptr_eq(&ra, &rb));
        // same pixels and sizes as an uncached load
        assert_eq!(ra.pixels, expected.pixels);
        assert_eq!((b.width(), b.height()), (expected.width, expected.height));
        assert_eq!(
            (b.source_width(), b.source_height()),
            (expected.source_width, expected.source_height)
        );
        assert_eq!(svg_cache::len(), 1);
        assert_eq!(svg_cache::mem_usage(), expected.pixels.len());

        // another height is another raster
        b.set_source_size(15.0, 26.0);
        assert!(b.load());
        let at_26 = rasterize_svg(file.as_slice(), 26.0).unwrap();
        assert_eq!(shared_raster(&b).unwrap().pixels, at_26.pixels);
        assert_eq!((b.width(), b.height()), (at_26.width, at_26.height));
        assert_eq!(svg_cache::len(), 2);

        // uploading copies the shared pixels into the texture
        assert!(b.upload_and_bind());
        assert!(shared_raster(&b).is_none());
        assert_eq!(b.get_vram_usage(), at_26.pixels.len());
        let c = TextureData::new(false);
        c.init_from_path(":/option_arrow.svg");
        assert!(c.load());
        c.set_source_size(15.0, 26.0);
        assert!(c.load());
        assert!(Arc::ptr_eq(
            &shared_raster(&c).unwrap(),
            &svg_cache::get(":/option_arrow.svg", 26.0).unwrap()
        ));
        assert_eq!(svg_cache::len(), 2);

        // released with the textures
        assert_eq!(
            svg_cache::clear(),
            expected.pixels.len() + at_26.pixels.len()
        );
        assert_eq!(svg_cache::mem_usage(), 0);
        assert!(shared_raster(&a).is_some());
    }

    #[test]
    fn other_svgs_are_not_cached() {
        let _lock = crate::core::test_lock::lock();
        svg_cache::clear();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svg");
        std::fs::write(&path, svg("64", "32", None, "")).unwrap();
        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert!(t.load());
        assert!(shared_raster(&t).is_none());
        assert_eq!(svg_cache::len(), 0);
        // a missing resource fails and is not cached
        let t = TextureData::new(false);
        t.init_from_path(":/does_not_exist.svg");
        assert!(!t.load());
        assert_eq!(t.load_status(), LoadStatus::Failed);
        assert_eq!(svg_cache::len(), 0);
    }

    #[test]
    fn svg_at_its_own_size_is_rasterized_when_uploaded() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svg");
        let body = "<rect x=\"3\" y=\"2\" width=\"40\" height=\"17\" fill=\"#c04080\"/>\
                    <circle cx=\"50\" cy=\"20\" r=\"9\" fill=\"#20f0a0\" fill-opacity=\"0.5\"/>";
        let file = svg("64.4", "32.6", Some("0 0 64 32"), body);
        std::fs::write(&path, &file).unwrap();
        let expected = rasterize_svg(&file, 0.0).unwrap();

        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert!(t.load());
        // parsed, not rasterized, but loaded and counted as ES's raster
        assert!(matches!(
            t.shared.lock().data_rgba,
            Some(RamPixels::PendingSvg(_))
        ));
        assert_eq!(t.load_status(), LoadStatus::Loaded);
        assert_eq!((t.width(), t.height()), (expected.width, expected.height));
        assert_eq!(
            (t.source_width(), t.source_height()),
            (expected.source_width, expected.source_height)
        );
        assert_eq!(t.get_vram_usage(), expected.pixels.len());
        // already initialised: not parsed again
        assert!(t.load());

        // the first upload rasterizes it: the eager raster's texels
        let eager = TextureData::new(false);
        assert!(eager.init_from_rgba_vec(expected.pixels.clone(), expected.width, expected.height));
        assert!(eager.upload_and_bind());
        assert!(t.upload_and_bind());
        let texels = |d: &TextureData| match &*d.texture().unwrap().pixels() {
            renderer::Pixels::Rgba(p) => p.clone(),
            renderer::Pixels::Alpha(_) => unreachable!(),
        };
        assert_eq!(texels(&t), texels(&eager));
        assert_eq!(t.get_vram_usage(), eager.get_vram_usage());

        // a new source size rasterizes it at that size at once
        t.set_source_size(32.0, 16.0);
        assert!(t.load());
        assert!(matches!(
            t.shared.lock().data_rgba,
            Some(RamPixels::Owned(_))
        ));
        assert_eq!((t.width(), t.height()), (32, 16));

        // read back for a GPU backend's reader: the same texels
        let copy = TextureData::new(false);
        copy.init_from_path(path.to_str().unwrap());
        assert!(copy.load());
        assert_eq!(copy.shared.reload_texels().unwrap(), expected.pixels);

        // a too large SVG still fails when loaded
        std::fs::write(&path, svg("5000", "5000", None, "")).unwrap();
        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert!(!t.load());
        assert_eq!(t.load_status(), LoadStatus::Failed);
    }

    #[test]
    fn svg_cache_is_bounded() {
        let _lock = crate::core::test_lock::lock();
        svg_cache::clear();
        let raster = |side: usize| {
            Arc::new(SvgRaster {
                pixels: vec![0; side * side * 4],
                width: side,
                height: side,
                source_width: side as f32,
                source_height: side as f32,
            })
        };
        // too large to be kept
        let big = raster(129);
        assert!(big.pixels.len() > svg_cache::MAX_ENTRY_BYTES);
        svg_cache::insert(":/big.svg", 0.0, &big);
        assert_eq!(svg_cache::len(), 0);
        // 64x64 rasters (16 KiB): 32 fit in 512 KiB
        for i in 0..48 {
            svg_cache::insert(&format!(":/{i}.svg"), 0.0, &raster(64));
            assert!(svg_cache::mem_usage() <= svg_cache::MAX_BYTES);
            // the first one stays: it is used again every time
            assert!(svg_cache::get(":/0.svg", 0.0).is_some());
        }
        assert_eq!(svg_cache::len(), svg_cache::MAX_BYTES / (64 * 64 * 4));
        assert!(svg_cache::get(":/1.svg", 0.0).is_none());
        assert!(svg_cache::get(":/47.svg", 0.0).is_some());
        assert!(svg_cache::get(":/47.svg", 1.0).is_none());
        svg_cache::clear();
    }

    #[test]
    fn set_source_size_only_releases_scalable_textures() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svg");
        std::fs::write(&path, svg("64", "32", None, "")).unwrap();
        let t = TextureData::new(false);
        t.init_from_path(path.to_str().unwrap());
        assert!(t.load());
        assert_eq!((t.width(), t.height()), (64, 32));
        t.set_source_size(64.0, 32.0);
        assert_eq!(t.load_status(), LoadStatus::Loaded);
        t.set_source_size(20.0, 10.0);
        assert_eq!(t.load_status(), LoadStatus::Loading);
        assert!(t.load());
        assert_eq!((t.width(), t.height()), (20, 10));

        let png = TextureData::new(false);
        png.init_from_rgba(&[0u8; 4], 1, 1);
        png.set_source_size(5.0, 5.0);
        assert_eq!(png.load_status(), LoadStatus::Loaded);
    }

    /// Pseudo-random RGBA texels, a quarter transparent, a quarter opaque.
    fn noise(w: usize, h: usize, seed: u32) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        let mut out = Vec::with_capacity(w * h * 4);
        for i in 0..w * h {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let a = match i % 4 {
                0 => 0,
                1 => 255,
                _ => (x >> 24) as u8,
            };
            out.extend_from_slice(&[x as u8, (x >> 8) as u8, (x >> 16) as u8, a]);
        }
        out
    }

    /// RGBA bytes as the renderer's `0xAARRGGBB` texels.
    fn argb(rgba: &[u8]) -> Vec<u32> {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|c| {
                u32::from(c[3]) << 24
                    | u32::from(c[0]) << 16
                    | u32::from(c[1]) << 8
                    | u32::from(c[2])
            })
            .collect()
    }

    #[test]
    fn reduction_is_the_renderer_s_mip_level() {
        for (w, h, seed) in [(64, 48, 1), (33, 17, 2), (7, 1, 3), (1, 9, 4), (40, 40, 5)] {
            let src = noise(w, h, seed);
            let whole = renderer::Texture::new(
                TextureType::Rgba,
                true,
                false,
                w as u32,
                h as u32,
                Some(&src),
            );
            for k in 1..=4u32 {
                let level = whole.mip_for((1u32 << k) as f32).unwrap();
                let reduced = reduce::reduce_rgba(&src, w, h, k);
                assert_eq!(argb(&reduced), level.pixels, "{w}x{h}, {k} steps");
            }
        }
    }

    #[test]
    fn reciprocals_divide_exactly() {
        for d in 1..=1020u32 {
            for x in 0..=255 * 1020 {
                assert_eq!(reduce::reciprocal_divides(x, d), x / d, "{x} / {d}");
            }
        }
    }

    #[test]
    fn opaque_and_translucent_reductions_match_the_renderer() {
        // all opaque (the shortcut), all translucent, mixed
        for alpha in [Some(255u8), Some(77), None] {
            let mut src = noise(16, 6, 7);
            if let Some(a) = alpha {
                src.as_chunks_mut::<4>().0.iter_mut().for_each(|t| t[3] = a);
            }
            let whole = renderer::Texture::new(TextureType::Rgba, true, false, 16, 6, Some(&src));
            let level = whole.mip_for(2.0).unwrap();
            assert_eq!(argb(&reduce::reduce_rgba(&src, 16, 6, 1)), level.pixels);
        }
    }

    #[test]
    fn reduction_steps_from_the_draw_bound() {
        use reduce::steps;
        // unknown bound, or images too large for the renderer's 12 levels
        assert_eq!(steps(640, 480, None), 0);
        assert_eq!(steps(8192, 64, Some((1.0, 1.0))), 0);
        // the footprint must reach 2^k with a margin
        assert_eq!(steps(640, 480, Some((320.0, 240.0))), 0);
        assert_eq!(steps(640, 480, Some((319.0, 239.0))), 1);
        assert_eq!(steps(640, 480, Some((160.0, 480.0))), 1);
        assert_eq!(steps(640, 480, Some((159.0, 480.0))), 2);
        // the larger of both axes; an unbounded axis doesn't count
        assert_eq!(steps(640, 480, Some((600.0, 100.0))), 2);
        assert_eq!(steps(640, 480, Some((f32::INFINITY, 100.0))), 2);
        assert_eq!(steps(640, 480, Some((0.0, 100.0))), 2);
        assert_eq!(steps(640, 480, Some((f32::INFINITY, f32::INFINITY))), 0);
        // sides of any parity (640 / 1.001 is below 2^10)
        assert_eq!(steps(640, 480, Some((1.0, 1.0))), 9);
        assert_eq!(steps(641, 480, Some((1.0, 1.0))), 9);
        assert_eq!(steps(641, 479, Some((319.0, 239.0))), 1);
        assert_eq!(steps(4096, 4096, Some((0.5, 0.5))), reduce::MAX_STEPS);
        // no step past the chain's 1x1 end
        assert_eq!(steps(7, 1, Some((0.01, 0.01))), 2);
        assert_eq!(steps(1, 1, Some((0.01, 0.01))), 0);
    }

    #[test]
    fn reduced_sides_follow_the_renderer_s_chain() {
        use reduce::reduced_side;
        assert_eq!(reduced_side(0, 3), 0);
        assert_eq!(reduced_side(479, 1), 239);
        assert_eq!(reduced_side(479, 2), 119);
        assert_eq!(reduced_side(5, 2), 1);
        assert_eq!(reduced_side(5, 3), 1);
        assert_eq!(reduced_side(1, 12), 1);
        assert_eq!(reduced_side(usize::MAX, 64), 1);
    }

    /// A texture reduced by `k` steps, told the image's size, samples the
    /// texels the whole image's texture samples at every footprint from
    /// `2^k` up, for sides of any parity.
    #[test]
    fn reduced_textures_sample_the_whole_image_s_levels() {
        let sizes = [
            (64, 48),
            (33, 17),
            (641, 479),
            (7, 1),
            (1, 9),
            (5, 3),
            (40, 41),
        ];
        for (i, (w, h)) in sizes.into_iter().enumerate() {
            let src = noise(w, h, 20 + i as u32);
            let texture = |rgba: &[u8], tw: usize, th: usize| {
                renderer::Texture::new(
                    TextureType::Rgba,
                    true,
                    false,
                    tw as u32,
                    th as u32,
                    Some(rgba),
                )
            };
            let whole = texture(&src, w, h);
            // (no step past the chain's 1x1 end)
            for k in (1..=4u32).filter(|&k| w >> (k - 1) > 1 || h >> (k - 1) > 1) {
                let reduced = texture(
                    &reduce::reduce_rgba(&src, w, h, k),
                    reduce::reduced_side(w, k),
                    reduce::reduced_side(h, k),
                );
                reduced.set_reduction(w as u32, h as u32, k);
                let base = || match &*reduced.pixels() {
                    renderer::Pixels::Rgba(p) => p.clone(),
                    renderer::Pixels::Alpha(_) => unreachable!(),
                };
                let mut f = (1u32 << k) as f32;
                while f < 4096.0 {
                    for footprint in [f, f * 1.37, f32::from_bits(f.to_bits() + 1)] {
                        let expected = whole.mip_for(footprint).map(|l| l.pixels.clone());
                        let got = reduced
                            .mip_for(footprint)
                            .map_or_else(base, |l| l.pixels.clone());
                        assert_eq!(expected.as_ref(), Some(&got), "{w}x{h}, k {k}, {footprint}");
                    }
                    f *= 2.0;
                }
            }
        }
    }

    #[test]
    fn decoded_images_are_kept_reduced() {
        let mut png = Vec::new();
        image::RgbaImage::from_raw(64, 32, noise(64, 32, 9))
            .unwrap()
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let data = TextureData::new(false);
        data.set_draw_bound(Some((15.0, 15.0)));
        assert!(data.init_image_from_memory(&png));
        // 64 / 15 = 4.3: two steps; the sizes stay the image's
        assert_eq!(data.reduction(), 2);
        assert_eq!((data.width(), data.height()), (64, 32));
        assert_eq!((data.source_width(), data.source_height()), (64.0, 32.0));
        assert_eq!(data.shared().texel_bytes(), 16 * 8 * 4);
        assert_eq!(data.get_vram_usage(), 16 * 8 * 4);
        assert!(data.upload_and_bind());
        let texture = data.texture().unwrap();
        assert_eq!((texture.width(), texture.height()), (16, 8));

        // a smaller bound changes nothing, a larger one asks for a reload
        assert!(!data.request_draw_bound(Some((10.0, 10.0))));
        assert!(!data.request_draw_bound(Some((15.0, 15.0))));
        assert!(data.request_draw_bound(Some((20.0, 10.0))));
        data.release_vram();
        data.release_ram();
        assert!(data.init_image_from_memory(&png));
        assert_eq!(data.reduction(), 1);
        // unbounded: whole, and it stays so
        assert!(data.request_draw_bound(None));
        assert!(!data.request_draw_bound(Some((1.0, 1.0))));
        data.release_vram();
        data.release_ram();
        assert!(data.init_image_from_memory(&png));
        assert_eq!(data.reduction(), 0);
        assert_eq!(data.shared().texel_bytes(), 64 * 32 * 4);
    }
}
